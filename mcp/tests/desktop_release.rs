//! Lo que tiene que ser verdad para repartir la app de escritorio nativa, leído
//! de los ficheros que la reparten: el workflow de la release, los
//! empaquetadores y `desktop/VERSION`, contra lo que pide el actualizador
//! (`cac_mcp::desktop_update`).
//!
//! Corre aquí, en `mcp/`, porque la app es un binario sin biblioteca que
//! importar y porque `mcp.yml` ya lo corre en un runner limpio.
//!
//! El primero es el que más importa. El actualizador de la app de Tauri lee
//! `https://github.com/g-studio-labs/c-c/releases/latest/download/latest.json`.
//! Las releases de la app nativa salen del **mismo repo**; si una se marcase
//! como «latest», esa dirección apuntaría a una release sin `latest.json` y la
//! app de siempre dejaría de actualizarse para todo el mundo, sin un solo error
//! a la vista.

use cac_mcp::desktop_update as desktop;
use cac_mcp::update;

fn read(file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

const WORKFLOW: &str = "../.github/workflows/desktop-release.yml";

/// Las líneas que hacen algo: sin comentarios, y con las órdenes partidas con
/// `\` juntas en una.
fn commands(text: &str) -> Vec<String> {
    let mut joined = Vec::new();
    let mut pending = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        match line.strip_suffix('\\') {
            Some(start) => pending.push_str(start),
            None => joined.push(std::mem::take(&mut pending) + line),
        }
    }
    joined
}

fn position(commands: &[String], needle: &str) -> usize {
    commands.iter().position(|line| line.contains(needle)).unwrap_or_else(|| panic!("falta `{needle}`"))
}

fn exact(commands: &[String], line: &str) -> usize {
    commands.iter().position(|candidate| candidate == line).unwrap_or_else(|| panic!("falta la línea `{line}`"))
}

/// Una release de la app nativa nunca es la «latest» del repo.
///
/// Roturas que atrapa: quitar `--latest=false` de la orden que publica (GitHub
/// la marcaría sola, por fecha); publicar por otro camino que no lo lleva (una
/// action, la API); editar la release después para marcarla; que el
/// actualizador pregunte por `releases/latest`, que es de la app de Tauri.
#[test]
fn a_desktop_release_is_never_marked_as_the_latest() {
    let commands = commands(&read(WORKFLOW));
    let creating: Vec<&String> = commands.iter().filter(|line| line.contains("release create")).collect();
    assert_eq!(creating.len(), 1, "el workflow publica con una sola orden, y ésta no está: {creating:#?}");
    assert!(creating[0].contains("gh release create") && creating[0].contains("--latest=false"), "la release saldría como «latest»: {}", creating[0]);
    for line in &commands {
        for other_way in ["action-gh-release", "tauri-action", "create-release", "make_latest", "release edit", "gh api", "releases/latest", "--latest=true", "--latest "] {
            assert!(!line.contains(other_way), "otro camino para publicar o marcar la última (`{other_way}`): {line}");
        }
        assert!(!line.ends_with("--latest"), "{line}");
    }
    for line in read("src/desktop_update.rs").lines().map(str::trim).filter(|line| !line.starts_with("//")) {
        assert!(!line.contains("releases/latest"), "el actualizador pregunta por la release «latest», que es de la app de Tauri: {line}");
    }
}

/// Sólo sale a mano y con `publish`; una versión publicada no se re-corta; y
/// sólo el trabajo que publica puede escribir.
///
/// Roturas que atrapa: un disparador por tag o por push (empujar una etiqueta
/// publicaría sin que nadie lo decidiera); que `publish` valga `true` por
/// defecto; publicar sin mirar antes si la etiqueta existe, o mirarlo después
/// de compilar; que el trabajo que publica corra sin `publish`; dar permiso de
/// escritura a todo el workflow; publicar con algún sistema sin construir.
#[test]
fn publishing_is_opt_in_by_hand_and_refuses_a_version_already_out() {
    let text = read(WORKFLOW);
    let commands = commands(&text);
    let on = exact(&commands, "on:");
    assert_eq!(commands[on + 1], "workflow_dispatch:", "{:?}", &commands[on..on + 3]);
    for trigger in ["push:", "pull_request", "schedule:", "tags:", "release:", "workflow_run:"] {
        assert!(!commands.iter().any(|line| line.starts_with(trigger)), "el workflow se dispara con `{trigger}`");
    }
    let publish_input = exact(&commands, "publish:");
    assert_eq!(commands[publish_input + 3], "default: false", "publicar no puede ser lo normal: {:?}", &commands[publish_input..publish_input + 4]);

    let tag_check = position(&commands, "git ls-remote --exit-code --tags origin \"refs/tags/$tag\"");
    let release_check = position(&commands, "gh release view \"$tag\" --repo \"$GITHUB_REPOSITORY\" >/dev/null 2>&1; then");
    let version_job = exact(&commands, "version:");
    let build_job = exact(&commands, "build:");
    let publish_job = commands.iter().rposition(|line| line == "publish:").expect("falta el trabajo publish");
    let create = position(&commands, "gh release create");
    assert!(publish_job < create);
    assert!(version_job < tag_check && tag_check < build_job, "no mira si la etiqueta existe antes de compilar");
    assert!(version_job < release_check && release_check < build_job, "no mira si la release existe antes de compilar");
    assert!(commands[build_job + 1..build_job + 3].iter().any(|line| line == "needs: [test, guards, plan, version]"), "compilar no espera a las pruebas, a los guardianes y a la comprobación de la versión");
    assert!(position(&commands, "uses: ./.github/workflows/desktop.yml") < build_job, "las pruebas no van por delante");
    assert!(position(&commands, "uses: ./.github/workflows/mcp.yml") < build_job, "los guardianes de la release no van por delante");
    // La etiqueta se vuelve a mirar en el trabajo que publica, justo antes.
    let rechecks: Vec<usize> = commands.iter().enumerate().filter(|(_, line)| line.contains("git ls-remote --exit-code --tags origin")).map(|(at, _)| at).collect();
    assert_eq!(rechecks.len(), 2, "la etiqueta se mira en `version` y otra vez al publicar: {rechecks:?}");
    assert!(publish_job < rechecks[1] && rechecks[1] < create, "el trabajo que publica no vuelve a mirar la etiqueta antes de crear la release");
    assert!(commands.iter().any(|line| line == "tag=\"desktop-v$version\""), "la etiqueta no es desktop-vX.Y.Z");
    assert!(commands.iter().any(|line| line == "tag=\"desktop-v$VERSION\""), "se publica con otra etiqueta");
    assert!(commands.iter().any(|line| line.contains("refs/heads/main") && line.contains("GITHUB_REF")), "se puede publicar fuera de main");
    for system in ["LINUX", "WINDOWS", "MACOS"] {
        assert!(commands.iter().any(|line| line.contains(&format!("\"${system}\" != \"true\""))), "publicar sin exigir {system}");
    }

    // Sólo con `publish`: el trabajo, y el paso que comprueba la versión.
    assert_eq!(commands[publish_job + 1], "if: inputs.publish", "el trabajo que publica corre sin `publish`");
    assert!(commands[version_job..build_job].iter().any(|line| line == "if: inputs.publish"), "la comprobación de la versión estorba sin `publish`");

    // Leer para todos; escribir, sólo el trabajo que publica.
    let writes = commands.iter().filter(|line| line.starts_with("contents: write")).count();
    let reads = commands.iter().filter(|line| line.starts_with("contents: read")).count();
    assert_eq!((reads, writes), (1, 1), "los permisos del workflow cambiaron");
    assert!(publish_job < position(&commands, "contents: write") && position(&commands, "contents: write") < create);
}

/// `desktop/VERSION` es lo que leen las apps instaladas para saber cuál es la
/// última, y tiene que ser la versión de lo que se compila.
///
/// Rotura que atrapa: subir una y no la otra. Con `VERSION` por delante, la app
/// avisaría de una versión que al instalarla dice ser la anterior, y volvería a
/// avisar para siempre; con `Cargo.toml` por delante, nadie se enteraría de que
/// hay una nueva (el workflow también se niega, pero esto lo dice antes).
#[test]
fn the_version_file_and_the_manifest_agree() {
    let file = read("../desktop/VERSION");
    let manifest = read("../desktop/Cargo.toml");
    let in_package = format!("\n{manifest}");
    let in_package = in_package.split("\n[").find(|section| section.starts_with("package]")).expect("Cargo.toml tiene [package]");
    let version = in_package.lines().find_map(|line| line.strip_prefix("version = ")).expect("[package] tiene version").trim_matches('"');
    assert_eq!(file, format!("{version}\n"), "desktop/VERSION y desktop/Cargo.toml dicen versiones distintas");
    assert!(update::parse_version(&file).is_some());
    assert!(desktop::VERSION_URL.ends_with("/main/desktop/VERSION"));
    assert_eq!(desktop::tag("1.2.3"), "desktop-v1.2.3");
}

/// Los sitios que nombran los ficheros de una release dicen lo mismo: lo que
/// piden el actualizador y el workflow, y lo que fabrican los tres
/// empaquetadores.
///
/// Roturas que atrapa: renombrar un fichero en un sitio y no en otro (la app
/// pediría un 404, o el workflow exigiría uno que nadie fabrica); un
/// empaquetador que deja de sacar el binario suelto de Linux, que es lo único
/// que se puede sustituir sin permisos; cambiar el nombre del binario en
/// `identity.env` sin que el actualizador se entere.
#[test]
fn the_workflow_the_packagers_and_the_updater_name_the_same_files() {
    let workflow = read(WORKFLOW);
    let identity = read("../desktop/packaging/identity.env");
    assert!(identity.lines().any(|line| line == &format!("APP_BINARY=\"{}\"", desktop::APP_BINARY)), "identity.env nombra otro binario");

    // El workflow exige exactamente lo que pide la app en cada sistema.
    let asked = [("linux", "x86_64"), ("macos", "aarch64"), ("macos", "x86_64"), ("windows", "x86_64")].map(|(os, arch)| desktop::asset_name("$VERSION", os, arch).unwrap().0);
    let required: Vec<String> = workflow
        .split('"')
        .filter(|piece| piece.starts_with("cac-desktop-$VERSION-"))
        .map(str::to_string)
        .collect();
    assert_eq!(required, asked, "el workflow exige otros ficheros que los que pide la app");
    assert!(workflow.contains("sha256sum > SHA256SUMS") && workflow.contains(update::CHECKSUMS) && workflow.contains("! -name SHA256SUMS"), "SHA256SUMS no suma lo que se sube");
    assert!(workflow.lines().any(|line| line.trim().ends_with("./*")), "la release no sube todo lo construido");

    // Y los empaquetadores fabrican esos nombres, con las variables suyas.
    let (linux, macos, windows) = (read("../desktop/packaging/linux/package.sh"), read("../desktop/packaging/macos/package.sh"), read("../desktop/packaging/windows/package.ps1"));
    let linux_name = desktop::asset_name("$APP_VERSION", "linux", "x86_64").unwrap().0.replace("cac-desktop", "$APP_BINARY").replace("x86_64", "$ARCH");
    assert!(linux.contains(&format!("NAME=\"{linux_name}\"")), "package.sh de Linux nombra otro fichero que {linux_name}");
    assert!(linux.contains("install -Dm755 \"$ROOT/bin/$APP_BINARY\" \"$OUT_DIR/$NAME\""), "package.sh de Linux no deja el binario suelto");
    assert!(linux.contains("strip --strip-unneeded \"$ROOT/bin/$APP_BINARY\"") && linux.find("strip --strip-unneeded").unwrap() < linux.find("\"$OUT_DIR/$NAME\"").unwrap(), "el binario suelto sale sin quitar los símbolos");
    let macos_name = desktop::asset_name("$APP_VERSION", "macos", "aarch64").unwrap().0.replace("cac-desktop", "$APP_BINARY").replace("arm64", "$ARCH");
    assert!(macos.contains(&format!("DMG=\"$OUT_DIR/{macos_name}\"")), "package.sh de macOS nombra otro fichero que {macos_name}");
    let windows_name = desktop::asset_name("$version", "windows", "x86_64").unwrap().0.replace("cac-desktop", "$binary");
    let (base, setup) = windows_name.split_at(windows_name.find("-setup.exe").unwrap());
    assert!(windows.contains(&format!("$base = \"{}\"", base.replace("x86_64", "$arch"))), "package.ps1 nombra otra base que {base}");
    assert!(windows.contains(&format!("\"$base{setup}\"")), "package.ps1 nombra otro instalador que {setup}");
    assert!(windows.contains("\"x86_64\""), "package.ps1 no llama x86_64 a la arquitectura de Windows");
    // Dos .dmg salen del mismo runner arm64: la arquitectura y el binario los
    // fija el workflow, y sin variables es la de la máquina. Y el nombre del
    // x86_64 es el que pide el actualizador de un Mac Intel.
    assert!(macos.contains("ARCH=\"${PACKAGE_ARCH:-$(uname -m)}\""), "package.sh de macOS no deja elegir la arquitectura");
    assert!(macos.contains("BINARY=\"${PACKAGE_RELEASE_DIR:-$RELEASE_DIR}/$APP_BINARY\""), "package.sh de macOS no deja elegir dónde está el binario");
    assert_eq!(desktop::asset_name("$VERSION", "macos", "x86_64").unwrap().0, "cac-desktop-$VERSION-macos-x86_64.dmg");
}

/// El segundo .dmg (Intel) sale de una compilación en cruzado con su propio
/// empaquetado, y los dos llevan el mismo mínimo de macOS.
///
/// Roturas que atrapa: quitar el `--target x86_64-apple-darwin` o el
/// `PACKAGE_ARCH` (el .dmg de Intel saldría con el binario de arm64, o no
/// saldría); un `MACOSX_DEPLOYMENT_TARGET` distinto del `LSMinimumSystemVersion`
/// (la app dice que arranca donde no es); quitar el humo `--version`, que es lo
/// que ve que `-ObjC` falta (`+crt-static` lo guarda el test de las banderas).
#[test]
fn the_intel_dmg_is_cross_built_and_both_share_the_minimum_macos() {
    let workflow = commands(&read(WORKFLOW));
    exact(&workflow, "cargo build --release --locked --target x86_64-apple-darwin");
    exact(&workflow, "PACKAGE_ARCH: x86_64");
    exact(&workflow, "PACKAGE_RELEASE_DIR: target/x86_64-apple-darwin/release");
    assert!(workflow.iter().filter(|line| line.contains("bash packaging/macos/package.sh")).count() == 2, "el empaquetado de macOS no corre dos veces");
    exact(&workflow, "run: ./target/release/cac-desktop --version");
    assert!(workflow.iter().any(|line| line.contains("arch -x86_64") && line.contains("--version")), "el x86_64 no se arranca con Rosetta");

    let deployment = workflow.iter().find_map(|line| line.strip_prefix("MACOSX_DEPLOYMENT_TARGET: ")).expect("falta MACOSX_DEPLOYMENT_TARGET").trim_matches('"').to_string();
    let plist = read("../desktop/packaging/macos/Info.plist");
    let at = plist.find("<key>LSMinimumSystemVersion</key>").expect("falta LSMinimumSystemVersion");
    let minimum = plist[at..].lines().nth(1).unwrap().trim().trim_start_matches("<string>").trim_end_matches("</string>").to_string();
    assert_eq!(deployment, minimum, "el workflow y el Info.plist piden otro macOS mínimo");
    assert_eq!(minimum, "12.0", "GPUI pide 12.0; ScreenCaptureKit (12.3) va en débil y lo vigila check-weak-frameworks.sh");
}

/// Ningún binario de macOS enlaza en fuerte un framework posterior a 12.0.
///
/// Roturas que atrapa: quitar el paso del workflow de la release o del de
/// plataformas, que el paso no mire el binario de x86_64, o que el script deje
/// de mirar `LC_LOAD_DYLIB` o de nombrar ScreenCaptureKit.
#[test]
fn macos_binaries_are_checked_for_strong_links_to_newer_frameworks() {
    let script = read("../desktop/packaging/macos/check-weak-frameworks.sh");
    for needle in ["LC_LOAD_DYLIB", "ScreenCaptureKit", "exit 1", "otool -l"] {
        assert!(script.contains(needle), "check-weak-frameworks.sh sin `{needle}`");
    }
    let release = commands(&read(WORKFLOW)).join("\n");
    assert!(release.contains("check-weak-frameworks.sh target/release/cac-desktop target/x86_64-apple-darwin/release/cac-desktop"), "la release no mira los dos binarios de macOS");
    // La pantalla corre en los dos runners: en macOS comparte la principal
    // (la 594, fase 3), así que el paso no va atado a un sistema.
    let raw = read("../.github/workflows/desktop-platforms.yml");
    let step = raw.split("- name: ").find(|step| step.contains("--test screen_share")).expect("desktop-platforms sin el paso de la pantalla");
    assert!(!step.lines().any(|line| line.trim_start().starts_with("if:")), "desktop-platforms comparte la pantalla sólo en un sistema: {step}");
    let platforms = commands(&read("../.github/workflows/desktop-platforms.yml")).join("\n");
    assert!(platforms.contains("check-weak-frameworks.sh target/debug/cac-desktop"), "desktop-platforms no mira el binario de macOS");
}

/// El script falla con un framework nuevo enlazado en fuerte por cualquiera
/// de las tres órdenes que dyld exige, y no con uno en débil. Se corre de
/// verdad, con un `otool` de mentira que imprime la orden de carga.
///
/// Roturas que atrapa: mirar sólo `LC_LOAD_DYLIB` (un `LC_REEXPORT_DYLIB` o
/// `LC_LOAD_UPWARD_DYLIB` de ScreenCaptureKit pasaría y la app no arrancaría
/// en 12.0–12.2), o tomar el débil por fuerte.
#[cfg(unix)]
#[test]
fn the_weak_framework_check_sees_every_strong_load_command() {
    use std::os::unix::fs::PermissionsExt;
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop/packaging/macos/check-weak-frameworks.sh");
    let run = |command: &str| -> bool {
        let dir = std::env::temp_dir().join(format!("cac-weak-check-{}-{command}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let otool = dir.join("otool");
        let listing = format!(
            "Load command 12\n          cmd {command}\n      cmdsize 88\n         name /System/Library/Frameworks/ScreenCaptureKit.framework/Versions/A/ScreenCaptureKit (offset 24)\nLoad command 13\n          cmd LC_LOAD_DYLIB\n         name /usr/lib/libSystem.B.dylib (offset 24)\n"
        );
        std::fs::write(&otool, format!("#!/bin/sh\nprintf '{listing}'\n")).unwrap();
        std::fs::set_permissions(&otool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap_or_default());
        let status = std::process::Command::new("bash").arg(&script).arg("cac-desktop").env("PATH", path).output().unwrap().status;
        let _ = std::fs::remove_dir_all(&dir);
        status.success()
    };
    for strong in ["LC_LOAD_DYLIB", "LC_REEXPORT_DYLIB", "LC_LOAD_UPWARD_DYLIB"] {
        assert!(!run(strong), "{strong} de ScreenCaptureKit pasó la comprobación");
    }
    assert!(run("LC_LOAD_WEAK_DYLIB"), "un framework en débil no impide arrancar");
}

/// Las banderas de enlace de la voz están en `desktop/.cargo/config.toml`.
///
/// Compilan igual sin ellas y revientan al arrancar: sin `-ObjC` los
/// inicializadores de libwebrtc (`RTCH264ProfileLevelId.mm`) no encuentran lo
/// suyo; sin `+crt-static` libwebrtc (`/MT`) rompe al enlazar con `LNK2005`
/// (el humo en Windows no lo ve: el runner trae el redistribuible).
/// `webrtc-sys` pide `-ObjC` con `rustc-link-arg`, que no llega a quien depende
/// de él.
///
/// Roturas que atrapa: quitar `-ObjC` de uno de los dos targets de Apple o
/// `+crt-static` de uno de los de msvc.
#[test]
fn the_desktop_link_flags_the_voice_needs_are_set() {
    let config = read("../desktop/.cargo/config.toml");
    let section = |target: &str| -> String {
        let header = format!("[target.{target}]");
        let at = config.find(&header).unwrap_or_else(|| panic!("falta {header}"));
        config[at + header.len()..].lines().take_while(|line| !line.starts_with('[')).filter(|line| !line.trim_start().starts_with('#')).collect::<Vec<_>>().join("\n")
    };
    for target in ["x86_64-apple-darwin", "aarch64-apple-darwin"] {
        assert!(section(target).contains("link-args=-ObjC"), "{target} sin -ObjC: compila y revienta al arrancar");
    }
    for target in ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"] {
        assert!(section(target).contains("target-feature=+crt-static"), "{target} sin +crt-static: LNK2005 al enlazar (y el .exe pediría vcruntime140.dll)");
    }
}

/// La app de macOS se firma con la identidad fija de la casa y declara el
/// micrófono y la cámara.
///
/// macOS ata el permiso de captura a la identidad de la firma: con la ad hoc
/// cambiaba en cada build y el aviso volvía en cada llamada y con cada
/// actualización. Y con el runtime reforzado (`--options runtime`) y sin
/// entitlements, deniega el micrófono sin preguntar.
///
/// Roturas que atrapa: quitar del `Info.plist` el texto del micrófono o de la
/// cámara (macOS cierra la app al capturar); firmar ad hoc o con otra identidad
/// que `MACOS_SIGNING_IDENTITY`; añadir `--options runtime`; que la release
/// salga sin exigir la identidad (firmaría ad hoc en silencio); que el workflow
/// no importe el certificado ni pase la identidad al empaquetador.
#[test]
fn the_macos_app_is_signed_with_the_fixed_identity_and_declares_mic_and_camera() {
    let plist = read("../desktop/packaging/macos/Info.plist");
    for key in ["NSMicrophoneUsageDescription", "NSCameraUsageDescription"] {
        let at = plist.find(&format!("<key>{key}</key>")).unwrap_or_else(|| panic!("el Info.plist no declara {key}"));
        let value = plist[at..].lines().nth(1).unwrap().trim();
        assert!(value.starts_with("<string>") && value.len() > "<string></string>".len(), "{key} sin texto: {value}");
    }

    let package = commands(&read("../desktop/packaging/macos/package.sh"));
    for line in &package {
        assert!(!line.contains("--options") && !line.contains("runtime"), "runtime reforzado: macOS denegaría el micrófono sin preguntar: {line}");
    }
    let signing: Vec<&String> = package.iter().filter(|line| line.starts_with("codesign --force")).collect();
    assert_eq!(signing.len(), 1, "{signing:#?}");
    assert_eq!(signing[0], "codesign --force --deep --sign \"$MACOS_SIGNING_IDENTITY\" \"$APP\"");
    let refuses = position(&package, "REQUIRE_SIGNING_IDENTITY:-}\" = \"1\"");
    assert!(refuses < package.iter().position(|line| line == signing[0]).unwrap() && package[refuses..].iter().any(|line| line == "exit 1"), "la release no se niega a firmar ad hoc");

    let workflow = commands(&read(WORKFLOW));
    assert!(workflow.iter().any(|line| line.starts_with("MACOS_SIGNING_IDENTITY: ${{ secrets.MACOS_SIGNING_IDENTITY }}")));
    assert!(workflow.iter().any(|line| line == "REQUIRE_SIGNING_IDENTITY: \"1\""), "el empaquetador de la release no exige la identidad");
    assert!(workflow.iter().any(|line| line.contains("security import")) && workflow.iter().any(|line| line.contains("MACOS_CERTIFICATE: ${{ secrets.MACOS_CERTIFICATE }}")), "no importa el certificado");
    let import = position(&workflow, "security import");
    assert!(import < position(&workflow, "bash packaging/macos/package.sh"), "firma antes de importar el certificado");
}

/// Los `<string>` del array `CFBundleURLSchemes` que cuelga de `CFBundleURLTypes`,
/// sin los comentarios `<!-- … -->`: un bloque comentado no declara nada, y un
/// `cac` en otra clave no es un esquema.
fn url_schemes(plist: &str) -> Vec<String> {
    let mut clean = String::new();
    let mut rest = plist;
    while let Some((before, after)) = rest.split_once("<!--") {
        clean.push_str(before);
        rest = after.split_once("-->").expect("comentario sin cerrar en el Info.plist").1;
    }
    clean.push_str(rest);

    let mut lines = clean.lines().map(str::trim).skip_while(|l| *l != "<key>CFBundleURLTypes</key>");
    assert!(lines.next().is_some(), "el Info.plist no declara CFBundleURLTypes");
    let (mut depth, mut schemes) = (0, Vec::new());
    while let Some(line) = lines.next() {
        match line {
            "<array>" => depth += 1,
            "</array>" => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            "<key>CFBundleURLSchemes</key>" if depth == 1 => {
                assert_eq!(lines.next(), Some("<array>"), "CFBundleURLSchemes sin array");
                for item in lines.by_ref().take_while(|l| *l != "</array>") {
                    schemes.push(item.strip_prefix("<string>").and_then(|i| i.strip_suffix("</string>")).unwrap_or_else(|| panic!("no es un <string>: {item}")).to_string());
                }
            }
            _ => {}
        }
    }
    schemes
}

/// Cada paquete de la app nativa registra el esquema `cac://` y le pasa el
/// enlace al binario.
///
/// Roturas que atrapa: quitar el `MimeType` del lanzador de Linux o el `%u` del
/// `Exec` (el sistema abriría la app sin el enlace); que el `.deb` no lleve su
/// `postinst`, que no ejecute `update-desktop-database` (también si queda
/// comentada) o que `cargo-deb` no lo apunte; que `register-url-scheme.sh`
/// apunte a otro lanzador que el `.desktop`; en macOS, comentar el bloque o
/// poner `cac` fuera de `CFBundleURLSchemes`; en Windows, escribir el esquema en
/// `HKLM`; que el `.tar.gz` no lleve el script de registro; quitar `cac` de
/// `CFBundleURLTypes` en macOS; en Windows, perder `URL Protocol`, el `"%1"`
/// del comando, o que el desinstalador no borre la clave (cac:// quedaría
/// apuntando a un programa que ya no está).
#[test]
fn every_package_registers_the_cac_scheme_and_passes_the_link() {
    let desktop = read("../desktop/packaging/linux/dev.guz-studio.cac.native.desktop");
    let line = |key: &str| desktop.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).unwrap_or_else(|| panic!("falta {key}"));
    assert!(line("MimeType").split(';').any(|m| m == "x-scheme-handler/cac"), "{}", line("MimeType"));
    assert!(line("Exec").split_whitespace().any(|a| a == "%u"), "el Exec no pasa el enlace: {}", line("Exec"));

    let manifest = read("../desktop/Cargo.toml");
    assert!(manifest.contains("maintainer-scripts = \"packaging/linux/debian\""), "cargo-deb no lleva los scripts");
    // La orden, no la palabra: `command -v update-desktop-database` también la lleva.
    let postinst = commands(&read("../desktop/packaging/linux/debian/postinst"));
    assert!(postinst.iter().any(|l| l.starts_with("update-desktop-database ")), "el postinst no ejecuta update-desktop-database: {postinst:#?}");
    let tarball = commands(&read("../desktop/packaging/linux/package.sh"));
    assert!(tarball.iter().any(|l| l.contains("register-url-scheme.sh")), "el .tar.gz no lleva el script de registro");
    let register = read("../desktop/packaging/linux/register-url-scheme.sh");
    assert!(register.contains("xdg-mime default") && register.contains("x-scheme-handler/cac"));
    let app_id = read("../desktop/packaging/identity.env").lines().find_map(|l| l.strip_prefix("APP_ID=\"")?.strip_suffix('"').map(str::to_string)).expect("identity.env no tiene APP_ID");
    assert!(register.lines().any(|l| l == format!("DESKTOP_ID=\"{app_id}.desktop\"")), "register-url-scheme.sh apunta a otro lanzador que {app_id}.desktop");

    let schemes = url_schemes(&read("../desktop/packaging/macos/Info.plist"));
    assert!(schemes.iter().any(|scheme| scheme == "cac"), "macOS no conoce cac://: {schemes:?}");

    let installer: Vec<String> = commands(&read("../desktop/packaging/windows/installer.nsi")).into_iter().filter(|l| !l.starts_with(';')).collect();
    assert!(installer.iter().any(|l| l == "!define SCHEME_KEY \"Software\\Classes\\cac\""));
    // El instalador corre sin privilegios: una escritura en HKLM falla sin decir nada.
    let touching: Vec<&String> = installer.iter().filter(|l| (l.starts_with("WriteReg") || l.starts_with("DeleteReg")) && (l.contains("SCHEME_KEY") || l.contains("Classes\\cac"))).collect();
    assert!(touching.len() >= 5, "el instalador toca menos claves de cac:// de las esperadas: {touching:#?}");
    for l in &touching {
        assert_eq!(l.split_whitespace().nth(1), Some("HKCU"), "el esquema se escribe fuera de HKCU: {l}");
    }
    assert!(installer.iter().any(|l| l.starts_with("WriteRegStr HKCU \"${SCHEME_KEY}\" \"URL Protocol\"")), "falta URL Protocol");
    let open = installer.iter().find(|l| l.contains("${SCHEME_KEY}\\shell\\open\\command")).expect("falta shell\\open\\command");
    assert!(open.ends_with("'\"$INSTDIR\\${APP_BINARY}.exe\" \"%1\"'"), "el comando no pasa %1: {open}");
    let uninstall_at = position(&installer, "Section \"Uninstall\"");
    assert!(installer[uninstall_at..].iter().any(|l| l == "DeleteRegKey HKCU \"${SCHEME_KEY}\""), "el desinstalador no quita cac://");
}

const FETCH_LIVEKIT: &str = "../voice/tests/fetch-livekit-server.sh";

/// La llamada de verdad del CI (`voice/tests/loopback.rs`, con vídeo en
/// `video_loopback.rs` y la pantalla en `screen_share.rs`) corre en los tres
/// sistemas, y el `livekit-server` que arranca es una versión exacta y
/// comprobada antes de ejecutarse.
///
/// Roturas que atrapa: que un workflow deje de bajar el servidor o de correr
/// la llamada, el vídeo o la pantalla (sin `CAC_VOICE_SFU_URL` la prueba está `#[ignore]` y el verde
/// no diría nada); compartir la pantalla sólo en Windows y no en macOS;
/// correrla antes de bajarlo; pedir «la última» release en
/// vez de una versión fija; quitar o aflojar las sumas, o comprobarlas contra
/// algo bajado junto al binario; en macOS, compilar sin mirar el commit.
#[test]
fn the_ci_call_runs_on_every_system_against_a_checked_livekit_server() {
    for workflow in ["../.github/workflows/desktop.yml", "../.github/workflows/desktop-platforms.yml"] {
        let commands = commands(&read(workflow));
        let fetch = exact(&commands, "run: bash tests/fetch-livekit-server.sh \"$RUNNER_TEMP/livekit\"");
        let call = exact(&commands, "run: cargo test --locked --test loopback --test video_loopback -- --include-ignored --nocapture");
        assert!(fetch < call, "{workflow}: la llamada corre antes de bajar el servidor");
        let screen = position(&commands, "cargo test --locked --test screen_share -- --include-ignored --nocapture");
        assert!(fetch < screen, "{workflow}: la pantalla compartida corre antes de bajar el servidor");
    }
    // La pantalla corre en los dos runners: en macOS comparte la principal
    // (la 594, fase 3), así que el paso no va atado a un sistema.
    let raw = read("../.github/workflows/desktop-platforms.yml");
    let step = raw.split("- name: ").find(|step| step.contains("--test screen_share")).expect("desktop-platforms sin el paso de la pantalla");
    assert!(!step.lines().any(|line| line.trim_start().starts_with("if:")), "desktop-platforms comparte la pantalla sólo en un sistema: {step}");
    let platforms = commands(&read("../.github/workflows/desktop-platforms.yml")).join("\n");
    assert!(platforms.contains("os: [macos-latest, windows-latest]"), "desktop-platforms ya no corre en macOS y Windows");
    assert!(platforms.contains("uses: actions/setup-go@"), "macOS compila livekit-server y no tiene Go");
    let go = platforms.lines().find_map(|l| l.trim().strip_prefix("go-version:")).expect("setup-go sin go-version").trim().trim_matches('"').to_owned();
    assert!(go.split('.').count() == 3 && go.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())), "go-version no es una versión exacta de parche: {go}");

    let script = read(FETCH_LIVEKIT);
    let value = |name: &str| -> String {
        script
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}=")))
            .unwrap_or_else(|| panic!("fetch-livekit-server.sh sin {name}="))
            .to_owned()
    };
    let version = value("VERSION");
    assert!(version.split('.').count() == 3 && version.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())), "VERSION no es exacta: {version}");
    let hex = |s: &str, len: usize| s.len() == len && s.chars().all(|c| c.is_ascii_hexdigit());
    for name in ["SHA256_LINUX_AMD64", "SHA256_WINDOWS_AMD64"] {
        assert!(hex(&value(name), 64), "{name} no es una suma SHA-256");
        assert!(script.contains(&format!("verify \"$work/$asset\" \"${name}\"")), "la descarga no se comprueba contra {name}");
    }
    assert!(hex(&value("COMMIT"), 40), "COMMIT no es un commit");
    assert!(script.contains("\"$got\" != \"$COMMIT\""), "macOS compila sin comprobar el commit de la etiqueta");
    assert!(!script.contains("releases/latest") && !script.contains("checksums.txt\""), "el script pide la última release o baja las sumas junto al binario");
    assert!(script.contains("releases/download/v$VERSION"), "el script no baja la versión fijada");
}

/// El script se niega a dejar un binario cuya suma no casa, y entonces no
/// pone `CAC_VOICE_SFU_URL`. Se corre de verdad, en cada rama que descarga
/// (Linux y Windows), con un `curl` de mentira que entrega otro paquete
/// (válido) y un `uname` que dice el sistema; en Windows, `unzip` y `cygpath`
/// de mentira.
///
/// Roturas que atrapa: quitar la llamada a `verify` o su comparación, que un
/// fallo de la suma no corte el script, o (en cualquiera de las dos ramas)
/// extraer o copiar el binario antes de comprobar la suma.
#[cfg(unix)]
#[test]
fn a_livekit_server_whose_sum_does_not_match_is_refused() {
    for (uname, asset_binary) in [("Linux", "livekit-server"), ("MINGW64_NT-10.0", "livekit-server.exe")] {
        a_changed_download_is_refused_on(uname, asset_binary);
    }
}

#[cfg(unix)]
fn a_changed_download_is_refused_on(uname: &str, asset_binary: &str) {
    use std::os::unix::fs::PermissionsExt;
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(FETCH_LIVEKIT);
    let dir = std::env::temp_dir().join(format!("cac-fetch-livekit-{}-{}", std::process::id(), asset_binary));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let fake = |name: &str, body: &str| {
        let path = bin.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    // Un paquete que se abre bien y trae «otro» livekit-server: con uno roto,
    // el script moriría al abrirlo aunque no comprobase nada.
    let payload = dir.join("payload");
    std::fs::create_dir_all(&payload).unwrap();
    std::fs::write(payload.join(asset_binary), "#!/bin/sh\necho cambiado\n").unwrap();
    std::fs::set_permissions(payload.join(asset_binary), std::fs::Permissions::from_mode(0o755)).unwrap();
    let package = dir.join("other.pkg");
    if uname == "Linux" {
        assert!(std::process::Command::new("tar").arg("-czf").arg(&package).arg("-C").arg(&payload).arg(asset_binary).status().unwrap().success());
    } else {
        std::fs::write(&package, "no es un zip de verdad").unwrap();
        // `unzip` de mentira: «abre» el paquete dejando el binario en `-d`.
        fake("unzip", &format!("while [ $# -gt 0 ]; do if [ \"$1\" = -d ]; then shift; cp '{}/{asset_binary}' \"$1/\"; fi; shift; done", payload.display()));
        fake("cygpath", "shift; echo \"$1\"");
    }
    fake("uname", &format!("echo {uname}"));
    fake("curl", &format!("while [ $# -gt 0 ]; do if [ \"$1\" = -o ]; then shift; cp '{}' \"$1\"; fi; shift; done", package.display()));
    let env_file = dir.join("github_env");
    std::fs::write(&env_file, "").unwrap();
    let out = std::process::Command::new("bash")
        .arg(&script)
        .arg(dir.join("dest"))
        .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()))
        .env("GITHUB_ENV", &env_file)
        .output()
        .expect("bash corre el script");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{uname}: una descarga cambiada pasó: {stderr}");
    assert!(stderr.contains("la suma no casa"), "{uname}: falló por otra cosa: {stderr}");
    assert!(!dir.join("dest").join(asset_binary).exists(), "{uname}: dejó el binario cambiado");
    assert_eq!(std::fs::read_to_string(&env_file).unwrap(), "", "{uname}: puso CAC_VOICE_SFU_URL con una descarga mala");
    let _ = std::fs::remove_dir_all(&dir);
}
