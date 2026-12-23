//! `cac provision`: pedir y aplicar un playbook desde una terminal con la config
//! de cac, siguiendo el protocolo (decisión 4d28f4ab, diseño «Ejecución por
//! agentes con riesgo evaluado y protocolo»).
//!
//! Es la misma receta que el botón de la pestaña Provisioning
//! (`ansible::plan_run` + `ansible::run_playbook`), para `make` y para un agente
//! que trabaja en la terminal de una persona. Corre en esta máquina: las llaves
//! SSH las da el agente de 1Password y los secretos se leen con `op read`, que
//! piden aprobación. A cac sólo le llega el registro (con el token de
//! `CAC_TOKEN`, que necesita `servers:manage`), nunca un valor.
//!
//! ```text
//! cac provision plan    --server gstd --playbook swarm [--folder infra/ansible]
//! cac provision request --server gstd --playbook swarm [--reason "…"] [--folder …]
//! cac provision run     --server gstd --grant <petición> [--folder …]
//! cac provision publish --org <org> --package infra [--folder …] [--note "…"] [--yes]
//! cac provision link    --server gstd --package infra [--seq 3] [--yes]
//! ```
//!
//! Con un servidor cuya config apunta a un **paquete** no hay carpeta: se baja
//! la versión fijada, se comprueba, se instalan sus dependencias en la copia y
//! se corre desde ahí (`package.rs`).
//!
//! `request` abre la petición y corre el **ensayo** (`--check --diff`, no
//! cambia nada); cac lo evalúa. Sólo una lectura limpia queda autorizada en el
//! acto; lo demás lo aprueba una persona en la app. `run` sólo corre con una
//! autorización vigente, y después corre su `verify`.

use crate::ansible::{self, AnsibleEvent, Manifest, PlaybookDef, RunSpec};
use crate::package;
use crate::server::{api_download, api_get, api_patch, api_post, api_put, cfg, urlencode, Cfg};
use base64::Engine as _;
use serde_json::{json, Value};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

/// Lo que se pide por la línea de comandos.
#[derive(Debug, PartialEq, Default)]
pub struct CliArgs {
    pub action: String,
    pub server: String,
    pub playbook: String,
    pub folder: String,
    pub grant: String,
    pub reason: String,
    pub org: String,
    pub package: String,
    pub note: String,
    pub seq: i64,
    /// Sin esto, `publish` y `link` sólo dicen lo que harían.
    pub yes: bool,
}

const USAGE: &str = "usage:
  cac provision plan    --server <name or id> --playbook <id> [--folder <ansible project>]
  cac provision request --server <name or id> --playbook <id> [--reason <why>] [--folder …]
  cac provision run     --server <name or id> --grant <request id> [--folder …]
  cac provision publish --org <name or id> --package <name> [--folder …] [--note <text>] [--yes]
  cac provision link    --server <name or id> --package <name> [--seq <n>] [--yes]
A server whose config points to a package runs from it: no --folder.";

pub fn parse_args(args: &[String]) -> Result<CliArgs, String> {
    let mut it = args.iter().skip_while(|a| a.as_str() != "provision").skip(1);
    let action = it.next().cloned().ok_or(USAGE)?;
    if !["run", "plan", "request", "publish", "link"].contains(&action.as_str()) {
        return Err(USAGE.into());
    }
    let mut a = CliArgs { action, ..Default::default() };
    while let Some(flag) = it.next() {
        if flag == "--yes" {
            a.yes = true;
            continue;
        }
        let val = it.next().cloned().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--server" => a.server = val,
            "--playbook" => a.playbook = val,
            "--folder" => a.folder = val,
            "--grant" => a.grant = val,
            "--reason" => a.reason = val,
            "--org" => a.org = val,
            "--package" => a.package = val,
            "--note" => a.note = val,
            "--seq" => a.seq = val.parse().map_err(|_| "--seq needs a number".to_string())?,
            _ => return Err(format!("unknown option {flag}\n{USAGE}")),
        }
    }
    if a.action == "publish" {
        if a.org.is_empty() || a.package.is_empty() {
            return Err(USAGE.into());
        }
        return Ok(a);
    }
    if a.server.is_empty() || (a.action == "link" && a.package.is_empty()) {
        return Err(USAGE.into());
    }
    match a.action.as_str() {
        // Correr es siempre con una autorización: el playbook sale de ella,
        // no de lo que se escriba aquí.
        "run" if a.grant.is_empty() => Err(format!(
            "`run` needs --grant: ask first with `cac provision request` (only a clean read is authorized at once; the rest is approved by a person in the app)\n{USAGE}"
        )),
        "run" if !a.playbook.is_empty() => Err("`run` takes the playbook from its grant: drop --playbook".into()),
        "plan" | "request" if a.playbook.is_empty() => Err(USAGE.into()),
        _ => Ok(a),
    }
}

/// El servidor por id o por nombre exacto. Dos con el mismo nombre (en orgs
/// distintas) es un error que pide el id: aplicar a la máquina equivocada no
/// se deshace.
pub fn pick_server(servers: &Value, wanted: &str) -> Result<Value, String> {
    let all = servers.as_array().cloned().unwrap_or_default();
    if let Some(s) = all.iter().find(|s| s["id"].as_str() == Some(wanted)) {
        return Ok(s.clone());
    }
    let named: Vec<&Value> = all.iter().filter(|s| s["name"].as_str() == Some(wanted)).collect();
    match named.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!("no server called `{wanted}` (list_servers, or pass its id)")),
        _ => Err(format!("more than one server is called `{wanted}`: pass its id")),
    }
}

pub fn main(args: Vec<String>) -> i32 {
    crate::interrupt::watch();
    let result = run(args);
    // Cortado: el código es el de la señal, pase lo que pase con lo demás.
    let signal = crate::interrupt::signal();
    if signal != 0 {
        package::remove_own();
        return 128 + signal;
    }
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("cac provision: {e}");
            2
        }
    }
}

/// Lo común: el servidor, su config efectiva y de dónde salen los playbooks
/// (la carpeta local, o la copia del paquete al que apunta la config).
struct Context {
    c: Cfg,
    folder: String,
    project: String,
    manifest: Manifest,
    server: Value,
    server_id: String,
    effective: Value,
    package: Option<PackageCopy>,
}

/// La copia de usar y tirar de una versión. Se borra al soltarla.
struct PackageCopy {
    workspace: package::Workspace,
    files: Vec<package::Entry>,
    hash: String,
    /// La publicó un token y no una persona desde la app.
    by_token: bool,
}

fn locate(c: &Cfg, server: &str) -> Result<(Value, String), String> {
    let server = pick_server(&api_get(c, "/api/v1/servers")?, server)?;
    let id = server["id"].as_str().unwrap_or_default().to_string();
    Ok((server, id))
}

fn effective_of(c: &Cfg, server_id: &str, seq: i64) -> Result<Value, String> {
    let q = if seq > 0 { format!("?seq={seq}") } else { String::new() };
    api_get(c, &format!("/api/v1/servers/{}/config/effective{q}", urlencode(server_id)))
}

fn local_folder(folder: &str) -> Result<(std::path::PathBuf, Manifest), String> {
    let path = std::fs::canonicalize(folder).map_err(|e| format!("{folder}: {e}"))?;
    let manifest = ansible::require_manifest(&path.to_string_lossy())?;
    Ok((path, manifest))
}

const TOKEN_NOTICE: &str = "this package version was published with a token (an agent or a terminal), not by a person in the app";

/// Ansible no corre en Windows: que se diga antes de bajar e instalar nada.
fn ensure_platform(windows: bool) -> Result<(), String> {
    if windows {
        return Err("Ansible doesn't run on Windows".into());
    }
    Ok(())
}

/// `seq` es la versión de la config (0 = la actual). `install` deja la copia de
/// un paquete lista para correr; sin él sólo se baja y se comprueba.
fn context_with(c: Cfg, server: &str, folder: &str, seq: i64, install: bool) -> Result<Context, String> {
    // Una carpeta que se nombra se mira antes de hablar con cac.
    if !folder.is_empty() {
        local_folder(folder)?;
    }
    let (server, server_id) = locate(&c, server)?;
    let effective = effective_of(&c, &server_id, seq)?;
    let pinned = effective.get("package").filter(|p| p.is_object()).cloned();
    let Some(pinned) = pinned else {
        let (path, manifest) = local_folder(if folder.is_empty() { "." } else { folder })?;
        let folder = path.to_string_lossy().into_owned();
        let project = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return Ok(Context { c, folder, project, manifest, server, server_id, effective, package: None });
    };
    let name = pinned["name"].as_str().unwrap_or_default().to_string();
    if !folder.is_empty() {
        return Err(format!("this server runs from the package `{name}`, not from a folder: drop --folder"));
    }
    if install {
        ensure_platform(cfg!(windows))?;
    }
    let copy = fetch_package(&c, server["orgId"].as_str().unwrap_or_default(), &pinned)?;
    let dir = copy.workspace.project();
    if install {
        // Antes de instalar nada suyo. A stderr: en el MCP stdout es el protocolo.
        if copy.by_token {
            eprintln!("cac provision: {TOKEN_NOTICE}");
        }
        package::install_dependencies(&dir)?;
    }
    let folder = dir.to_string_lossy().into_owned();
    let mut manifest = ansible::require_manifest(&folder)?;
    // Ausente equivale a `.venv`: nunca el Ansible del sistema.
    manifest.venv = Some(package::VENV.into());
    Ok(Context { c, folder, project: name, manifest, server, server_id, effective, package: Some(copy) })
}

/// Baja la versión fijada en la config y comprueba que es ésa: la lista de
/// ficheros tiene que dar el hash fijado, y lo extraído ser la lista.
fn fetch_package(c: &Cfg, org: &str, pinned: &Value) -> Result<PackageCopy, String> {
    let (id, seq) = (pinned["id"].as_str().unwrap_or_default(), pinned["seq"].as_i64().unwrap_or(0));
    let hash = pinned["hash"].as_str().unwrap_or_default().to_string();
    let base = format!(
        "/api/v1/organizations/{}/provisioning-packages/{}/versions/{seq}",
        urlencode(org),
        urlencode(id)
    );
    let version = api_get(c, &base)?;
    let files: Vec<package::Entry> =
        serde_json::from_value(version["files"].clone()).map_err(|e| format!("the package's file list: {e}"))?;
    if hash.is_empty() || package::package_hash(&files) != hash {
        return Err("the package's file list does not match the hash the config pins: nothing runs".into());
    }
    let (bytes, _, _) = api_download(c, &format!("{base}/archive"))?;
    let workspace = package::Workspace::create()?;
    let dir = workspace.project();
    package::extract(&bytes, &dir)?;
    // El hash de lo extraído: la lista entera y nada más.
    package::verify(&dir, &files)?;
    if count_entries(&dir)? != files.len() {
        return Err("the package carries files its list does not name: nothing runs".into());
    }
    let by_token = version["source"].as_str() == Some("mcp");
    Ok(PackageCopy { workspace, files, hash, by_token })
}

fn count_entries(dir: &std::path::Path) -> Result<usize, String> {
    let mut n = 0;
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            n += count_entries(&entry.path())?;
        } else {
            n += 1;
        }
    }
    Ok(n)
}

impl Context {
    /// Justo antes de cada ensayo y ejecución: la copia sigue siendo la versión.
    fn verify_copy(&self) -> Result<(), String> {
        match &self.package {
            Some(p) => package::verify(&p.workspace.project(), &p.files),
            None => Ok(()),
        }
    }
    fn package_hash(&self) -> &str {
        self.package.as_ref().map(|p| p.hash.as_str()).unwrap_or("")
    }
    fn requests_path(&self) -> String {
        requests_path(&self.server_id)
    }
    fn name(&self) -> &str {
        self.server["name"].as_str().unwrap_or(&self.server_id)
    }
}

fn requests_path(server_id: &str) -> String {
    format!("/api/v1/servers/{}/provisioning-requests", urlencode(server_id))
}

/// Lo que se comprueba sin abrir nada en cac ni tocar el servidor. Devuelve la
/// config efectiva.
pub(crate) fn check_ready(c: Cfg, server: &str, playbook_id: &str, folder: &str) -> Result<Value, String> {
    let ctx = context_with(c, server, folder, 0, false)?;
    let (spec, gaps) = ansible::plan_run(&ctx.folder, &ctx.manifest, playbook_id, &ctx.effective)?;
    gaps.check()?;
    // La copia de un paquete se instala al pedir: aquí no hay venv que mirar.
    if ctx.package.is_none() {
        ansible::check_preflight(&spec)?;
    }
    Ok(ctx.effective.clone())
}

/// Publica (o enseña lo que publicaría) la carpeta como versión de un paquete.
pub(crate) fn publish_with(c: Cfg, org: &str, name: &str, folder: &str, note: &str, publish: bool) -> Result<Value, String> {
    let path = std::fs::canonicalize(folder).map_err(|e| format!("{folder}: {e}"))?;
    let packed = package::collect(&path)?;
    let orgs = api_get(&c, "/api/v1/organizations")?;
    let orgs = orgs.as_array().cloned().unwrap_or_default();
    let named: Vec<&Value> =
        orgs.iter().filter(|o| o["id"].as_str() == Some(org) || o["name"].as_str() == Some(org)).collect();
    let [org] = named.as_slice() else {
        return Err(format!("no single organization called `{org}`: pass its id"));
    };
    let base = format!(
        "/api/v1/organizations/{}/provisioning-packages",
        urlencode(org["id"].as_str().unwrap_or_default())
    );
    let existing = find_package(&api_get(&c, &base)?, name);
    let hash = package::package_hash(&packed.entries());
    let mut out = json!({
        "published": false,
        "organization": org["name"],
        "package": name,
        "newPackage": existing.is_none(),
        "commit": packed.commit,
        "repo": packed.repo,
        "files": packed.files.iter().map(|(e, _)| e.path.clone()).collect::<Vec<_>>(),
        "leftOut": packed.left_out,
        "bytes": packed.size(),
        "hash": hash,
    });
    if !publish {
        return Ok(out);
    }
    let archive = package::archive(&packed)?;
    let id = match existing {
        Some(p) => p["id"].clone(),
        None => api_post(&c, &base, json!({ "name": name }))?["id"].clone(),
    };
    let version = api_post(
        &c,
        &format!("{base}/{}/versions", urlencode(id.as_str().unwrap_or_default())),
        json!({
            "archive": base64::engine::general_purpose::STANDARD.encode(archive),
            "repo": packed.repo,
            "commit": packed.commit,
            "note": note,
        }),
    )?;
    if version["hash"].as_str() != Some(hash.as_str()) {
        return Err(format!("cac stored a different content than what was packed (hash {})", version["hash"]));
    }
    out["published"] = json!(true);
    out["seq"] = version["seq"].clone();
    out["created"] = version["created"].clone();
    Ok(out)
}

fn find_package(list: &Value, name: &str) -> Option<Value> {
    list.as_array()?.iter().find(|p| p["name"].as_str() == Some(name.trim())).cloned()
}

fn publish_command(a: &CliArgs) -> Result<i32, String> {
    let folder = if a.folder.is_empty() { "." } else { &a.folder };
    let out = publish_with(cfg()?, &a.org, &a.package, folder, &a.note, a.yes)?;
    let text = |k: &str| out[k].as_str().unwrap_or("").to_string();
    let list = |k: &str| out[k].as_array().cloned().unwrap_or_default();
    for f in list("files") {
        println!("  {}", f.as_str().unwrap_or(""));
    }
    for f in list("leftOut") {
        println!("  (no se sube) {}", f.as_str().unwrap_or(""));
    }
    println!(
        "cac provision: {} ficheros, {} bytes, commit {} → paquete «{}»{} de la organización «{}»",
        list("files").len(),
        out["bytes"],
        text("commit").chars().take(12).collect::<String>(),
        a.package,
        if out["newPackage"] == true { " (nuevo)" } else { "" },
        text("organization"),
    );
    match (out["published"] == true, out["created"] == true) {
        (false, _) => println!("cac provision: no se subió nada; con --yes se publica"),
        (true, true) => println!("cac provision: publicada la versión {}", out["seq"]),
        (true, false) => println!("cac provision: ese contenido ya era la versión {}", out["seq"]),
    }
    Ok(0)
}

/// Apunta la config del servidor a un paquete. Sólo manda el paquete: cac
/// conserva la plantilla, las variables y las referencias.
fn link_command(a: &CliArgs) -> Result<i32, String> {
    link_with(cfg()?, a)
}

fn link_with(c: Cfg, a: &CliArgs) -> Result<i32, String> {
    let (server, server_id) = locate(&c, &a.server)?;
    let org = server["orgId"].as_str().unwrap_or_default();
    let base = format!("/api/v1/organizations/{}/provisioning-packages", urlencode(org));
    let found = find_package(&api_get(&c, &base)?, &a.package)
        .ok_or_else(|| format!("the server's organization has no package `{}`", a.package))?;
    let version = if a.seq > 0 { a.seq.to_string() } else { "la última".to_string() };
    let name = server["name"].as_str().unwrap_or(&server_id);
    if !a.yes {
        println!("cac provision: {name} correría desde «{}» (versión {version}); con --yes se guarda", a.package);
        return Ok(0);
    }
    let saved = api_put(
        &c,
        &format!("/api/v1/servers/{}/config", urlencode(&server_id)),
        json!({ "packageId": found["id"], "packageSeq": a.seq }),
    )?;
    println!("cac provision: {name} corre desde «{}» v{} (config v{})", a.package, saved["packageSeq"], saved["seq"]);
    Ok(0)
}

fn playbook<'a>(m: &'a Manifest, id: &str) -> Result<&'a PlaybookDef, String> {
    m.playbooks
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("`{id}` is not a playbook of {}", ansible::MANIFEST_FILE))
}

fn run(args: Vec<String>) -> Result<i32, String> {
    let a = parse_args(&args)?;
    package::sweep();
    match a.action.as_str() {
        "plan" => plan(&a),
        "publish" => publish_command(&a),
        "link" => link_command(&a),
        "request" => {
            let out = request(&a.server, &a.playbook, &a.reason, &a.folder, true)?;
            print_request(&out);
            Ok(if out["status"] == "approved" || out["status"] == "awaiting_approval" { 0 } else { 1 })
        }
        _ => run_grant(cfg()?, &a),
    }
}

fn plan(a: &CliArgs) -> Result<i32, String> {
    let ctx = context_with(cfg()?, &a.server, &a.folder, 0, false)?;
    let effective = &ctx.effective;
    let (spec, gaps) = ansible::plan_run(&ctx.folder, &ctx.manifest, &a.playbook, effective)?;
    let pb = playbook(&ctx.manifest, &a.playbook)?;
    println!(
        "cac provision: {} → {} (config v{}{}), risk {}",
        a.playbook,
        ctx.name(),
        effective["configSeq"].as_i64().unwrap_or(0),
        effective["templateName"].as_str().map(|t| format!(", plantilla «{t}»")).unwrap_or_default(),
        pb.risk.as_deref().unwrap_or("?"),
    );
    // Sólo nombres: lo mismo que se apunta en cac.
    println!("variables: {}", spec.var_names().join(", "));
    match gaps.check() {
        Ok(()) => {
            println!("listo para pedir");
            Ok(0)
        }
        Err(e) => {
            println!("{e}");
            Ok(1)
        }
    }
}

/// Pasos 0 a 2 del protocolo: abre la petición con la config actual, corre el
/// ensayo y se lo manda a cac, que lo evalúa. Devuelve la petición tal como
/// queda (`approved` sólo si era una lectura limpia; si no,
/// `awaiting_approval`).
///
/// **Siempre en ensayo** (`check: true`): esta función no tiene camino para
/// correr un playbook de verdad. Es la que usa la herramienta MCP
/// `request_provisioning`, y una prueba lo fija.
pub fn request(server: &str, playbook_id: &str, reason: &str, folder: &str, echo: bool) -> Result<Value, String> {
    request_with(cfg()?, server, playbook_id, reason, folder, echo)
}

pub(crate) fn request_with(c: Cfg, server: &str, playbook_id: &str, reason: &str, folder: &str, echo: bool) -> Result<Value, String> {
    let ctx = context_with(c, server, folder, 0, true)?;
    let pb = playbook(&ctx.manifest, playbook_id)?;
    let risk = pb.risk.clone().ok_or_else(|| {
        format!("`{playbook_id}` declares no risk: {} needs version 2 with `risk`", ansible::MANIFEST_FILE)
    })?;
    let effective = &ctx.effective;
    let config_seq = effective["configSeq"].as_i64().unwrap_or(0);
    if config_seq < 1 {
        return Err(format!("{} has no config in cac yet (set_server_config)", ctx.name()));
    }
    let (spec, gaps) = ansible::plan_run(&ctx.folder, &ctx.manifest, playbook_id, effective)?;
    gaps.check()?;
    ansible::check_preflight(&spec)?;
    ctx.verify_copy()?;

    let req = api_post(
        &ctx.c,
        &ctx.requests_path(),
        json!({
            "playbook": playbook_id,
            "project": ctx.project,
            "risk": risk,
            "verify": pb.verify.clone().unwrap_or_default(),
            "rollback": pb.rollback.clone().unwrap_or_default(),
            "configSeq": config_seq,
            "reason": reason,
        }),
    )?;
    let _open = crate::interrupt::busy();
    let id = req["id"].as_str().unwrap_or_default().to_string();
    if echo {
        println!("cac provision: petición {id} · {playbook_id} ({risk}) → {} (config v{config_seq}) · ensayo…", ctx.name());
    }
    let (code, lines) = match dry_run(spec, echo) {
        Ok(res) => res,
        Err(e) => {
            // If a local step after opening the request fails (e.g. 1Password refused or the dry run was cancelled),
            // discard the un-rehearsed request so it never stays stuck in `checking`.
            let _ = api_post(&ctx.c, &format!("{}/{}/discard", ctx.requests_path(), urlencode(&id)), json!({}));
            return Err(e);
        }
    };
    let mut report = check_report(&lines, code.unwrap_or(-1));
    report["packageHash"] = json!(ctx.package_hash());
    let mut out = api_put(&ctx.c, &format!("{}/{}/check", ctx.requests_path(), urlencode(&id)), report)?;
    if ctx.package.as_ref().is_some_and(|p| p.by_token) && out.is_object() {
        out["packagePublishedByToken"] = json!(true);
    }
    Ok(out)
}

/// El ensayo: el mismo `RunSpec`, en `--check --diff`. No abre ninguna
/// ejecución en cac: lo que dice va en la petición.
fn dry_run(mut spec: RunSpec, echo: bool) -> Result<(Option<i32>, Vec<String>), String> {
    spec.check = true;
    let (code, cancelled, lines) = play(spec, echo)?;
    if cancelled {
        return Err("the dry run was cancelled".into());
    }
    Ok((code, lines))
}

/// Corre un spec y espera: código, si se canceló y la salida (ya tachada).
fn play(spec: RunSpec, echo: bool) -> Result<(Option<i32>, bool, Vec<String>), String> {
    let lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let (tx, rx) = mpsc::channel::<(Option<i32>, bool)>();
    let sink_lines = lines.clone();
    let tx = Mutex::new(tx);
    let sink: ansible::Sink = Arc::new(move |e| match e {
        AnsibleEvent::Line { stream, text } => {
            // Sin eco en el MCP: su stdout es el protocolo.
            if echo {
                use std::io::Write;
                let _ = if stream == "stderr" {
                    writeln!(std::io::stderr(), "{text}")
                } else {
                    writeln!(std::io::stdout(), "{text}")
                };
            }
            let mut l = sink_lines.lock().unwrap();
            l.push(text);
            let n = l.len();
            if n > 5000 {
                l.drain(..n - 5000);
            }
        }
        AnsibleEvent::Exit { code, cancelled } => {
            let _ = tx.lock().unwrap().send((code, cancelled));
        }
    });
    ansible::run_playbook(spec, sink)?;
    let (code, cancelled) = rx.recv().map_err(|e| e.to_string())?;
    let l = lines.lock().unwrap().clone();
    Ok((code, cancelled, l))
}

/// Pasos 4 y 5: corre con la autorización y, si sale bien, su verificación.
fn run_grant(c: Cfg, a: &CliArgs) -> Result<i32, String> {
    let (_, server_id) = locate(&c, &a.server)?;
    let req = api_get(&c, &format!("{}/{}", requests_path(&server_id), urlencode(&a.grant)))?;
    if req["status"] != "approved" {
        return Err(format!(
            "request {} is `{}`, not approved{}",
            a.grant,
            req["status"].as_str().unwrap_or("?"),
            if req["status"] == "awaiting_approval" { ": a person approves it in the app (Provisioning)" } else { "" }
        ));
    }
    let playbook_id = req["playbook"].as_str().unwrap_or_default().to_string();
    // La config aprobada dice de dónde se corre: su versión del paquete.
    let seq = req["configSeq"].as_i64().unwrap_or(0);
    let ctx = context_with(c, &a.server, &a.folder, seq, true)?;
    if req["packageHash"].as_str().unwrap_or("") != ctx.package_hash() {
        return Err("what was approved is not the package this config points to: ask again".into());
    }
    let pb = playbook(&ctx.manifest, &playbook_id)?;
    // El riesgo aprobado es el del manifiesto de ahora. Si alguien lo cambió
    // desde que se pidió, lo aprobado ya no es esto: se pide otra vez.
    if pb.risk.as_deref() != req["risk"].as_str() {
        return Err(format!(
            "`{playbook_id}` is `{}` in {} but was approved as `{}`: ask again",
            pb.risk.as_deref().unwrap_or("?"),
            ansible::MANIFEST_FILE,
            req["risk"].as_str().unwrap_or("?")
        ));
    }
    let effective = ctx.effective.clone();
    println!(
        "cac provision: {playbook_id} → {} (config v{seq}) con la autorización {}",
        ctx.name(),
        a.grant
    );
    let status = execute(&ctx, &effective, &playbook_id, &a.grant, seq)?;

    let verify = req["verify"].as_str().unwrap_or_default().to_string();
    if status == "succeeded" && req["risk"] != "read" && !verify.is_empty() {
        println!("cac provision: verificando con {verify}…");
        execute(&ctx, &effective, &verify, &a.grant, seq)?;
    }
    let done = api_get(&ctx.c, &format!("{}/{}", ctx.requests_path(), urlencode(&a.grant)))?;
    let final_status = done["status"].as_str().unwrap_or("?").to_string();
    println!("cac provision: la petición queda `{final_status}`");
    if final_status != "succeeded" {
        let rollback = req["rollback"].as_str().unwrap_or_default();
        let hint = if rollback.is_empty() {
            String::new()
        } else {
            format!(" Rollback propuesto: `{rollback}` (es otra petición; no corre solo).")
        };
        println!("cac provision:{hint}");
        // Paso 5: el aviso. Si el token no tiene `notify:me`, se dijo aquí.
        let _ = api_post(
            &ctx.c,
            "/api/v1/notifications/self",
            json!({
                "title": format!("{playbook_id} en {}: {final_status}", ctx.name()),
                "body": format!("La petición {} quedó {final_status}.{hint}", a.grant),
            }),
        );
        return Ok(1);
    }
    Ok(0)
}

/// Abre la ejecución gastando la autorización, corre y la cierra. Devuelve
/// cómo acabó.
fn execute(ctx: &Context, effective: &Value, playbook_id: &str, grant: &str, seq: i64) -> Result<String, String> {
    let (spec, gaps) = ansible::plan_run(&ctx.folder, &ctx.manifest, playbook_id, effective)?;
    gaps.check()?;
    // Antes de gastar la autorización.
    ctx.verify_copy()?;
    let target = spec.host.as_ref().map(|h| h.name.clone()).unwrap_or_default();
    // El backend compara el playbook con el de la autorización por su id.
    let started = api_post(
        &ctx.c,
        &format!("/api/v1/servers/{}/provisioning-runs", urlencode(&ctx.server_id)),
        json!({
            "kind": "playbook",
            "project": ctx.project,
            "playbook": playbook_id,
            "target": target,
            "varNames": spec.var_names(),
            "configSeq": seq,
            "requestId": grant,
            "packageHash": ctx.package_hash(),
        }),
    )?;
    let _open = crate::interrupt::busy();
    let backend_run = started["id"].as_str().unwrap_or_default().to_string();
    let finish = |body: Value| {
        let _ = api_patch(
            &ctx.c,
            &format!("/api/v1/servers/{}/provisioning-runs/{}", urlencode(&ctx.server_id), urlencode(&backend_run)),
            body,
        );
    };
    let (code, cancelled, l) = match play(spec, true) {
        Ok(r) => r,
        Err(e) => {
            finish(finish_body("failed", None, e.clone(), String::new(), true));
            return Err(e);
        }
    };
    let status = if cancelled { "cancelled" } else if code == Some(0) { "succeeded" } else { "failed" };
    finish(finish_body(status, code, play_recap(&l), log_tail(&l, 200), false));
    Ok(status.to_string())
}

/// El cierre de una ejecución. `not_started`: Ansible nunca arrancó (1Password
/// no contestó, el venv, el inventario), así que el servidor no se tocó y cac
/// devuelve la petición a `approved` con su misma autorización, en vez de
/// gastarla y obligar a rehacer ensayo y aprobación (jose, 3-nov-2026).
fn finish_body(status: &str, code: Option<i32>, summary: String, tail: String, not_started: bool) -> Value {
    json!({ "status": status, "exitCode": code, "summary": summary, "logTail": tail, "notStarted": not_started })
}

fn print_request(r: &Value) {
    println!(
        "cac provision: petición {} · {} ({}) → `{}`",
        r["id"].as_str().unwrap_or("?"),
        r["playbook"].as_str().unwrap_or("?"),
        r["risk"].as_str().unwrap_or("?"),
        r["status"].as_str().unwrap_or("?"),
    );
    for f in r["flags"].as_array().cloned().unwrap_or_default() {
        println!(
            "  [{}] {} {}",
            f["level"].as_str().unwrap_or(""),
            f["code"].as_str().unwrap_or(""),
            f["detail"].as_str().unwrap_or("")
        );
    }
    match r["status"].as_str() {
        Some("approved") => println!(
            "pre-autorizada (lectura limpia). Corre con: cac provision run --server {} --grant {}",
            r["serverId"].as_str().unwrap_or("?"),
            r["id"].as_str().unwrap_or("?")
        ),
        Some("awaiting_approval") => {
            println!("espera la aprobación de una persona en la app (Servidores → Provisioning → Peticiones)")
        }
        _ => {}
    }
}

/// Lo que dijo un ensayo, en la forma de `domain.ProvisioningCheck`: los hosts
/// y totales del recap, las tareas que cambiarían, los ficheros de los diffs y
/// el texto de esas tareas (ya tachado: viene de `run_playbook`).
pub fn check_report(lines: &[String], exit_code: i32) -> Value {
    let clean: Vec<String> = lines.iter().map(|l| strip_ansi(l)).collect();
    let (mut hosts, mut ok, mut changed, mut unreachable, mut failed) = (Vec::<String>::new(), 0, 0, 0, 0);
    let mut changed_tasks: Vec<String> = Vec::new();
    let mut paths: Vec<String> = Vec::new();
    let mut diff = String::new();

    let mut in_recap = false;
    let mut task = String::new();
    let mut section: Vec<String> = Vec::new();
    let mut section_changed = false;
    let flush = |section: &mut Vec<String>, changed: &mut bool, diff: &mut String| {
        if *changed {
            diff.push_str(&section.join("\n"));
            diff.push('\n');
        }
        section.clear();
        *changed = false;
    };
    for l in &clean {
        if l.starts_with("PLAY RECAP") {
            flush(&mut section, &mut section_changed, &mut diff);
            in_recap = true;
            continue;
        }
        if in_recap {
            if let Some((host, rest)) = l.split_once(" : ") {
                hosts.push(host.trim().to_string());
                for kv in rest.split_whitespace() {
                    let (k, v) = kv.split_once('=').unwrap_or(("", "0"));
                    let n: i64 = v.parse().unwrap_or(0);
                    match k {
                        "ok" => ok += n,
                        "changed" => changed += n,
                        "unreachable" => unreachable += n,
                        "failed" => failed += n,
                        _ => {}
                    }
                }
            }
            continue;
        }
        if let Some(rest) = l.strip_prefix("TASK [") {
            flush(&mut section, &mut section_changed, &mut diff);
            task = rest.split(']').next().unwrap_or("").to_string();
        }
        if l.starts_with("changed:") && !task.is_empty() {
            section_changed = true;
            if !changed_tasks.contains(&task) {
                changed_tasks.push(task.clone());
            }
        }
        for prefix in ["--- before: ", "+++ after: "] {
            if let Some(p) = l.strip_prefix(prefix) {
                let p = p.trim().to_string();
                if !p.is_empty() && !paths.contains(&p) {
                    paths.push(p);
                }
            }
        }
        section.push(l.clone());
    }
    flush(&mut section, &mut section_changed, &mut diff);
    json!({
        "hosts": hosts,
        "ok": ok,
        "changed": changed,
        "unreachable": unreachable,
        "failed": failed,
        "changedTasks": changed_tasks,
        "paths": paths,
        "diff": diff,
        "exitCode": exit_code,
        "failures": failures(lines),
        "logTail": log_tail(lines, CHECK_TAIL_LINES),
    })
}

/// Cuántas líneas del final de un ensayo se guardan en cac: lo que hace
/// falta para diagnosticarlo sin la pantalla de quien lo corrió (por MCP).
pub const CHECK_TAIL_LINES: usize = 80;
const MAX_FAILURES: usize = 20;
const MAX_FAILURE_CHARS: usize = 600;

/// Qué falló y por qué, de la salida de Ansible: una entrada por host y
/// tarea, con el mensaje.
///
/// El mensaje sale de la línea `[ERROR]: …` de esa tarea si la hay, porque es
/// la única que da el motivo cuando la tarea oculta su resultado (`no_log`: el
/// `fatal`/`failed` sólo dice «censored»). Si no, del `msg` del JSON del
/// `fatal`. Las líneas ya llegan tachadas (los secretos son `***`).
pub fn failures(lines: &[String]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut task = String::new();
    let mut error = String::new();
    for raw in lines {
        let l = strip_ansi(raw);
        if let Some(rest) = l.strip_prefix("TASK [") {
            task = rest.split(']').next().unwrap_or("").to_string();
            error.clear();
            continue;
        }
        if let Some(e) = l.strip_prefix("[ERROR]: ") {
            if error.is_empty() {
                error = e.trim().to_string();
            }
            continue;
        }
        let Some(rest) = l.strip_prefix("fatal: [").or_else(|| l.strip_prefix("failed: [")) else { continue };
        let host = rest.split(']').next().unwrap_or("").split(" -> ").next().unwrap_or("").to_string();
        let from_json = l
            .split_once("=> ")
            .and_then(|(_, j)| serde_json::from_str::<Value>(j).ok())
            .and_then(|v| v.get("msg").and_then(|m| m.as_str()).map(str::to_string))
            .unwrap_or_default();
        let message = if error.is_empty() { from_json } else { error.clone() };
        let message: String = message.chars().take(MAX_FAILURE_CHARS).collect();
        let dup = out.iter().any(|f| f["host"] == host.as_str() && f["task"] == task.as_str());
        if !dup && out.len() < MAX_FAILURES {
            out.push(json!({ "host": host, "task": task, "message": message }));
        }
    }
    out
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for d in chars.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// El `PLAY RECAP` del final, sin color (como `playRecap` de la app).
pub fn play_recap(lines: &[String]) -> String {
    match lines.iter().rposition(|l| strip_ansi(l).starts_with("PLAY RECAP")) {
        Some(i) => lines[i..]
            .iter()
            .map(|l| strip_ansi(l))
            .filter(|l| !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        None => String::new(),
    }
}

pub fn log_tail(lines: &[String], n: usize) -> String {
    lines[lines.len().saturating_sub(n)..]
        .iter()
        .map(|l| strip_ansi(l))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    // Una ejecución que muere antes de lanzar Ansible (1Password no contestó)
    // se cierra diciendo que no arrancó, y cac devuelve la petición a
    // `approved` con su autorización. Una que corrió, no. Roturas que atrapa:
    // perder `notStarted` del cierre; mandarlo también cuando Ansible corrió.
    #[test]
    fn a_run_that_never_started_says_so() {
        let dead = finish_body("failed", None, "cloudflare_dns_token: 1Password refused the connection".into(), String::new(), true);
        assert_eq!(dead["notStarted"], json!(true));
        assert_eq!(dead["status"], json!("failed"));
        let ran = finish_body("failed", Some(2), "gstd : ok=3 failed=1".into(), "…".into(), false);
        assert_eq!(ran["notStarted"], json!(false));
        assert_eq!(ran["exitCode"], json!(2));
        // Y el camino que lo manda es el del error al lanzar, no el del exit.
        let src = include_str!("provision_cli.rs");
        let launch_err = src.find("Err(e) => {\n            finish(finish_body(\"failed\", None, e.clone(), String::new(), true));").expect("el fallo al lanzar no dice notStarted");
        let exit = src.find("finish(finish_body(status, code, play_recap(&l), log_tail(&l, 200), false));").expect("el cierre normal manda notStarted");
        assert!(launch_err < exit);
    }

    #[test]
    fn the_command_line_is_read_and_checked() {
        let a = parse_args(&s(&["cac", "provision", "request", "--server", "gstd", "--playbook", "swarm", "--folder", "infra/ansible", "--reason", "Traefik"])).unwrap();
        assert_eq!(
            a,
            CliArgs {
                action: "request".into(),
                server: "gstd".into(),
                playbook: "swarm".into(),
                folder: "infra/ansible".into(),
                reason: "Traefik".into(),
                grant: String::new(),
                ..Default::default()
            }
        );
        assert_eq!(parse_args(&s(&["cac", "provision", "plan", "--server", "x", "--playbook", "y"])).unwrap().folder, "");
        assert_eq!(parse_args(&s(&["cac", "provision", "run", "--server", "x", "--grant", "g1"])).unwrap().grant, "g1");
        assert!(parse_args(&s(&["cac", "provision", "apply", "--server", "x", "--playbook", "y"])).is_err());
        assert!(parse_args(&s(&["cac", "provision", "request", "--server", "x"])).is_err());
        assert!(parse_args(&s(&["cac", "provision", "run", "--server"])).is_err());
        assert!(parse_args(&s(&["cac", "provision", "run", "--server", "x", "--grant", "g", "--limit", "z"])).is_err());
    }

    // Correr es siempre con una autorización, y el playbook es el de ella:
    // `run` sin `--grant`, o con un `--playbook` que podría no ser el
    // aprobado, no se acepta. Roturas que atrapa: quitar cualquiera de las dos
    // guardas de `parse_args`.
    #[test]
    fn running_always_takes_a_grant_and_its_playbook() {
        let e = parse_args(&s(&["cac", "provision", "run", "--server", "gstd", "--playbook", "swarm"])).unwrap_err();
        assert!(e.contains("--grant"), "{e}");
        let e = parse_args(&s(&["cac", "provision", "run", "--server", "gstd", "--grant", "g1", "--playbook", "k8s"])).unwrap_err();
        assert!(e.contains("--playbook"), "{e}");
    }

    // Por id, o por un nombre que no se repite. Rotura que atrapa: quedarse
    // con el primero de dos que se llaman igual.
    #[test]
    fn a_server_is_picked_by_id_or_by_a_name_that_is_not_repeated() {
        let servers = json!([
            { "id": "a1", "name": "gstd" },
            { "id": "b2", "name": "dev" },
            { "id": "c3", "name": "dev" },
        ]);
        assert_eq!(pick_server(&servers, "gstd").unwrap()["id"], "a1");
        assert_eq!(pick_server(&servers, "c3").unwrap()["id"], "c3");
        assert!(pick_server(&servers, "dev").unwrap_err().contains("id"));
        assert!(pick_server(&servers, "nadie").is_err());
    }

    #[test]
    fn the_recap_and_the_tail_have_no_colour() {
        let l = s(&["TASK [x]", "ok: [gstd]", "\x1b[0;32mPLAY RECAP\x1b[0m *****", "", "\x1b[0;33mgstd\x1b[0m : ok=3 changed=1"]);
        assert_eq!(play_recap(&l), "PLAY RECAP *****\ngstd : ok=3 changed=1");
        assert_eq!(log_tail(&l, 2), "\ngstd : ok=3 changed=1");
        assert_eq!(play_recap(&s(&["nada"])), "");
    }

    // El ensayo, leído como lo evalúa cac: hosts y totales del recap, sólo las
    // tareas que cambiarían (con su diff y sus ficheros), y nada de las que
    // no. Roturas que atrapa: contar una tarea `ok` como cambio, perder la
    // ruta de un diff (es lo que levanta `touches-access`), o leer el recap
    // como tarea.
    #[test]
    fn a_dry_run_is_read_into_what_cac_evaluates() {
        let out = s(&[
            "PLAY [swarm] ****",
            "TASK [Gathering Facts] ****",
            "ok: [gstd]",
            "TASK [Instalar Traefik] ****",
            "--- before: /etc/traefik/traefik.yml",
            "+++ after: /etc/traefik/traefik.yml",
            "@@ -1 +1 @@",
            "-old",
            "+new",
            "\x1b[0;33mchanged: [gstd]\x1b[0m",
            "TASK [Abrir 443] ****",
            "ok: [gstd]",
            "TASK [Endurecer sshd] ****",
            // Con `template`, el `after` es la plantilla de esta máquina: la
            // ruta del servidor sólo viene en el `before`.
            "--- before: /etc/ssh/sshd_config",
            "+++ after: /home/x/.ansible/tmp/sshd_config.j2",
            "changed: [gstd]",
            "PLAY RECAP ****",
            "gstd : ok=4 changed=2 unreachable=0 failed=0 skipped=1",
        ]);
        let r = check_report(&out, 0);
        assert_eq!(r["hosts"], json!(["gstd"]));
        assert_eq!((r["ok"].as_i64(), r["changed"].as_i64(), r["failed"].as_i64()), (Some(4), Some(2), Some(0)));
        assert_eq!(r["changedTasks"], json!(["Instalar Traefik", "Endurecer sshd"]));
        assert_eq!(r["paths"], json!(["/etc/traefik/traefik.yml", "/etc/ssh/sshd_config", "/home/x/.ansible/tmp/sshd_config.j2"]));
        let diff = r["diff"].as_str().unwrap();
        assert!(diff.contains("+new") && diff.contains("Endurecer sshd"), "{diff}");
        assert!(!diff.contains("Abrir 443") && !diff.contains("Gathering"), "{diff}");
        assert_eq!(r["exitCode"], 0);

        // Uno que no llega: el host está en el recap con unreachable.
        let r = check_report(&s(&["PLAY RECAP ****", "gstd : ok=0 changed=0 unreachable=1 failed=0"]), 4);
        assert_eq!((r["unreachable"].as_i64(), r["exitCode"].as_i64()), (Some(1), Some(4)));
        // Sin recap, ningún host: cac lo marca (host-count).
        assert_eq!(check_report(&s(&["ERROR! nada"]), 1)["hosts"], json!([]));
    }

    // `request` es la que usa el MCP: tiene que ensayar siempre. Se comprueba
    // en el texto de la función, porque correrla necesita cac y un servidor:
    // ningún camino suyo llama a `play` sin pasar por `dry_run`, y `dry_run`
    // pone `check`. Rotura que atrapa: que `request` corra el spec tal cual.
    // Lo que hace falta para diagnosticar un ensayo o una ejecución sin la
    // pantalla de quien la corrió (por MCP). Salidas reales de gstd,
    // 2-nov-2026. Roturas que atrapa: perder el motivo de una tarea con
    // `no_log` (sólo diría «censored»); tomar el host delegado
    // (`gstd -> localhost`) en vez del servidor; repetir la misma tarea por
    // cada elemento de un bucle; no llevar el log al informe.
    #[test]
    fn a_failure_says_which_task_and_why() {
        let out = s(&[
            "TASK [traefik : Registros DNS del servidor] ****",
            "[ERROR]: Task failed: Module failed: No zone found with name 76ceb04a6ad4b73126de517449eefc79",
            "Origin: /p/roles/traefik/tasks/main.yml:15:3",
            "failed: [gstd -> localhost] (item=(censored due to no_log)) => {\"censored\": \"the output has been hidden due to the fact that 'no_log: true' was specified for this result\", \"changed\": false}",
            "failed: [gstd -> localhost] (item=(censored due to no_log)) => {\"censored\": \"hidden\", \"changed\": false}",
            "TASK [Traefik en 1/1] ****",
            "fatal: [gstd]: FAILED! => {\"attempts\": 24, \"changed\": false, \"msg\": \"Command would have run if not in check mode\", \"rc\": 0}",
            "PLAY RECAP ****",
            "gstd : ok=15 changed=0 unreachable=0 failed=1",
        ]);
        let f = failures(&out);
        assert_eq!(
            f,
            vec![
                json!({ "host": "gstd", "task": "traefik : Registros DNS del servidor", "message": "Task failed: Module failed: No zone found with name 76ceb04a6ad4b73126de517449eefc79" }),
                json!({ "host": "gstd", "task": "Traefik en 1/1", "message": "Command would have run if not in check mode" }),
            ]
        );
        let r = check_report(&out, 2);
        assert_eq!(r["failures"], json!(f));
        assert!(r["logTail"].as_str().unwrap().ends_with("failed=1"));
        assert!(failures(&s(&["TASK [ok] ***", "ok: [gstd]"])).is_empty());
    }

    #[test]
    fn a_request_only_ever_dry_runs() {
        let src = include_str!("provision_cli.rs");
        let outer = src
            .split("pub fn request(")
            .nth(1)
            .and_then(|r| r.split("\n}\n").next())
            .expect("request()");
        assert!(outer.contains("request_with("), "request delegates to request_with");
        assert!(!outer.contains("play(") && !outer.contains("run_playbook") && !outer.contains("execute("));
        let body = src
            .split("pub(crate) fn request_with(")
            .nth(1)
            .and_then(|r| r.split("\n}\n").next())
            .expect("request_with()");
        assert!(body.contains("dry_run(spec"), "request_with does not dry-run");
        assert!(!body.contains("play(") && !body.contains("run_playbook") && !body.contains("execute("), "request_with runs something for real");
        let dry = src.split("fn dry_run(").nth(1).and_then(|r| r.split("\n}\n").next()).unwrap();
        assert!(dry.contains("spec.check = true;"), "dry_run does not enable --check");
    }

    // ─── Con paquete ──────────────────────────────────────────────────────────

    use crate::ansible::TEST_SEARCH_PATH;
    use crate::package::fixtures::{self, Route};

    /// Un cac con un servidor `s1` cuya config fija la versión 2 de `infra`.
    fn packaged(
        fx: &fixtures::Fixture,
        approved_hash: &str,
    ) -> (Cfg, std::sync::Arc<std::sync::Mutex<Vec<(String, String, Value)>>>) {
        let hash = package::package_hash(&fx.packed().entries());
        packaged_pinning(fx, hash, approved_hash)
    }

    // Quien pide ve si la versión la publicó un token. Rotura que atrapa: no
    // mirar `source`.
    #[test]
    fn whoever_asks_is_told_a_token_published_the_version() {
        let fx = fixtures::Fixture::new("by-token");
        fx.published_by("mcp");
        let (c, _) = packaged(&fx, "");
        let out = request_with(c, "box", "site", "why", "", false).unwrap();
        assert_eq!(out["packagePublishedByToken"], true);
    }

    /// Sirve lo de `fx` con la config fijando `hash`.
    fn packaged_pinning(
        fx: &fixtures::Fixture,
        hash: String,
        approved_hash: &str,
    ) -> (Cfg, std::sync::Arc<std::sync::Mutex<Vec<(String, String, Value)>>>) {
        let packed = fx.packed();
        let files: Vec<Value> = packed
            .entries()
            .iter()
            .map(|e| json!({ "path": e.path, "mode": e.mode, "sha256": e.sha256, "target": e.target }))
            .collect();
        let bytes = package::archive(&packed).unwrap();
        let source = fx.source();
        let approved = if approved_hash.is_empty() { hash.clone() } else { approved_hash.to_string() };
        let base = "/api/v1/organizations/o1/provisioning-packages/p1/versions/2";
        fixtures::fake_cac(move |method, path| {
            let data = |v: Value| Route::json(v);
            match (method, path) {
                ("GET", "/api/v1/servers") => data(json!([{ "id": "s1", "name": "box", "orgId": "o1" }])),
                ("GET", p) if p.starts_with("/api/v1/servers/s1/config/effective") => data(json!({
                    "configSeq": 7,
                    "package": { "id": "p1", "name": "infra", "seq": 2, "hash": hash },
                    "connection": { "name": "box", "host": "192.0.2.1", "sshPort": 22, "sshUser": "root" },
                    "vars": {}, "opRefs": {},
                })),
                ("GET", p) if p == base => data(json!({ "files": files, "source": source })),
                ("GET", p) if p == format!("{base}/archive") => Route::bytes(bytes.clone()),
                ("POST", "/api/v1/servers/s1/provisioning-requests") => data(json!({ "id": "req-1" })),
                ("PUT", "/api/v1/servers/s1/provisioning-requests/req-1/check") => data(json!({ "id": "req-1", "status": "approved" })),
                ("GET", "/api/v1/servers/s1/provisioning-requests/req-1") => data(json!({
                    "id": "req-1", "status": "approved", "playbook": "site", "risk": "change",
                    "verify": "check", "configSeq": 7, "packageHash": approved,
                })),
                ("POST", "/api/v1/servers/s1/provisioning-runs") => data(json!({ "id": "run-1" })),
                _ => data(Value::Null),
            }
        })
    }

    // Una aprobación corre con la config que se aprobó, no con la de ahora.
    #[test]
    fn a_grant_runs_with_the_config_that_was_approved() {
        let fx = fixtures::Fixture::new("approved-config");
        let (c, seen) = packaged(&fx, "");
        let a = CliArgs { server: "box".into(), grant: "req-1".into(), ..Default::default() };
        let _ = run_grant(c, &a);
        let seen = seen.lock().unwrap();
        let asked: Vec<&str> = seen.iter().map(|(_, p, _)| p.as_str()).filter(|p| p.contains("/config/effective")).collect();
        assert_eq!(asked, ["/api/v1/servers/s1/config/effective?seq=7"]);
        assert_eq!(posted(&seen, "POST", "/provisioning-runs")[0]["configSeq"], 7);
    }

    // `link` sin `--yes` no guarda, y al guardar sólo manda el paquete: lo
    // demás de la config lo conserva cac.
    #[test]
    fn link_saves_only_with_yes_and_only_the_package() {
        let routes = || {
            fixtures::fake_cac(|method, path| match (method, path) {
                ("GET", "/api/v1/servers") => Route::json(json!([{ "id": "s1", "name": "box", "orgId": "o1" }])),
                ("GET", "/api/v1/organizations/o1/provisioning-packages") => Route::json(json!([{ "id": "p1", "name": "infra" }])),
                _ => Route::json(json!({ "packageSeq": 3, "seq": 8 })),
            })
        };
        let mut a = CliArgs { server: "box".into(), package: "infra".into(), seq: 3, ..Default::default() };
        let (c, seen) = routes();
        assert_eq!(link_with(c, &a), Ok(0));
        assert!(seen.lock().unwrap().iter().all(|(m, _, _)| m == "GET"), "saved without --yes");

        a.yes = true;
        let (c, seen) = routes();
        assert_eq!(link_with(c, &a), Ok(0));
        let seen = seen.lock().unwrap();
        assert_eq!(posted(&seen, "PUT", "/api/v1/servers/s1/config"), [&json!({ "packageId": "p1", "packageSeq": 3 })]);
    }

    #[test]
    fn windows_is_told_before_anything_is_installed() {
        assert!(ensure_platform(true).unwrap_err().contains("Windows"));
        assert!(ensure_platform(false).is_ok());
        let source = include_str!("provision_cli.rs");
        let body = source.split("fn context_with(").nth(1).unwrap();
        assert!(body.find("ensure_platform(cfg!(windows))").unwrap() < body.find("fetch_package(&c").unwrap());
    }

    fn posted<'a>(seen: &'a [(String, String, Value)], method: &str, ends: &str) -> Vec<&'a Value> {
        seen.iter().filter(|(m, p, _)| m == method && p.ends_with(ends)).map(|(_, _, b)| b).collect()
    }

    // El ensayo de un servidor con paquete: sin carpeta, desde una copia que se
    // comprueba, con sus dependencias, y que se borra. Roturas que atrapa: usar
    // la carpeta, no instalar, no mandar el hash o el nombre, dejar la copia.
    #[test]
    fn a_packaged_server_is_rehearsed_from_a_copy_that_goes_away() {
        let fx = fixtures::Fixture::new("rehearse");
        let (c, seen) = packaged(&fx, "");
        let hash = package::package_hash(&fx.packed().entries());
        let out = request_with(c, "box", "site", "why", "", false).unwrap();
        assert_eq!(out["status"], "approved");
        assert_eq!(out.get("packagePublishedByToken"), None);
        let seen = seen.lock().unwrap();
        assert_eq!(posted(&seen, "POST", "/provisioning-requests")[0]["project"], "infra");
        assert_eq!(posted(&seen, "PUT", "/check")[0]["packageHash"], json!(hash));
        let log = fx.log();
        assert!(log.contains("-m venv .venv"), "{log}");
        assert!(log.contains("pip install --disable-pip-version-check --only-binary=:all: -r requirements.txt"), "{log}");
        assert!(log.contains("galaxy collection install -r requirements.yml -p ./collections"), "{log}");
        let ran = log.lines().find(|l| l.starts_with("playbook site.yml")).expect("ran");
        assert!(ran.contains("--check") && ran.contains(&format!("cwd={}", fx.cache.display())), "{ran}");
        assert_eq!(std::fs::read_dir(&fx.cache).unwrap().count(), 0, "the copy stayed");
    }

    // Una carpeta no manda sobre un paquete, y si lo que se baja no es lo
    // fijado no se abre nada ni se instala.
    #[test]
    fn a_packaged_server_takes_no_folder_and_nothing_unpinned() {
        let fx = fixtures::Fixture::new("refuse");
        let (c, seen) = packaged(&fx, "");
        let e = request_with(c, "box", "site", "why", &fx.repo.to_string_lossy(), false).unwrap_err();
        assert!(e.contains("--folder"), "{e}");
        assert!(posted(&seen.lock().unwrap(), "POST", "/provisioning-requests").is_empty());

        let (c, seen) = packaged(&fx, "");
        let other = fixtures::Fixture::new("refuse-other");
        other.commit("extra.yml", "- hosts: all\n");
        let bytes = package::archive(&other.packed()).unwrap();
        let (tampered, _) = fixtures::tamper_archive(c, bytes);
        let e = request_with(tampered, "box", "site", "why", "", false).unwrap_err();
        assert!(e.contains("nothing runs") || e.contains("not what the package says"), "{e}");
        assert!(posted(&seen.lock().unwrap(), "POST", "/provisioning-requests").is_empty());

        // Lista y archivo de otro contenido, de acuerdo entre sí, pero no con
        // el hash fijado.
        let (c, seen) = packaged_pinning(&other, package::package_hash(&fx.packed().entries()), "");
        let e = request_with(c, "box", "site", "why", "", false).unwrap_err();
        assert!(e.contains("does not match the hash"), "{e}");
        assert!(posted(&seen.lock().unwrap(), "POST", "/provisioning-requests").is_empty());
        assert!(!fx.log().contains("venv") && !other.log().contains("venv"), "installed something");
    }

    // Correr: se gasta la autorización diciendo qué se corre, con su verify, y
    // si la copia cambia entre las dos el verify no corre.
    #[test]
    fn a_granted_run_says_which_package_and_checks_the_copy_each_time() {
        let fx = fixtures::Fixture::new("run");
        let (c, seen) = packaged(&fx, "");
        let hash = package::package_hash(&fx.packed().entries());
        let args = CliArgs { action: "run".into(), server: "box".into(), grant: "req-1".into(), ..Default::default() };
        run_grant(c, &args).unwrap();
        {
            let seen = seen.lock().unwrap();
            let runs = posted(&seen, "POST", "/provisioning-runs");
            assert_eq!(runs.len(), 2, "the playbook and its verify");
            assert_eq!(runs[0]["packageHash"], json!(hash));
            assert_eq!(runs[0]["project"], "infra");
        }
        let log = fx.log();
        let plays: Vec<&str> = log.lines().filter(|l| l.starts_with("playbook ")).collect();
        assert!(plays[0].starts_with("playbook site.yml") && !plays[0].contains("--check"), "{plays:?}");
        assert!(plays[1].starts_with("playbook check.yml"), "{plays:?}");

        fx.make_playbook_edit_the_copy();
        let (c, seen) = packaged(&fx, "");
        let e = run_grant(c, &args).unwrap_err();
        assert!(e.contains("not what the package says"), "{e}");
        assert_eq!(posted(&seen.lock().unwrap(), "POST", "/provisioning-runs").len(), 1, "verify ran on a changed copy");
    }

    // Lo aprobado es esa versión: otra no corre ni gasta nada.
    #[test]
    fn another_version_than_the_approved_one_does_not_run() {
        let fx = fixtures::Fixture::new("approved");
        let (c, seen) = packaged(&fx, "0000");
        let args = CliArgs { action: "run".into(), server: "box".into(), grant: "req-1".into(), ..Default::default() };
        let e = run_grant(c, &args).unwrap_err();
        assert!(e.contains("ask again"), "{e}");
        assert!(posted(&seen.lock().unwrap(), "POST", "/provisioning-runs").is_empty());
        TEST_SEARCH_PATH.with(|p| *p.borrow_mut() = None);
    }

    // Publicar enseña primero; sólo con `publish` sube. Un rechazo dice qué
    // fichero y por qué.
    #[test]
    fn publishing_shows_first_and_says_why_it_was_refused() {
        let fx = fixtures::Fixture::new("publish");
        let hash = package::package_hash(&fx.packed().entries());
        let folder = fx.repo.to_string_lossy().into_owned();
        let answer = hash.clone();
        let reject = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let rejecting = reject.clone();
        let (c, seen) = fixtures::fake_cac(move |method, path| match (method, path) {
            ("GET", "/api/v1/organizations") => Route::json(json!([{ "id": "o1", "name": "Uno" }])),
            ("GET", _) => Route::json(json!([])),
            ("POST", p) if p.ends_with("/versions") => {
                if rejecting.load(std::sync::atomic::Ordering::SeqCst) {
                    Route::error(400, json!({ "error": "package-rejected", "data": { "violations": [{ "path": "a.yml", "code": "plaintext-secret", "line": 3 }] } }))
                } else {
                    Route::json(json!({ "seq": 1, "hash": answer, "created": true }))
                }
            }
            _ => Route::json(json!({ "id": "p1" })),
        });
        let out = publish_with(Cfg::for_test(c.base_url()), "Uno", "infra", &folder, "", false).unwrap();
        assert_eq!((out["published"].clone(), out["organization"].clone(), out["newPackage"].clone()), (json!(false), json!("Uno"), json!(true)));
        assert_eq!(out["hash"], json!(hash));
        assert!(seen.lock().unwrap().iter().all(|(m, _, _)| m == "GET"), "the preview wrote something");

        let out = publish_with(Cfg::for_test(c.base_url()), "o1", "infra", &folder, "n", true).unwrap();
        assert_eq!((out["published"].clone(), out["seq"].clone()), (json!(true), json!(1)));
        let sent = posted(&seen.lock().unwrap(), "POST", "/versions")[0].clone();
        assert_eq!(sent["commit"], json!(fx.packed().commit));
        assert!(!sent["archive"].as_str().unwrap().is_empty());

        reject.store(true, std::sync::atomic::Ordering::SeqCst);
        let e = publish_with(c, "Uno", "infra", &folder, "", true).unwrap_err();
        assert!(e.contains("a.yml:3 · plaintext-secret"), "{e}");
    }
}
