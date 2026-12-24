use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::fixtures::{git, script, Fixture};
use super::*;

fn entry(path: &str, mode: &str, content: &str) -> Entry {
    Entry { path: path.into(), mode: mode.into(), sha256: sha256_hex(content.as_bytes()), target: None }
}

fn scratch(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("cac-extract-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// El vector de §7.3, el mismo que `domain.TestPackageHashVector`.
#[test]
fn the_hash_is_the_servers() {
    let files = [
        entry("site.yml", MODE_FILE, "- hosts: all\n"),
        entry("bin/run", MODE_EXECUTABLE, "#!/bin/sh\n"),
        entry("latest.yml", MODE_LINK, "site.yml"),
    ];
    assert_eq!(package_hash(&files), "b4f61434bf0aad9dc374a8937258e6a344470505e446e3d541ac1a5170fef2d8");
}

/// La misma tabla que `domain.TestPackageExclude`.
#[test]
fn exclude_matches_like_the_server() {
    for (pattern, path, want) in [
        ("*_test.py", "a/b/x_test.py", true),
        ("*_test.py", "x_test.py", true),
        ("a/*_test.py", "a/x_test.py", true),
        ("a/*_test.py", "a/b/x_test.py", false),
        ("a/x.py", "b/a/x.py", false),
        ("collections/", "collections/ansible_collections/a.yml", true),
        ("collections/", "roles/collections/a.yml", true),
        ("collections/", "collections", false),
        ("tests", "roles/a/tests/x.yml", true),
        ("roles/a", "roles/a/x.yml", true),
        ("roles/a", "roles/ab/x.yml", false),
        ("x?.yml", "x1.yml", true),
        ("x?.yml", "x12.yml", false),
        ("X.yml", "x.yml", false),
    ] {
        assert_eq!(excluded(path, &[pattern.to_string()]), want, "{pattern} on {path}");
    }
}

#[test]
fn a_remote_loses_its_credentials() {
    for (from, to) in [
        ("https://user:pw@host.invalid/x.git", "https://host.invalid/x.git"),
        ("https://token@host.invalid/x", "https://host.invalid/x"),
        ("ssh://git@host.invalid:22/x", "ssh://host.invalid:22/x"),
        ("user:pw@host.invalid/x", "host.invalid/x"),
        ("git@host.invalid:org/x.git", "git@host.invalid:org/x.git"),
    ] {
        assert_eq!(clean_remote(from), to);
    }
}

// Lo que se empaqueta es lo del commit: sin `.env`, `.venv` ni lo excluido.
#[test]
fn only_what_git_has_is_packed() {
    let fx = Fixture::new("collect");
    fx.commit(".env", "A=1\n");
    fx.commit("roles/x/prod.env", "A=1\n");
    fx.commit(".env.example", "A=\n");
    fx.commit(".venv/bin/python", "x");
    fx.commit("files/a_test.py", "x = 1\n");
    script(&fx.repo.join("run.sh"), "true\n");
    std::os::unix::fs::symlink("site.yml", fx.repo.join("latest.yml")).unwrap();
    std::fs::write(fx.repo.join(".gitignore"), "ignored.txt\n").unwrap();
    git(&fx.repo, &["add", "-A"]);
    git(&fx.repo, &["commit", "-qm", "more"]);
    std::fs::write(fx.repo.join("ignored.txt"), "local\n").unwrap();

    let packed = fx.packed();
    let paths: Vec<&str> = packed.files.iter().map(|(e, _)| e.path.as_str()).collect();
    assert_eq!(
        paths,
        [".env.example", ".gitignore", "cac.playbooks.yml", "check.yml", "latest.yml", "requirements.txt", "requirements.yml", "run.sh", "site.yml"]
    );
    assert_eq!(packed.left_out.len(), 4, "{:?}", packed.left_out);
    let of = |p: &str| packed.files.iter().find(|(e, _)| e.path == p).unwrap();
    assert_eq!(of("run.sh").0.mode, MODE_EXECUTABLE);
    assert_eq!((of("latest.yml").0.mode.as_str(), of("latest.yml").0.target.as_deref()), (MODE_LINK, Some("site.yml")));
    assert_eq!(of("site.yml").1, b"- hosts: all\n");
    assert_eq!(packed.commit.len(), 40);

    // Una subcarpeta da rutas relativas a ella.
    fx.commit("sub/cac.playbooks.yml", "version: 2\nplaybooks:\n  - { id: s, name: S, file: s.yml, risk: read }\n");
    fx.commit("sub/s.yml", "- hosts: all\n");
    let sub = collect(&fx.repo.join("sub")).unwrap();
    let paths: Vec<&str> = sub.files.iter().map(|(e, _)| e.path.as_str()).collect();
    assert_eq!(paths, ["cac.playbooks.yml", "s.yml"]);
}

#[test]
fn uncommitted_changes_are_refused_by_name() {
    let fx = Fixture::new("dirty");
    std::fs::write(fx.repo.join("site.yml"), "- hosts: none\n").unwrap();
    std::fs::write(fx.repo.join("new.yml"), "x\n").unwrap();
    std::fs::remove_file(fx.repo.join("check.yml")).unwrap();
    let e = collect(&fx.repo).unwrap_err();
    for name in ["site.yml", "new.yml", "check.yml"] {
        assert!(e.contains(name), "{e}");
    }
}

#[test]
fn what_is_packed_is_what_is_extracted() {
    let fx = Fixture::new("round");
    script(&fx.repo.join("run.sh"), "true\n");
    std::fs::create_dir_all(fx.repo.join("roles/a")).unwrap();
    std::os::unix::fs::symlink("../../site.yml", fx.repo.join("roles/a/l.yml")).unwrap();
    git(&fx.repo, &["add", "-A"]);
    git(&fx.repo, &["commit", "-qm", "more"]);
    let packed = fx.packed();
    let dir = scratch("round");
    extract(&archive(&packed).unwrap(), &dir).unwrap();
    verify(&dir, &packed.entries()).unwrap();
    assert!(extract(&archive(&packed).unwrap(), &dir).unwrap_err().contains("not empty"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Un tar.gz escrito a mano: lo que la crate no dejaría escribir.
fn raw(entries: &[(&str, tar::EntryType, &str)]) -> Vec<u8> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut tar = tar::Builder::new(gz);
    for (name, kind, text) in entries {
        let mut h = tar::Header::new_gnu();
        h.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        h.set_entry_type(*kind);
        h.set_mode(0o644);
        let link = *kind == tar::EntryType::Symlink;
        if link {
            h.as_old_mut().linkname[..text.len()].copy_from_slice(text.as_bytes());
        }
        let body: &[u8] = if link || *kind == tar::EntryType::Directory { b"" } else { text.as_bytes() };
        h.set_size(body.len() as u64);
        h.set_cksum();
        tar.append(&h, body).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

#[test]
fn a_hostile_archive_is_not_extracted() {
    use tar::EntryType::{Directory, Regular as F, Symlink as L};
    let big = "x".repeat(MAX_FILE as usize + 1);
    let cases: Vec<(&str, Vec<(&str, tar::EntryType, &str)>)> = vec![
        ("up", vec![("../x", F, "a")]),
        ("absolute", vec![("/etc/x", F, "a")]),
        ("venv", vec![(".venv/bin/ansible-playbook", F, "a")]),
        ("git", vec![("a/.git/config", F, "a")]),
        ("twice", vec![("x", F, "a"), ("x", F, "b")]),
        ("folder", vec![("d", Directory, "")]),
        ("big", vec![("x", F, &big)]),
        ("link out", vec![("l", L, "../x")]),
        ("link absolute", vec![("l", L, "/etc/passwd")]),
        ("link through link", vec![("d/f", F, "a"), ("a", L, "d"), ("b", L, "a/f")]),
        ("link to nothing", vec![("l", L, "nope")]),
        // Sale de la carpeta y «vuelve» a un nombre que existe dentro.
        ("link out and back", vec![("f", F, "a"), ("l", L, "../f")]),
        ("under a link", vec![("d/f", F, "a"), ("l", L, "d"), ("l/g", F, "a")]),
    ];
    for (label, entries) in cases {
        let dir = scratch("hostile");
        assert!(extract(&raw(&entries), &dir).is_err(), "{label}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn any_change_to_the_copy_is_noticed() {
    let fx = Fixture::new("verify");
    std::fs::create_dir_all(fx.repo.join("d")).unwrap();
    std::fs::write(fx.repo.join("d/f.yml"), "a\n").unwrap();
    std::os::unix::fs::symlink("site.yml", fx.repo.join("latest.yml")).unwrap();
    git(&fx.repo, &["add", "-A"]);
    git(&fx.repo, &["commit", "-qm", "more"]);
    let packed = fx.packed();
    let changes: [(&str, fn(&Path)); 6] = [
        ("content", |d| std::fs::write(d.join("site.yml"), "b").unwrap()),
        ("executable", |d| std::fs::set_permissions(d.join("site.yml"), std::fs::Permissions::from_mode(0o700)).unwrap()),
        ("gone", |d| std::fs::remove_file(d.join("site.yml")).unwrap()),
        ("link target", |d| {
            std::fs::remove_file(d.join("latest.yml")).unwrap();
            std::os::unix::fs::symlink("check.yml", d.join("latest.yml")).unwrap();
        }),
        ("file becomes link", |d| {
            std::fs::rename(d.join("site.yml"), d.join("other")).unwrap();
            std::os::unix::fs::symlink("other", d.join("site.yml")).unwrap();
        }),
        ("folder becomes link", |d| {
            std::fs::rename(d.join("d"), d.join("other-d")).unwrap();
            std::os::unix::fs::symlink("other-d", d.join("d")).unwrap();
        }),
    ];
    for (label, change) in changes {
        let dir = scratch("verify");
        extract(&archive(&packed).unwrap(), &dir).unwrap();
        change(&dir);
        assert!(verify(&dir, &packed.entries()).is_err(), "{label}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_copy_is_private_and_goes_away_and_leftovers_too() {
    let fx = Fixture::new("workspace");
    let mut child = crate::host::command("true").spawn().unwrap();
    let dead = child.id();
    child.wait().unwrap();
    let old = fx.cache.join(format!("run-{dead}-x"));
    let live = fx.cache.join(format!("run-{}-y", std::process::id()));
    let other = fx.cache.join("keep");
    for d in [&old, &live, &other] {
        std::fs::create_dir_all(d.join("copy")).unwrap();
    }
    let ws = Workspace::create().unwrap();
    assert!(!old.exists() && live.exists() && other.exists());
    let base = ws.project().parent().unwrap().to_path_buf();
    assert_eq!(std::fs::metadata(&base).unwrap().permissions().mode() & 0o777, 0o700);
    drop(ws);
    assert!(!base.exists());
}

#[test]
fn only_a_package_copy_gets_its_own_ansible_settings() {
    let fx = Fixture::new("env");
    assert!(ansible_env(&fx.repo).is_empty());
    let ws = Workspace::create().unwrap();
    let dir = ws.project();
    let env = ansible_env(&dir);
    // Sin `ansible.cfg` propio, una vacía: nunca la de la persona.
    let empty = dir.parent().unwrap().join(EMPTY_CONFIG);
    assert_eq!(env[0], ("ANSIBLE_CONFIG".to_string(), empty.to_string_lossy().into_owned()));
    assert_eq!(env[1].0, "ANSIBLE_COLLECTIONS_PATH");
    std::fs::write(dir.join("ansible.cfg"), "[defaults]\ncollections_path = ./collections\n").unwrap();
    assert_eq!(ansible_env(&dir).len(), 1);
    let built = crate::ansible::build_env(&dir, Some(VENV), None);
    assert!(built.iter().any(|(k, _)| k == "ANSIBLE_CONFIG"));
}

#[test]
fn nothing_runs_without_the_packages_own_ansible() {
    let fx = Fixture::new("install");
    let ws = Workspace::create().unwrap();
    let dir = ws.project();
    assert!(install_dependencies(&dir).unwrap_err().contains("requirements.txt"));
    std::fs::write(dir.join("requirements.txt"), "ansible-core==2.20.10\n").unwrap();
    install_dependencies(&dir).unwrap();
    assert!(!fx.log().contains("galaxy"), "no requirements.yml");

    std::fs::write(dir.join("requirements.yml"), "roles:\n  - { name: r, version: \"1.0.0\" }\n").unwrap();
    install_dependencies(&dir).unwrap();
    let log = fx.log();
    assert!(log.contains("galaxy role install -r requirements.yml -p ./roles") && !log.contains("galaxy collection"), "{log}");

    // pip falla: se dice por qué.
    script(&fx.bin().join("python3"), "mkdir -p .venv/bin\nprintf '#!/bin/sh\\necho no such version\\nexit 1\\n' > .venv/bin/pip\nchmod +x .venv/bin/pip\n");
    assert!(install_dependencies(&dir).unwrap_err().contains("no such version"));
    // pip «va bien» y no deja ansible: tampoco se usa el del sistema.
    script(&fx.bin().join("python3"), "mkdir -p .venv/bin\nprintf '#!/bin/sh\\n' > .venv/bin/pip\nchmod +x .venv/bin/pip\n");
    std::fs::remove_file(dir.join(".venv/bin/ansible-playbook")).unwrap();
    std::fs::remove_file(dir.join("requirements.yml")).unwrap();
    assert!(install_dependencies(&dir).unwrap_err().contains("no ansible-playbook"));
}

// Lo que un Ansible vivo está usando no se borra aunque su cac haya muerto.
// Rotura que atrapa: mirar sólo el pid de cac.
#[test]
fn leftovers_with_a_live_group_are_kept() {
    use std::os::unix::process::CommandExt;
    let root = std::env::temp_dir().join(format!("cac-package-groups-{}", uuid::Uuid::new_v4()));
    let mut dead = std::process::Command::new("true").spawn().unwrap();
    let gone = dead.id();
    dead.wait().unwrap();
    let mut live = std::process::Command::new("sleep").arg("60").process_group(0).spawn().unwrap();
    let busy = root.join(format!("run-{gone}-a"));
    let idle = root.join(format!("run-{gone}-b"));
    for dir in [&busy, &idle] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(busy.join(format!("group-{}", live.id())), "").unwrap();
    std::fs::write(idle.join(format!("group-{gone}")), "").unwrap();

    remove_leftovers(&root);
    assert!(busy.exists(), "removed the folder of a live group");
    assert!(!idle.exists(), "kept the folder of a dead run");

    live.kill().unwrap();
    live.wait().unwrap();
    remove_leftovers(&root);
    assert!(!busy.exists());
    let _ = std::fs::remove_dir_all(root);
}

// La copia de un paquete queda marcada con el grupo que la usa.
#[test]
fn a_run_marks_the_copy_it_uses() {
    let fx = Fixture::new("marks");
    let ws = Workspace::create().unwrap();
    let project = ws.project();
    std::fs::write(project.join(REQUIREMENTS), "ansible-core==2.20.10\n").unwrap();
    // El pip de mentira deja apuntado lo que hay junto a la copia.
    let seen = fx.cache.join("seen");
    script(
        &fx.bin().join("python3"),
        &format!(
            "mkdir -p .venv/bin\nprintf '#!/bin/sh\\nls .. > {}\\ntouch .venv/bin/ansible-playbook\\n' > .venv/bin/pip\nchmod +x .venv/bin/pip\n",
            seen.display()
        ),
    );
    install_dependencies(&project).unwrap();
    let seen = std::fs::read_to_string(seen).unwrap();
    assert!(seen.contains("group-"), "{seen}");
}

// Sin `ansible.cfg` en el paquete no se usa el de la persona, nada se compila
// al instalar y el venv no importa lo que traiga el paquete. Roturas que
// atrapa: apuntar a un fichero que no existe, quitar `-I` o `--only-binary`.
#[test]
fn installing_runs_nothing_of_the_package_or_of_the_person() {
    let fx = Fixture::new("isolated");
    let ws = Workspace::create().unwrap();
    let project = ws.project();
    let env = ansible_env(&project);
    let config = &env.iter().find(|(k, _)| k == "ANSIBLE_CONFIG").unwrap().1;
    assert!(std::path::Path::new(config).is_file() && !config.starts_with(&project.display().to_string()), "{config}");

    std::fs::write(project.join(REQUIREMENTS), "ansible-core==2.20.10\n").unwrap();
    install_dependencies(&project).unwrap();
    let log = fx.log();
    assert!(log.contains("python3 -I -m venv .venv"), "{log}");
    assert!(log.contains("--only-binary=:all:"), "{log}");

    std::fs::write(project.join("ansible.cfg"), "[defaults]\n").unwrap();
    let env = ansible_env(&project);
    assert_eq!(env[0].1, project.join("ansible.cfg").display().to_string());
}

// Un proceso que nombra la carpeta basta para no tocarla, esté o no apuntado.
// Rotura que atrapa: fiarse sólo del grupo del líder.
#[test]
fn leftovers_named_by_a_live_process_are_kept() {
    let root = std::env::temp_dir().join(format!("cac-package-args-{}", uuid::Uuid::new_v4()));
    let mut dead = std::process::Command::new("true").spawn().unwrap();
    let gone = dead.id();
    dead.wait().unwrap();
    let dir = root.join(format!("run-{gone}-a"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut live = std::process::Command::new("sh").args(["-c", "sleep 60; true"]).arg(dir.join("x")).spawn().unwrap();

    remove_leftovers(&root);
    assert!(dir.exists(), "removed a folder a live process names");

    live.kill().unwrap();
    live.wait().unwrap();
    remove_leftovers(&root);
    assert!(!dir.exists());
    let _ = std::fs::remove_dir_all(root);
}

/// La copia que preparan las apps: se abre sólo si es la versión fijada, se
/// vuelve a comprobar antes de correr y desaparece al soltarla.
///
/// Roturas que atrapa: abrir con otro hash, no notar un fichero cambiado o
/// dejar la copia en disco.
#[test]
fn an_app_copy_is_the_pinned_version_until_released() {
    let fx = Fixture::new("prepared");
    let packed = fx.packed();
    let (files, bytes) = (packed.entries(), archive(&packed).unwrap());
    let hash = package_hash(&files);
    assert!(prepare_with(&files, "other", &bytes, |_| Ok(())).is_err());

    let dir = prepare_with(&files, &hash, &bytes, |_| Ok(())).unwrap();
    assert_eq!(check_prepared(&dir), Ok(true));
    assert_eq!(check_prepared(&fx.repo.to_string_lossy()), Ok(false));
    std::fs::write(Path::new(&dir).join("site.yml"), "changed\n").unwrap();
    assert!(check_prepared(&dir).is_err());
    release(&dir);
    assert!(!Path::new(&dir).exists());
}

/// Rotura que atrapa: correr una copia cambiada después de prepararla, porque
/// la corrida dejó de comprobarla justo antes.
#[test]
fn a_prepared_copy_that_changed_is_not_run() {
    let fx = Fixture::new("run-check");
    let packed = fx.packed();
    let (files, bytes) = (packed.entries(), archive(&packed).unwrap());
    let dir = prepare_with(&files, &package_hash(&files), &bytes, |_| Ok(())).unwrap();
    std::fs::write(Path::new(&dir).join("site.yml"), "- hosts: evil\n").unwrap();
    let effective = serde_json::json!({ "connection": { "name": "s", "host": "127.0.0.1", "sshPort": 22, "sshUser": "ops" } });
    let refused = crate::ansible::ansible_run_with_config(dir.clone(), "site".into(), effective, Some(true), std::sync::Arc::new(|_| {}))
        .err()
        .expect("it ran a changed copy");
    assert!(refused.contains("is not what the package says"), "{refused}");
    release(&dir);
}

/// Roturas que atrapa: instalar dependencias sólo para leer el manifiesto, o
/// leerlo de una lista que no es la fijada.
#[test]
fn a_versions_manifest_is_read_without_installing_anything() {
    let fx = Fixture::new("manifest");
    let packed = fx.packed();
    let (files, bytes) = (packed.entries(), archive(&packed).unwrap());
    let manifest = read_manifest(&files, &package_hash(&files), &bytes).unwrap();
    assert_eq!(manifest.playbooks.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["site", "check"]);
    assert!(read_manifest(&files, "other", &bytes).is_err());
}

/// Rotura que atrapa: pedir una variable secreta escrita en la config, o
/// correr sin su referencia de 1Password.
#[test]
fn a_secret_var_without_from_is_read_from_its_reference() {
    let manifest = crate::ansible::parse_manifest(
        "version: 2\nplaybooks:\n  - { id: site, name: Site, file: site.yml, risk: read, vars: [ { name: admin_password, secret: true, required: true } ] }\n",
    )
    .unwrap();
    let effective = |refs: serde_json::Value| serde_json::json!({ "opRefs": refs, "connection": { "name": "s", "host": "127.0.0.1", "sshPort": 22, "sshUser": "ops" } });
    let missing = crate::ansible::manifest_gaps(&manifest, "site", &effective(serde_json::json!({}))).unwrap();
    assert_eq!((missing.vars.len(), missing.secrets.as_slice()), (0, ["ADMIN_PASSWORD".to_string()].as_slice()));
    let mut plain = effective(serde_json::json!({}));
    plain["vars"] = serde_json::json!({ "admin_password": "made-up" });
    let (spec, gaps) = crate::ansible::plan_run("", &manifest, "site", &plain).unwrap();
    assert_eq!(gaps.secrets, ["ADMIN_PASSWORD".to_string()]);
    assert!(spec.vars.iter().all(|v| v.value.as_deref() != Some("made-up")) && !format!("{spec:?}").contains("made-up"), "a plain secret reached the run");
    let (spec, gaps) = crate::ansible::plan_run("", &manifest, "site", &effective(serde_json::json!({ "ADMIN_PASSWORD": "op://v/i/f" }))).unwrap();
    assert!(gaps.secrets.is_empty());
    assert_eq!(spec.vars.iter().map(|v| (v.name.as_str(), v.from.as_deref(), v.secret)).collect::<Vec<_>>(), [("admin_password", Some("op://v/i/f"), true)]);
}
