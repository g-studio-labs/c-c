//! Ansible desde la app (R7 del módulo de servidores).
//!
//! Los playbooks corren **en esta máquina**: las llaves ssh las da el agente de
//! 1Password y los secretos se leen con `op read` aquí mismo. cac sólo apunta
//! que se corrió, quién, contra qué y cómo acabó; nunca un valor.
//!
//! Lo que no se negocia, y está probado abajo:
//! - Ningún secreto va en la línea de comandos (se ve en `ps`). Las variables y
//!   la contraseña de sudo viajan en un fichero `0600` que se pasa con
//!   `-e @fichero` y se borra al acabar.
//! - Lo que se lee de 1Password se lee en Rust y no llega a la pantalla: el
//!   valor entra en el conjunto de lo que se tacha de la salida.
//! - Un playbook o un inventario sólo pueden estar dentro del proyecto.
//!
//! Dos formas de manifiesto. La v1 trae su inventario y sus referencias de
//! 1Password (los repos de cada cliente). La v2 (`infra/ansible`, desde el
//! 31-oct-2026) no trae ninguna de las dos: la config del servidor vive en cac,
//! y el inventario se genera aquí, de un solo host, con su conexión y sus
//! variables (`inventory_json`). El manifiesto v2 sólo dice qué variables pide
//! cada playbook y, de las secretas, el NOMBRE del secreto en la config del
//! servidor; un `op://` en él es un error.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// El fichero que describe un repo de Ansible para cac.
pub const MANIFEST_FILE: &str = "cac.playbooks.yml";

// ─── El manifest ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    #[serde(default = "one")]
    pub version: u32,
    /// El venv con `ansible-playbook`, relativo al proyecto (`.venv`).
    #[serde(default)]
    pub venv: Option<String>,
    /// v1: el inventario del repo. v2: vacío, lo genera la app desde cac.
    #[serde(default)]
    pub inventory: String,
    pub playbooks: Vec<PlaybookDef>,
    /// true = no había manifest y esto se dedujo mirando el repo.
    #[serde(default, skip_deserializing)]
    pub discovered: bool,
}

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlaybookDef {
    pub id: String,
    pub file: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// El grupo o host que toca, informativo (el `hosts:` del playbook).
    #[serde(default)]
    pub hosts: Option<String>,
    /// Si pide sudo. Sin `become_password_ref`, la app la pregunta.
    #[serde(default, rename = "become")]
    pub become_: bool,
    /// v1: la referencia `op://` de la contraseña de sudo.
    #[serde(default, alias = "become_password_ref")]
    pub become_password_ref: Option<String>,
    /// v2: el NOMBRE del secreto de la config del servidor que es la
    /// contraseña de sudo (`OPS_PASSWORD`).
    #[serde(default, alias = "become_password_from")]
    pub become_password_from: Option<String>,
    #[serde(default)]
    pub vars: Vec<VarDef>,
    /// v2: `read`, `change` o `destructive`. Es lo que cac mira cuando un
    /// agente pide aplicarlo: sólo `read` puede ir pre-autorizado (decisión
    /// 4d28f4ab).
    #[serde(default)]
    pub risk: Option<String>,
    /// El playbook `read` que comprueba que salió bien.
    #[serde(default)]
    pub verify: Option<String>,
    /// El que lo deshace, o `manual`. Nunca corre solo.
    #[serde(default)]
    pub rollback: Option<String>,
}

pub const RISK_READ: &str = "read";
pub const RISK_CHANGE: &str = "change";
pub const RISK_DESTRUCTIVE: &str = "destructive";
/// Un rollback que no es un playbook: se arregla a mano (la consola del
/// proveedor). Dicho, no callado.
pub const ROLLBACK_MANUAL: &str = "manual";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VarDef {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// v1: una referencia `op://…`. v2: el NOMBRE de un secreto de la config
    /// del servidor (`CLOUDFLARE_DNS_TOKEN`). Las dos se leen en Rust al correr,
    /// y son secretas.
    #[serde(default)]
    pub from: Option<String>,
    /// v2: el valor por defecto, del que nace una plantilla. Nunca para una
    /// variable secreta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    /// Si lo que se escribe a mano es secreto (se tacha de la salida).
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub required: bool,
    /// v2: qué forma tiene el valor, cuando el default no lo dice (una
    /// variable obligatoria no lo trae). Hoy sólo `list`: la pantalla la pide
    /// una por línea, y una lista escrita como un texto suelto se vuelve
    /// lista al correr, porque un `join` de Jinja sobre un texto lo parte
    /// letra a letra.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// Las formas que puede declarar una variable.
pub const VAR_KIND_LIST: &str = "list";

pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let m: Manifest = serde_yaml::from_str(text).map_err(|e| format!("{MANIFEST_FILE}: {e}"))?;
    if m.version != 1 && m.version != 2 {
        return Err(format!(
            "{MANIFEST_FILE}: unsupported version {}",
            m.version
        ));
    }
    let v2 = m.version == 2;
    if !v2 && m.inventory.is_empty() {
        return Err(format!("{MANIFEST_FILE}: version 1 needs its inventory"));
    }
    let mut ids = std::collections::HashSet::new();
    for p in &m.playbooks {
        if !ids.insert(&p.id) {
            return Err(format!(
                "{MANIFEST_FILE}: playbook id `{}` is repeated",
                p.id
            ));
        }
        for v in &p.vars {
            if !valid_var_name(&v.name) {
                return Err(format!(
                    "{MANIFEST_FILE}: `{}` is not a variable name",
                    v.name
                ));
            }
            if let Some(r) = &v.from {
                let ok = if v2 { valid_secret_name(r) } else { r.starts_with("op://") };
                if !ok {
                    return Err(format!(
                        "{MANIFEST_FILE}: `{}` comes from `{r}`, which is not {}",
                        v.name,
                        if v2 { "the NAME of a secret of the server's config (the reference lives in cac)" } else { "op://" }
                    ));
                }
            }
            if v2 && (v.secret || v.from.is_some()) && v.default.is_some() {
                return Err(format!("{MANIFEST_FILE}: `{}` is secret and cannot have a default", v.name));
            }
            if let Some(k) = &v.kind {
                if k != VAR_KIND_LIST {
                    return Err(format!("{MANIFEST_FILE}: `{}` has type `{k}`; the only type is `list`", v.name));
                }
                if v.default.as_ref().is_some_and(|d| !d.is_array()) {
                    return Err(format!("{MANIFEST_FILE}: `{}` is a list and its default is not", v.name));
                }
            }
        }
        if let Some(r) = &p.become_password_ref {
            if v2 {
                return Err(format!(
                    "{MANIFEST_FILE}: version 2 names the sudo secret with become_password_from, not a reference"
                ));
            }
            if !r.starts_with("op://") {
                return Err(format!(
                    "{MANIFEST_FILE}: become password `{r}` is not op://"
                ));
            }
        }
        if let Some(n) = &p.become_password_from {
            if !v2 || !valid_secret_name(n) {
                return Err(format!(
                    "{MANIFEST_FILE}: become_password_from `{n}` is not the name of a secret (version 2)"
                ));
            }
        }
    }
    if v2 {
        check_risks(&m)?;
    }
    Ok(m)
}

/// Cada playbook de un manifiesto v2 declara su riesgo; los que cambian o
/// destruyen nombran un `verify` que es un playbook de lectura de este mismo
/// manifiesto y un `rollback` que es otro playbook de aquí o `manual`. Un
/// verify que cambia algo no verificaría: lo que comprobaría es lo que acaba
/// de tocar.
fn check_risks(m: &Manifest) -> Result<(), String> {
    let risk_of = |id: &str| m.playbooks.iter().find(|p| p.id == id).and_then(|p| p.risk.clone());
    for p in &m.playbooks {
        let risk = p.risk.as_deref().unwrap_or("");
        match risk {
            RISK_READ => {}
            RISK_CHANGE | RISK_DESTRUCTIVE => {
                let verify = p.verify.as_deref().ok_or_else(|| {
                    format!("{MANIFEST_FILE}: `{}` is {risk} and needs a `verify` playbook", p.id)
                })?;
                if risk_of(verify).as_deref() != Some(RISK_READ) {
                    return Err(format!(
                        "{MANIFEST_FILE}: the verify of `{}` (`{verify}`) is not a `read` playbook of this manifest",
                        p.id
                    ));
                }
                let rollback = p.rollback.as_deref().ok_or_else(|| {
                    format!("{MANIFEST_FILE}: `{}` is {risk} and needs a `rollback` (a playbook, or `manual`)", p.id)
                })?;
                if rollback != ROLLBACK_MANUAL && risk_of(rollback).is_none() {
                    return Err(format!(
                        "{MANIFEST_FILE}: the rollback of `{}` (`{rollback}`) is not a playbook of this manifest",
                        p.id
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "{MANIFEST_FILE}: `{}` needs `risk: read`, `change` or `destructive`",
                    p.id
                ))
            }
        }
    }
    Ok(())
}

/// El nombre de un secreto en la config de un servidor, como lo valida cac
/// (`domain.SecretNamePattern`): `OPS_PASSWORD`.
pub fn valid_secret_name(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_uppercase() || ch == '_')
        && c.all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
        && s.len() <= 40
}

pub fn valid_var_name(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_')
        && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        && s.len() <= 120
}

/// Sin manifest: los `.yml` de las carpetas de playbooks de siempre, y el
/// inventario que diga `ansible.cfg` o el primero de los sitios habituales.
pub fn discover(project: &Path) -> Manifest {
    let mut playbooks = Vec::new();
    for dir in ["playbooks", "ansible/playbooks"] {
        let Ok(rd) = std::fs::read_dir(project.join(dir)) else {
            continue;
        };
        let mut files: Vec<String> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".yml") || n.ends_with(".yaml"))
            .collect();
        files.sort();
        for f in files {
            let stem = f
                .trim_end_matches(".yml")
                .trim_end_matches(".yaml")
                .to_string();
            playbooks.push(PlaybookDef {
                id: format!("{dir}/{stem}"),
                file: format!("{dir}/{f}"),
                name: stem,
                description: String::new(),
                hosts: None,
                become_: false,
                become_password_ref: None,
                become_password_from: None,
                vars: vec![],
                risk: None,
                verify: None,
                rollback: None,
            });
        }
    }
    let venv = [".venv", "venv"]
        .iter()
        .find(|v| project.join(v).join("bin").is_dir())
        .map(|v| v.to_string());
    Manifest {
        version: 1,
        venv,
        inventory: guess_inventory(project).unwrap_or_default(),
        playbooks,
        discovered: true,
    }
}

fn guess_inventory(project: &Path) -> Option<String> {
    if let Ok(cfg) = std::fs::read_to_string(project.join("ansible.cfg")) {
        for line in cfg.lines() {
            let l = line.trim();
            if let Some(rest) = l.strip_prefix("inventory") {
                if let Some(v) = rest.trim_start().strip_prefix('=') {
                    let v = v.trim();
                    if !v.is_empty() {
                        return Some(v.to_string());
                    }
                }
            }
        }
    }
    [
        "inventory.ini",
        "ansible/inventory.ini",
        "inventory/hosts.yml",
        "inventory/hosts.ini",
        "hosts",
        "inventory",
    ]
    .iter()
    .find(|p| project.join(p).exists())
    .map(|p| p.to_string())
}

// ─── Lo que se pide correr ────────────────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSpec {
    pub project_dir: String,
    #[serde(default)]
    pub venv: Option<String>,
    pub playbook: String,
    /// El inventario del repo (manifiesto v1). Con `host`, va vacío.
    #[serde(default)]
    pub inventory: String,
    /// El servidor, de la config de cac (manifiesto v2): el inventario se
    /// genera con él y sólo con él.
    #[serde(default)]
    pub host: Option<HostSpec>,
    #[serde(default)]
    pub limit: Option<String>,
    #[serde(default)]
    pub vars: Vec<RunVar>,
    /// Escrita a mano en la app. Sólo vive en memoria de Rust.
    #[serde(default)]
    pub become_password: Option<String>,
    #[serde(default)]
    pub become_password_ref: Option<String>,
    /// El ensayo: `--check --diff`. Ansible no cambia nada y dice qué
    /// cambiaría (paso 1 del protocolo).
    #[serde(default)]
    pub check: bool,
}

/// Un host del inventario generado: cómo se entra, a qué grupos pertenece (los
/// `hosts:` de los playbooks) y sus variables, ya combinadas en cac. **Ninguna
/// es secreta**: cac no deja guardar un secreto como variable, y aquí se
/// vuelve a comprobar (`validate`). Los secretos van por `vars`, al fichero
/// `0600`.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HostSpec {
    pub name: String,
    pub address: String,
    pub port: u16,
    pub user: String,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub vars: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunVar {
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub secret: bool,
}

/// Un camino relativo que no se sale del proyecto: sin `..`, sin raíz.
pub fn inside_project(rel: &str) -> bool {
    let p = Path::new(rel);
    !rel.is_empty()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// Un `--limit` hecho de nombres y operadores de patrón de Ansible. Que no se
/// lea como otra opción lo garantiza `build_args`, que lo pega con `=`.
pub fn valid_limit(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-:,!&*[]".contains(c))
}

pub fn validate(spec: &RunSpec) -> Result<(), String> {
    if !Path::new(&spec.project_dir).is_absolute() {
        return Err("the project folder has to be an absolute path".into());
    }
    if !inside_project(&spec.playbook) {
        return Err(format!(
            "`{}` is not a file inside the project",
            spec.playbook
        ));
    }
    match (&spec.host, spec.inventory.is_empty()) {
        (Some(_), false) => return Err("either the project's inventory or a host from cac, not both".into()),
        (None, true) => return Err("no inventory and no host to run against".into()),
        (None, false) if !inside_project(&spec.inventory) => {
            return Err(format!(
                "`{}` is not a file inside the project",
                spec.inventory
            ));
        }
        (Some(h), _) => validate_host(h)?,
        _ => {}
    }
    if let Some(v) = &spec.venv {
        if !inside_project(v) {
            return Err(format!("`{v}` is not a folder inside the project"));
        }
    }
    if let Some(l) = &spec.limit {
        if !valid_limit(l) {
            return Err(format!("`{l}` is not a host or group"));
        }
    }
    for v in &spec.vars {
        if !valid_var_name(&v.name) {
            return Err(format!("`{}` is not a variable name", v.name));
        }
        if let Some(r) = &v.from {
            if !r.starts_with("op://") {
                return Err(format!("`{}` comes from `{r}`, which is not op://", v.name));
            }
        }
    }
    Ok(())
}

/// Lo que no puede llegar como variable de un host: secretos con el nombre que
/// lee Ansible. cac ya no deja guardarlos; esto es la segunda puerta.
const SECRET_HOST_VARS: [&str; 5] = [
    "ansible_become_password",
    "ansible_become_pass",
    "ansible_password",
    "ansible_ssh_pass",
    "ansible_ssh_password",
];

fn validate_host(h: &HostSpec) -> Result<(), String> {
    let name_ok = !h.name.is_empty()
        && h.name.len() <= 100
        && h.name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    if !name_ok {
        return Err(format!("`{}` is not a host name", h.name));
    }
    // Una dirección, no una opción de ssh (`-oProxyCommand=…`).
    let addr_ok = !h.address.is_empty()
        && h.address.len() <= 255
        && !h.address.starts_with('-')
        && h.address.chars().all(|c| c.is_ascii_alphanumeric() || ".-:_".contains(c));
    if !addr_ok {
        return Err(format!("`{}` is not a host address", h.address));
    }
    if h.port == 0 {
        return Err("the ssh port can't be 0".into());
    }
    let user_ok = !h.user.is_empty()
        && h.user.len() <= 64
        && !h.user.starts_with('-')
        && h.user.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    if !user_ok {
        return Err(format!("`{}` is not a user name", h.user));
    }
    for g in &h.groups {
        if !valid_var_name(g) {
            return Err(format!("`{g}` is not a group name"));
        }
    }
    for k in h.vars.keys() {
        if !valid_var_name(k) {
            return Err(format!("`{k}` is not a variable name"));
        }
        if SECRET_HOST_VARS.contains(&k.to_ascii_lowercase().as_str()) {
            return Err(format!("`{k}` is a secret and can't travel as a host variable"));
        }
    }
    Ok(())
}

/// La variable de la config con las llaves públicas que entran al servidor.
/// Con ellas se elige qué llave ofrece `ssh` (ver `inventory_json`).
pub const AUTHORIZED_KEYS_VAR: &str = "ops_authorized_keys";

/// Las llaves públicas autorizadas del host, si la config las trae. Sólo
/// líneas de llave pública: nada que `ssh` pudiera leer como otra cosa.
pub fn authorized_keys(h: &HostSpec) -> Vec<String> {
    h.vars
        .get(AUTHORIZED_KEYS_VAR)
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|k| k.as_str())
                .map(|k| k.trim().to_string())
                .filter(|k| (k.starts_with("ssh-") || k.starts_with("ecdsa-") || k.starts_with("sk-")) && !k.contains('\n'))
                .collect()
        })
        .unwrap_or_default()
}

/// El inventario de un solo host, en el formato que lee el plugin `yaml` de
/// Ansible (JSON vale).
///
/// **Qué llave se ofrece.** Por IP, `ssh` ofrece todas las llaves del agente de
/// 1Password, y el servidor corta antes de llegar a la buena («Too many
/// authentication failures»): lo tapaba el alias de `~/.ssh/config` con
/// `IdentitiesOnly`. Aquí se ofrecen sólo las llaves que el servidor autoriza
/// (`identity_files`: sus públicas, en ficheros; el agente firma con la
/// privada), salvo que la config ya diga sus propios argumentos de ssh. Sus variables van como variables del **host**, con la
/// misma precedencia que tenían en `host_vars/` y `group_vars/`: un `set_fact`
/// o el `vars:` de un play las pisan, como antes. Con `-e` no se podría (lo
/// pisaría todo, también la vuelta a root@22 de la etapa 1).
pub fn inventory_json(h: &HostSpec, identity_files: &[PathBuf]) -> String {
    use serde_json::{json, Value};
    let mut vars = serde_json::Map::new();
    vars.insert("ansible_host".into(), json!(h.address));
    vars.insert("ansible_port".into(), json!(h.port));
    vars.insert("ansible_user".into(), json!(h.user));
    if !identity_files.is_empty() {
        let mut args = vec!["-o IdentitiesOnly=yes".to_string()];
        args.extend(identity_files.iter().map(|f| format!("-o IdentityFile={}", f.display())));
        vars.insert("ansible_ssh_extra_args".into(), json!(args.join(" ")));
    }
    // Lo de la config va encima: un `ansible_host` ahí es un alias de
    // `~/.ssh/config` elegido a propósito.
    for (k, v) in &h.vars {
        vars.insert(k.clone(), v.clone());
    }
    let mut hosts = serde_json::Map::new();
    hosts.insert(h.name.clone(), Value::Object(vars));
    let mut children = serde_json::Map::new();
    for g in h.groups.iter().filter(|g| g.as_str() != "all") {
        children.insert(g.clone(), json!({ "hosts": { h.name.clone(): {} } }));
    }
    json!({ "all": { "hosts": hosts, "children": children } }).to_string()
}

/// Los argumentos de `ansible-playbook`. Ningún valor: sólo dónde está el
/// fichero de variables. **Nunca** `--ask-become-pass`, que esperaría por un
/// teclado que aquí no hay. Con un inventario generado, `-i` es su fichero.
pub fn build_args(spec: &RunSpec, vars_file: &Path, inventory_file: Option<&Path>) -> Vec<String> {
    let inventory = match inventory_file {
        Some(p) => p.display().to_string(),
        None => spec.inventory.clone(),
    };
    let mut args = vec![spec.playbook.clone(), "-i".into(), inventory];
    if let Some(l) = spec.limit.as_ref().filter(|l| !l.is_empty()) {
        // Pegado con `=`: un valor nunca se lee como otra opción.
        args.push(format!("--limit={l}"));
    }
    args.push("-e".into());
    args.push(format!("@{}", vars_file.display()));
    if spec.check {
        args.push("--check".into());
        args.push("--diff".into());
    }
    args
}

fn base_search_path() -> Vec<PathBuf> {
    #[cfg(test)]
    if let Some(dirs) = TEST_SEARCH_PATH.with(|p| p.borrow().clone()) {
        return dirs;
    }
    let mut path: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin"]
        .iter()
        .map(PathBuf::from)
        .collect();
    // The app's PATH without any AppImage mount directories (see `appimage_cleanup`).
    let own: Vec<(String, String)> = std::env::vars().collect();
    let base = appimage_cleanup(&own).1.or_else(|| std::env::var("PATH").ok());
    if let Some(p) = base.filter(|p| !p.is_empty()) {
        path.extend(p.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    }
    path
}

#[cfg(test)]
thread_local! {
    /// Overrides system PATH directories in tests so preflight checks do not depend on the host machine.
    pub(crate) static TEST_SEARCH_PATH: std::cell::RefCell<Option<Vec<PathBuf>>> = const { std::cell::RefCell::new(None) };
}

/// El entorno: el venv delante en el PATH (con los sitios donde vive `op` en
/// una app abierta desde el escritorio, que no hereda el PATH de la shell), y
/// salida con color y sin búfer para verla en vivo.
pub fn build_env(
    project: &Path,
    venv: Option<&str>,
    agent_socket: Option<&str>,
) -> Vec<(String, String)> {
    let mut path: Vec<String> = Vec::new();
    if let Some(v) = venv {
        path.push(project.join(v).join("bin").to_string_lossy().into_owned());
    }
    path.extend(base_search_path().into_iter().map(|d| d.to_string_lossy().into_owned()));
    let mut env = vec![
        ("PATH".to_string(), path.join(":")),
        ("ANSIBLE_FORCE_COLOR".into(), "1".into()),
        ("PYTHONUNBUFFERED".into(), "1".into()),
        // Sin «¿confías en este host?» que nadie va a contestar.
        ("ANSIBLE_HOST_KEY_CHECKING".into(), "True".into()),
    ];
    if let Some(s) = agent_socket {
        env.push(("SSH_AUTH_SOCK".into(), s.to_string()));
    }
    env
}

/// Lo que la AppImage mete en el entorno y no puede llegar a Ansible: el
/// Python del venv heredaría `PYTHONHOME` y `PYTHONPATH` de la imagen y moriría
/// antes de empezar («Failed to import encodings module»). La limpieza vive en
/// `host.rs`, que la usa para todo lo que la app lanza.
pub use crate::host::appimage_cleanup;

fn without_appimage(cmd: &mut Command) {
    crate::host::clean(cmd);
}

/// Las variables, ya resueltas, como las lee `-e @fichero` (JSON vale).
pub fn vars_json(vars: &[(String, String)], become_password: Option<&str>) -> String {
    let mut m = serde_json::Map::new();
    for (k, v) in vars {
        m.insert(k.clone(), serde_json::Value::String(v.clone()));
    }
    if let Some(p) = become_password {
        m.insert(
            "ansible_become_password".into(),
            serde_json::Value::String(p.to_string()),
        );
    }
    serde_json::Value::Object(m).to_string()
}

/// Tacha los secretos de una línea de salida. Los de menos de cuatro
/// caracteres no se buscan: tacharían media salida sin proteger nada.
pub fn redact(line: &str, secrets: &[String]) -> String {
    let mut out = line.to_string();
    for s in secrets {
        if s.len() >= 4 {
            out = out.replace(s.as_str(), "***");
        }
    }
    out
}

// ─── Correr con la config de cac (manifiesto v2) ──────────────────────────────

/// Lo que falta para poder correr un playbook con la config de un servidor:
/// variables obligatorias sin valor y secretos sin referencia. Vacío = se puede.
#[derive(Serialize, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanGaps {
    pub vars: Vec<String>,
    pub secrets: Vec<String>,
}

/// Un nombre de host para el inventario a partir del nombre del servidor en
/// cac, que puede llevar espacios o acentos («clúster»).
pub fn inventory_name(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "_.-".contains(c) { c } else { '-' })
        .collect();
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { "server".into() } else { out }
}

/// De un playbook del manifiesto v2 y la config efectiva de un servidor (la
/// que da `GET /servers/{id}/config/effective`), lo que se corre: el host con
/// su conexión, sus variables (los defaults del manifiesto con la config
/// encima) y los secretos por referencia. Es la única receta: la usan la
/// pestaña Provisioning y `cac provision`, para que las dos apliquen lo mismo.
///
/// Devuelve también lo que falta; con algo faltando, `spec` no se corre.
pub fn plan_run(
    project_dir: &str,
    manifest: &Manifest,
    playbook_id: &str,
    effective: &serde_json::Value,
) -> Result<(RunSpec, PlanGaps), String> {
    if manifest.version != 2 {
        return Err(format!("{MANIFEST_FILE} is version {}: it carries its own inventory", manifest.version));
    }
    let pb = manifest
        .playbooks
        .iter()
        .find(|p| p.id == playbook_id)
        .ok_or_else(|| format!("`{playbook_id}` is not a playbook of {MANIFEST_FILE}"))?;
    let conn = effective.get("connection").ok_or("the effective config has no connection")?;
    let op_refs = effective.get("opRefs").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let ref_of = |name: &str| op_refs.get(name).and_then(|v| v.as_str()).map(str::to_string);

    let mut vars = serde_json::Map::new();
    for v in pb.vars.iter().filter(|v| !v.secret && v.from.is_none()) {
        if let Some(d) = &v.default {
            vars.insert(v.name.clone(), d.clone());
        }
    }
    if let Some(cfg) = effective.get("vars").and_then(|v| v.as_object()) {
        for (k, v) in cfg {
            vars.insert(k.clone(), v.clone());
        }
    }
    // Una lista que llegó como texto (una sola llave pegada en el JSON, o por
    // MCP) se vuelve lista: una por línea.
    for v in pb.vars.iter().filter(|v| v.kind.as_deref() == Some(VAR_KIND_LIST)) {
        if let Some(serde_json::Value::String(text)) = vars.get(&v.name) {
            let items: Vec<serde_json::Value> =
                text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| serde_json::Value::String(l.into())).collect();
            vars.insert(v.name.clone(), serde_json::Value::Array(items));
        }
    }

    let mut gaps = PlanGaps::default();
    let mut run_vars = Vec::new();
    for v in &pb.vars {
        match &v.from {
            Some(name) => match ref_of(name) {
                Some(r) => run_vars.push(RunVar { name: v.name.clone(), value: None, from: Some(r), secret: true }),
                None => gaps.secrets.push(name.clone()),
            },
            None if v.required && !vars.contains_key(&v.name) => gaps.vars.push(v.name.clone()),
            None => {}
        }
    }
    let become_password_ref = match (&pb.become_, &pb.become_password_from) {
        (true, Some(name)) => match ref_of(name) {
            Some(r) => Some(r),
            None => {
                if !gaps.secrets.contains(name) {
                    gaps.secrets.push(name.clone());
                }
                None
            }
        },
        _ => None,
    };

    let host = HostSpec {
        name: inventory_name(conn.get("name").and_then(|v| v.as_str()).unwrap_or("")),
        address: conn.get("host").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        port: conn.get("sshPort").and_then(|v| v.as_u64()).unwrap_or(22) as u16,
        user: conn.get("sshUser").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        groups: pb.hosts.iter().cloned().collect(),
        vars,
    };
    let spec = RunSpec {
        project_dir: project_dir.to_string(),
        venv: manifest.venv.clone(),
        playbook: pb.file.clone(),
        inventory: String::new(),
        host: Some(host),
        limit: None,
        vars: run_vars,
        become_password: None,
        become_password_ref,
        check: false,
    };
    Ok((spec, gaps))
}

/// Qué le falta a la config de un servidor para correr un playbook (la
/// pestaña lo enseña antes de dejar apretar).
pub fn ansible_plan_gaps(project_dir: String, playbook_id: String, effective: serde_json::Value) -> Result<PlanGaps, String> {
    let manifest = ansible_manifest(project_dir.clone())?;
    Ok(plan_run(&project_dir, &manifest, &playbook_id, &effective)?.1)
}

/// Corre un playbook con la config de cac de un servidor. Devuelve el id con
/// el que se cancela y los nombres de las variables (para el registro).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedRun {
    pub run_id: String,
    pub var_names: Vec<String>,
    pub target: String,
}

pub fn ansible_run_with_config(
    project_dir: String,
    playbook_id: String,
    effective: serde_json::Value,
    check: Option<bool>,
    on_event: Sink,
) -> Result<StartedRun, String> {
    let manifest = ansible_manifest(project_dir.clone())?;
    let (mut spec, gaps) = plan_run(&project_dir, &manifest, &playbook_id, &effective)?;
    gaps.check()?;
    // El ensayo del protocolo (`--check --diff`): la app lo corre antes de
    // pedir, igual que `cac provision request`.
    spec.check = check.unwrap_or(false);
    let var_names = spec.var_names();
    let target = spec.host.as_ref().map(|h| h.name.clone()).unwrap_or_default();
    let run_id = run_playbook(spec, on_event)?;
    Ok(StartedRun { run_id, var_names, target })
}

/// Lee la salida de un ensayo como lo que cac evalúa: la misma lectura que
/// hace `cac provision request`, para que la app y la terminal manden lo mismo.
pub fn ansible_check_report(lines: Vec<String>, exit_code: i32) -> serde_json::Value {
    crate::provision_cli::check_report(&lines, exit_code)
}

impl PlanGaps {
    /// Error con lo que falta, dicho para quien lo tiene que poner en cac.
    pub fn check(&self) -> Result<(), String> {
        let mut parts = Vec::new();
        if !self.vars.is_empty() {
            parts.push(format!("variables without a value: {}", self.vars.join(", ")));
        }
        if !self.secrets.is_empty() {
            parts.push(format!("secrets without a 1Password reference: {}", self.secrets.join(", ")));
        }
        if parts.is_empty() { Ok(()) } else { Err(format!("the server's config in cac is missing {}", parts.join("; "))) }
    }
}

impl RunSpec {
    /// Los nombres de lo que se le pasa al playbook, sin un valor: lo que se
    /// apunta en cac.
    pub fn var_names(&self) -> Vec<String> {
        let mut n: Vec<String> = self.vars.iter().map(|v| v.name.clone()).collect();
        if let Some(h) = &self.host {
            n.extend(h.vars.keys().cloned());
        }
        n.sort();
        n.dedup();
        n
    }
}

// ─── Herramientas, manifest e inventario (comandos) ───────────────────────────

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnsibleTools {
    pub platform_supported: bool,
    pub reason: String,
    pub ansible_playbook: Option<String>,
    pub op: Option<String>,
}

fn find_in(dirs: &[PathBuf], name: &str) -> Option<String> {
    dirs.iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

fn search_path(project: &Path, venv: Option<&str>) -> Vec<PathBuf> {
    build_env(project, venv, None)
        .into_iter()
        .find(|(k, _)| k == "PATH")
        .map(|(_, v)| v.split(':').map(PathBuf::from).collect())
        .unwrap_or_default()
}

pub fn ansible_tools(project_dir: String, venv: Option<String>) -> AnsibleTools {
    if cfg!(windows) {
        return AnsibleTools {
            platform_supported: false,
            reason: "Ansible doesn't run on Windows; use WSL or another machine.".into(),
            ansible_playbook: None,
            op: None,
        };
    }
    let dirs = search_path(Path::new(&project_dir), venv.as_deref());
    AnsibleTools {
        platform_supported: true,
        reason: String::new(),
        ansible_playbook: find_in(&dirs, "ansible-playbook"),
        op: find_in(&dirs, "op"),
    }
}

pub fn resolve_ansible_playbook(project: &Path, venv: Option<&str>) -> Result<String, String> {
    if cfg!(windows) {
        return Err("Ansible doesn't run on Windows".into());
    }
    let dirs = search_path(project, venv);
    find_in(&dirs, "ansible-playbook")
        .ok_or_else(|| "ansible-playbook not found (create the project's venv)".into())
}

/// Checks everything local that `run_playbook` needs before touching cac or 1Password:
/// the spec is valid, the playbook file exists inside the project, and `ansible-playbook` is installed.
pub fn check_preflight(spec: &RunSpec) -> Result<String, String> {
    validate(spec)?;
    let project = Path::new(&spec.project_dir);
    if !project.join(&spec.playbook).is_file() {
        return Err(format!("playbook `{}` does not exist in {}", spec.playbook, spec.project_dir));
    }
    resolve_ansible_playbook(project, spec.venv.as_deref())
}

/// Read an explicit `cac.playbooks.yml` from `project_dir` without falling back to discovery.
pub fn require_manifest(project_dir: &str) -> Result<Manifest, String> {
    let project = Path::new(project_dir);
    if !project.is_dir() {
        return Err(format!("{project_dir} is not a folder"));
    }
    let manifest_path = project.join(MANIFEST_FILE);
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    parse_manifest(&text)
}

/// El manifest del proyecto, o lo que se deduce del repo si no tiene.
pub fn ansible_manifest(project_dir: String) -> Result<Manifest, String> {
    let project = Path::new(&project_dir);
    if !project.is_dir() {
        return Err(format!("{project_dir} is not a folder"));
    }
    match std::fs::read_to_string(project.join(MANIFEST_FILE)) {
        Ok(text) => parse_manifest(&text),
        Err(_) => Ok(discover(project)),
    }
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InventoryHost {
    pub name: String,
    pub groups: Vec<String>,
    /// A dónde se conecta, si el inventario lo dice.
    pub ansible_host: Option<String>,
}

/// Sólo nombres, grupos y `ansible_host`: `--list` trae todas las variables de
/// cada host, y entre ellas puede haber una contraseña.
pub fn parse_inventory(json: &str) -> Result<Vec<InventoryHost>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let obj = v.as_object().ok_or("inventory is not an object")?;
    let mut groups_of: HashMap<String, Vec<String>> = HashMap::new();
    for (group, body) in obj {
        if group == "_meta" {
            continue;
        }
        if let Some(hosts) = body.get("hosts").and_then(|h| h.as_array()) {
            for h in hosts.iter().filter_map(|h| h.as_str()) {
                groups_of
                    .entry(h.to_string())
                    .or_default()
                    .push(group.clone());
            }
        }
    }
    let hostvars = v.pointer("/_meta/hostvars").and_then(|h| h.as_object());
    let mut out: Vec<InventoryHost> = groups_of
        .into_iter()
        .map(|(name, mut groups)| {
            groups.sort();
            let ansible_host = hostvars
                .and_then(|hv| hv.get(&name))
                .and_then(|h| h.get("ansible_host"))
                .and_then(|h| h.as_str())
                .map(|s| s.to_string());
            InventoryHost {
                name,
                groups,
                ansible_host,
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

pub fn ansible_inventory(
    project_dir: String,
    inventory: String,
    venv: Option<String>,
) -> Result<Vec<InventoryHost>, String> {
    if !inside_project(&inventory) {
        return Err(format!("`{inventory}` is not a file inside the project"));
    }
    let project = Path::new(&project_dir);
    let dirs = search_path(project, venv.as_deref());
    let bin = find_in(&dirs, "ansible-inventory").ok_or("ansible-inventory not found")?;
    let mut cmd = Command::new(bin);
    without_appimage(&mut cmd);
    let out = cmd
        .args(["-i", &inventory, "--list"])
        .current_dir(project)
        .envs(build_env(project, venv.as_deref(), None))
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    parse_inventory(&String::from_utf8_lossy(&out.stdout))
}

// ─── Correr ───────────────────────────────────────────────────────────────────

#[derive(Clone, Serialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
pub enum AnsibleEvent {
    Line { stream: String, text: String },
    Exit { code: Option<i32>, cancelled: bool },
}

struct Running {
    pid: u32,
    cancelled: bool,
}

static RUNS: Mutex<Option<HashMap<String, Running>>> = Mutex::new(None);

fn runs<R>(f: impl FnOnce(&mut HashMap<String, Running>) -> R) -> R {
    let mut g = RUNS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new))
}

/// El fichero de variables (y el inventario generado): `0600`, y se borra al
/// soltarlo pase lo que pase. `.json` en el nombre: el plugin `yaml` de
/// inventario sólo lee esas extensiones.
struct VarsFile(PathBuf);

impl VarsFile {
    fn write(json: &str) -> Result<Self, String> {
        Self::write_named(json, "json")
    }

    fn write_named(text: &str, ext: &str) -> Result<Self, String> {
        use std::io::Write;
        let json = text;
        let path = std::env::temp_dir().join(format!("cac-ansible-{}.{ext}", uuid::Uuid::new_v4()));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&path).map_err(|e| e.to_string())?;
        f.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
        Ok(VarsFile(path))
    }
}

impl Drop for VarsFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A dónde va lo que pasa en una ejecución: el canal de la ventana, o la
/// salida de la terminal (`cac provision`).
pub type Sink = std::sync::Arc<dyn Fn(AnsibleEvent) + Send + Sync>;

/// Corre un playbook y va contando la salida por `on_event`. Devuelve el id
/// con el que se cancela. Sin Tauri: la app, la terminal (`cac provision`) y
/// el ensayo que pide el MCP corren lo mismo.
pub fn run_playbook(spec: RunSpec, on_event: Sink) -> Result<String, String> {
    if cfg!(windows) {
        return Err("Ansible doesn't run on Windows".into());
    }
    validate(&spec)?;
    let project = PathBuf::from(&spec.project_dir);
    let bin = resolve_ansible_playbook(&project, spec.venv.as_deref())?;

    // Lo de 1Password se lee aquí, y todo lo secreto se tacha de la salida.
    let mut secrets: Vec<String> = Vec::new();
    let mut resolved: Vec<(String, String)> = Vec::new();
    for v in &spec.vars {
        let value = match (&v.from, &v.value) {
            (Some(r), _) => {
                let s = crate::op::read(r).map_err(|e| format!("{}: {e}", v.name))?;
                secrets.push(s.clone());
                s
            }
            (None, Some(val)) => {
                if v.secret {
                    secrets.push(val.clone());
                }
                val.clone()
            }
            (None, None) => continue,
        };
        resolved.push((v.name.clone(), value));
    }
    let become_pw = match (&spec.become_password_ref, &spec.become_password) {
        (Some(r), _) => Some(crate::op::read(r).map_err(|e| format!("become password: {e}"))?),
        (None, Some(p)) if !p.is_empty() => Some(p.clone()),
        _ => None,
    };
    if let Some(p) = &become_pw {
        secrets.push(p.clone());
    }

    let vars_file = VarsFile::write(&vars_json(&resolved, become_pw.as_deref()))?;
    // Las llaves públicas que se ofrecen, en ficheros que viven lo que la
    // ejecución (no son secretas, pero no tienen por qué quedarse).
    let identity_files: Vec<VarsFile> = match &spec.host {
        Some(h) => authorized_keys(h)
            .iter()
            .map(|k| VarsFile::write_named(&format!("{k}\n"), "pub"))
            .collect::<Result<_, _>>()?,
        None => vec![],
    };
    let inventory_file = match &spec.host {
        Some(h) => {
            let paths: Vec<PathBuf> = identity_files.iter().map(|f| f.0.clone()).collect();
            Some(VarsFile::write(&inventory_json(h, &paths))?)
        }
        None => None,
    };

    let mut cmd = Command::new(bin);
    without_appimage(&mut cmd);
    cmd.args(build_args(&spec, &vars_file.0, inventory_file.as_ref().map(|f| f.0.as_path())))
        .current_dir(&project)
        .envs(build_env(
            &project,
            spec.venv.as_deref(),
            crate::ssh_agent::resolve_agent_socket().as_deref(),
        ))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Su propio grupo de procesos: cancelar mata también los `ssh` y `sudo`
    // que lanza, que si no seguirían vivos.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let id = uuid::Uuid::new_v4().to_string();
    runs(|m| {
        m.insert(
            id.clone(),
            Running {
                pid: child.id(),
                cancelled: false,
            },
        )
    });

    let pumps: Vec<_> = [
        (
            "stdout",
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        ),
        (
            "stderr",
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        ),
    ]
    .into_iter()
    .filter_map(|(name, r)| r.map(|r| (name, r)))
    .map(|(name, r)| {
        let ch = on_event.clone();
        let secrets = secrets.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(r).lines().map_while(Result::ok) {
                ch(AnsibleEvent::Line {
                    stream: name.into(),
                    text: redact(&line, &secrets),
                });
            }
        })
    })
    .collect();

    let run_id = id.clone();
    std::thread::spawn(move || {
        let status = child.wait();
        for p in pumps {
            let _ = p.join();
        }
        // El fichero con las variables se borra en cuanto ansible termina.
        drop(vars_file);
        drop(inventory_file);
        drop(identity_files);
        let cancelled = runs(|m| m.remove(&run_id))
            .map(|r| r.cancelled)
            .unwrap_or(false);
        let code = status.ok().and_then(|s| s.code());
        on_event(AnsibleEvent::Exit { code, cancelled });
    });
    Ok(id)
}

/// Cancela una ejecución: el grupo entero, con `ssh` y `sudo` dentro.
pub fn ansible_cancel(run_id: String) -> Result<(), String> {
    let pid = runs(|m| {
        m.get_mut(&run_id).map(|r| {
            r.cancelled = true;
            r.pid
        })
    })
    .ok_or("that run is not running")?;
    kill_group(pid);
    Ok(())
}

fn kill_group(pid: u32) {
    #[cfg(unix)]
    {
        let _ = crate::host::command("kill")
            .args(["-TERM", &format!("-{pid}")])
            .status();
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

/// Al cerrar la ventana: nada sigue tocando un servidor sin nadie mirando.
pub fn close_all() {
    let pids: Vec<u32> = runs(|m| m.values().map(|r| r.pid).collect());
    for pid in pids {
        kill_group(pid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> RunSpec {
        RunSpec {
            project_dir: "/home/x/ansible".into(),
            venv: Some(".venv".into()),
            playbook: "ansible/playbooks/config-tds-rrhh.yml".into(),
            inventory: "ansible/inventory.ini".into(),
            host: None,
            limit: Some("tds".into()),
            vars: vec![],
            become_password: Some("contraseña-de-sudo".into()),
            become_password_ref: None,
            check: false,
        }
    }

    // Ninguna contraseña ni valor en la línea de comandos: se ve en `ps`.
    #[test]
    fn no_secret_and_no_value_goes_on_the_command_line() {
        let args = build_args(&spec(), Path::new("/tmp/vars.json"), None);
        assert_eq!(
            args,
            vec![
                "ansible/playbooks/config-tds-rrhh.yml",
                "-i",
                "ansible/inventory.ini",
                "--limit=tds",
                "-e",
                "@/tmp/vars.json"
            ]
        );
        assert!(!args
            .iter()
            .any(|a| a.contains("contraseña") || a.contains("ask-become")));
    }

    // La contraseña de sudo va en el fichero, con el nombre que lee Ansible.
    #[test]
    fn the_become_password_travels_in_the_vars_file() {
        let j: serde_json::Value = serde_json::from_str(&vars_json(
            &[("deploy_public_key".into(), "ssh-ed25519 AAA".into())],
            Some("pw"),
        ))
        .unwrap();
        assert_eq!(j["ansible_become_password"], "pw");
        assert_eq!(j["deploy_public_key"], "ssh-ed25519 AAA");
        let none: serde_json::Value = serde_json::from_str(&vars_json(&[], None)).unwrap();
        assert!(none.get("ansible_become_password").is_none());
    }

    #[test]
    fn secrets_are_struck_out_of_the_output() {
        let s = vec!["ghp_supersecreto".to_string(), "abc".to_string()];
        assert_eq!(
            redact("token=ghp_supersecreto y abc", &s),
            "token=*** y abc"
        );
    }

    // Nada fuera del proyecto, y ningún `--limit` que pase por opción.
    #[test]
    fn paths_stay_inside_the_project_and_limits_are_not_options() {
        assert!(inside_project("ansible/playbooks/x.yml"));
        assert!(inside_project("./site.yml"));
        assert!(!inside_project("../otro/x.yml"));
        assert!(!inside_project("/etc/passwd"));
        assert!(!inside_project("a/../../b.yml"));
        assert!(!inside_project(""));
        assert!(valid_limit("tds"));
        assert!(valid_limit("swarm:&web"));
        assert!(!valid_limit("x=y"));
        assert!(!valid_limit("tds; rm -rf /"));

        let mut s = spec();
        s.playbook = "../x.yml".into();
        assert!(validate(&s).is_err());
        let mut s = spec();
        s.vars = vec![RunVar {
            name: "x".into(),
            value: None,
            from: Some("https://evil".into()),
            secret: false,
        }];
        assert!(validate(&s).is_err());
        assert!(validate(&spec()).is_ok());
    }

    #[test]
    fn the_env_puts_the_venv_first_and_streams() {
        let env: HashMap<String, String> =
            build_env(Path::new("/p"), Some(".venv"), Some("/run/agent.sock"))
                .into_iter()
                .collect();
        assert!(env["PATH"].starts_with("/p/.venv/bin:"));
        assert_eq!(env["PYTHONUNBUFFERED"], "1");
        assert_eq!(env["SSH_AUTH_SOCK"], "/run/agent.sock");
        assert!(!env.contains_key("ANSIBLE_BECOME_PASS"));
    }

    #[test]
    fn a_manifest_is_read_and_checked() {
        let m = parse_manifest(
            r#"
version: 1
venv: .venv
inventory: ansible/inventory.ini
playbooks:
  - id: tds
    file: ansible/playbooks/config-tds-rrhh.yml
    name: Configurar tds-rh
    become: true
    become_password_ref: "op://Private/tds/password"
    vars:
      - name: deploy_public_key
        from: "op://dwit/tds_deploy_user/public key"
"#,
        )
        .unwrap();
        assert_eq!(
            m.playbooks[0].become_password_ref.as_deref(),
            Some("op://Private/tds/password")
        );
        assert!(m.playbooks[0].become_);
        assert_eq!(
            m.playbooks[0].vars[0].from.as_deref(),
            Some("op://dwit/tds_deploy_user/public key")
        );

        let bad = "version: 1\ninventory: i\nplaybooks:\n  - {id: a, file: a.yml, name: a, vars: [{name: x, from: 'https://x'}]}\n";
        assert!(parse_manifest(bad).is_err());
        let dup = "version: 1\ninventory: i\nplaybooks:\n  - {id: a, file: a.yml, name: a}\n  - {id: a, file: b.yml, name: b}\n";
        assert!(parse_manifest(dup).is_err());
    }

    // Lo que cac sabe aprovisionar (infra/ansible) es un manifiesto v2 que la
    // pestaña Provisioning y `cac provision` tienen que poder correr: que se
    // lea, que cada playbook exista dentro de la carpeta, que **ninguna**
    // referencia de 1Password viva en el repo (son de cada servidor, en cac),
    // y que cada secreto que pide un playbook se nombre igual en todos (una
    // plantilla los junta: `CLOUDFLARE_DNS_TOKEN` es uno solo).
    #[test]
    fn the_infra_ansible_manifest_is_one_the_app_can_run() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let text = std::fs::read_to_string(dir.join(MANIFEST_FILE)).unwrap();
        let m = parse_manifest(&text).unwrap();

        assert_eq!(m.version, 2);
        assert!(m.inventory.is_empty(), "el inventario lo genera cac");
        assert!(!text.contains("op://"), "una referencia de 1Password en el repo");
        assert!(!dir.join("inventory").exists(), "la config de los servidores vive en cac");
        assert!(!dir.join("secrets.env").exists(), "las referencias viven en cac");
        assert!(m.playbooks.len() >= 7);
        let mut secret_of: HashMap<&str, &str> = HashMap::new();
        for p in &m.playbooks {
            assert!(inside_project(&p.file), "{}", p.file);
            assert!(dir.join(&p.file).is_file(), "{} no existe", p.file);
            if p.become_ {
                assert!(p.become_password_from.is_some(), "{} hace sudo sin decir con qué secreto", p.id);
            }
            for v in &p.vars {
                if let Some(from) = &v.from {
                    assert!(v.secret, "{}.{} viene de un secreto y no se tacharía", p.id, v.name);
                    let prev = secret_of.insert(v.name.as_str(), from.as_str());
                    assert!(prev.is_none() || prev == Some(from.as_str()), "{} sale de dos secretos", v.name);
                }
            }
        }
    }

    // En un ensayo (`--check`) Ansible se salta `wait_for_connection`: sin
    // `check_mode: false`, la prueba de «¿se entra como dice el inventario?»
    // no corría, no se caía a root por el 22, y el ensayo de la etapa 1 iba
    // al puerto nuevo, que aún no existe (gstd, 2-nov-2026). Rotura que
    // atrapa: una prueba de conexión que vuelve a saltarse en el ensayo.
    #[test]
    fn a_connection_probe_also_runs_in_a_rehearsal() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible/playbooks");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let plays: Vec<serde_yaml::Value> = serde_yaml::from_str(&text).unwrap();
            for play in &plays {
                for list in ["pre_tasks", "tasks"] {
                    for task in play.get(list).and_then(|t| t.as_sequence()).into_iter().flatten() {
                        if task.get("ansible.builtin.wait_for_connection").is_some() {
                            seen += 1;
                            assert_eq!(
                                task.get("check_mode").and_then(|v| v.as_bool()),
                                Some(false),
                                "{}: «{}» se salta en el ensayo",
                                path.display(),
                                task.get("name").and_then(|n| n.as_str()).unwrap_or("?")
                            );
                        }
                    }
                }
            }
        }
        assert!(seen >= 2, "no se encontró ninguna prueba de conexión");
    }

    /// Todas las tareas de un fichero de Ansible (un playbook o las tareas de
    /// un rol), con las de dentro de `block`/`rescue`/`always`.
    fn ansible_tasks(text: &str) -> Vec<serde_yaml::Value> {
        fn walk(list: &serde_yaml::Value, out: &mut Vec<serde_yaml::Value>) {
            for t in list.as_sequence().into_iter().flatten() {
                for k in ["block", "rescue", "always"] {
                    if let Some(inner) = t.get(k) {
                        walk(inner, out);
                    }
                }
                out.push(t.clone());
            }
        }
        let doc: serde_yaml::Value = serde_yaml::from_str(text).unwrap();
        let mut out = Vec::new();
        let is_play = doc.as_sequence().and_then(|s| s.first()).is_some_and(|p| p.get("hosts").is_some());
        if is_play {
            for play in doc.as_sequence().unwrap() {
                for k in ["pre_tasks", "tasks", "post_tasks"] {
                    if let Some(l) = play.get(k) {
                        walk(l, &mut out);
                    }
                }
            }
        } else {
            walk(&doc, &mut out);
        }
        out
    }

    fn runs_in_rehearsal(t: &serde_yaml::Value) -> bool {
        t.get("check_mode").and_then(|v| v.as_bool()) == Some(false)
    }

    fn skipped_in_rehearsal(t: &serde_yaml::Value) -> bool {
        let when = match t.get("when") {
            Some(serde_yaml::Value::String(s)) => vec![s.clone()],
            Some(serde_yaml::Value::Sequence(l)) => l.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            _ => vec![],
        };
        when.iter().any(|w| w.contains("not ansible_check_mode"))
    }

    // En un ensayo (`--check`) `command`, `shell` y `uri` no corren. Una tarea
    // que reintenta hasta ver algo («Traefik en 1/1») reintentaba hasta
    // rendirse y tumbaba el ensayo de swarm (gstd, 2-nov-2026); y un playbook
    // de lectura ensayado no comprobaba nada. Roturas que atrapa: una espera
    // con `until` que corre en el ensayo sin poder ver nada; una lectura de un
    // playbook `read` que se salta en el ensayo.
    #[test]
    fn a_rehearsal_neither_waits_for_nothing_nor_skips_a_read() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let manifest = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(root.join("playbooks")).unwrap().map(|e| e.unwrap().path()).collect();
        for role in std::fs::read_dir(root.join("roles")).unwrap() {
            let dir = role.unwrap().path().join("tasks");
            if dir.is_dir() {
                files.extend(std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()));
            }
        }
        let (mut waits, mut reads) = (0, 0);
        for path in files.iter().filter(|p| p.extension().is_some_and(|e| e == "yml")) {
            let rel = path.strip_prefix(&root).unwrap().to_string_lossy().to_string();
            let read_only = manifest.playbooks.iter().any(|p| p.file == rel && p.risk.as_deref() == Some(RISK_READ));
            for t in ansible_tasks(&std::fs::read_to_string(path).unwrap()) {
                let name = t.get("name").and_then(|n| n.as_str()).unwrap_or("?").to_string();
                if t.get("until").is_some() {
                    waits += 1;
                    assert!(
                        runs_in_rehearsal(&t) || skipped_in_rehearsal(&t),
                        "{rel}: «{name}» reintenta, y en un ensayo su comando no corre: \
                         `when: not ansible_check_mode` si espera a algo que el ensayo no hace, \
                         `check_mode: false` si sólo lee"
                    );
                }
                let skipped_module = ["ansible.builtin.command", "ansible.builtin.shell", "ansible.builtin.uri"].iter().any(|m| t.get(*m).is_some());
                if read_only && skipped_module {
                    reads += 1;
                    assert!(runs_in_rehearsal(&t), "{rel}: «{name}» es una lectura y se saltaría en el ensayo: `check_mode: false`");
                }
            }
        }
        assert!(waits >= 5 && reads >= 8, "el recorrido no encontró las tareas ({waits} esperas, {reads} lecturas)");
    }

    // Un `ssh` que lanza un playbook (las comprobaciones de la etapa 1) no
    // pasa por la conexión de Ansible: sin `ansible_ssh_extra_args` ofrece
    // todas las llaves del agente y el sshd endurecido (MaxAuthTries 4) corta
    // antes de la buena. La etapa 1 se deshizo así estando bien (gstd,
    // 2-nov-2026). Rotura que atrapa: un `ssh` con llave sin esas llaves.
    #[test]
    fn a_playbooks_own_ssh_offers_the_servers_keys() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let mut seen = 0;
        for entry in std::fs::read_dir(root.join("playbooks")).unwrap() {
            let path = entry.unwrap().path();
            for t in ansible_tasks(&std::fs::read_to_string(&path).unwrap()) {
                let Some(cmd) = t.get("ansible.builtin.command").and_then(|c| c.as_str()) else { continue };
                if !cmd.trim_start().starts_with("ssh ") || cmd.contains("PubkeyAuthentication=no") {
                    continue;
                }
                seen += 1;
                assert!(
                    cmd.contains("ansible_ssh_extra_args"),
                    "{}: «{}» ofrecería todas las llaves del agente",
                    path.display(),
                    t.get("name").and_then(|n| n.as_str()).unwrap_or("?")
                );
            }
        }
        assert!(seen >= 2, "no se encontraron los ssh de la etapa 1");
    }

    // El deshacer de la etapa 1 borraba la configuración nueva y reiniciaba
    // sshd: si el puerto de antes venía de `ssh.socket` (que el cambio ya
    // había quitado), sshd volvía al 22, que el firewall no deja pasar, y
    // gstd se quedó sin SSH (2-nov-2026). Roturas que atrapa: un deshacer que
    // no vuelve a escuchar en el puerto por el que se entró, o que no
    // comprueba que escucha.
    #[test]
    fn undoing_the_ssh_change_keeps_the_port_it_came_in_by() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible/playbooks/server-baseline.yml");
        let plays: Vec<serde_yaml::Value> = serde_yaml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let block = plays[0]["tasks"].as_sequence().unwrap().iter().find(|t| t.get("rescue").is_some()).expect("el cambio de SSH tiene su deshacer");
        let rescue = serde_yaml::to_string(&block["rescue"]).unwrap();
        assert!(rescue.contains("Port {{ ansible_port"), "el deshacer no vuelve al puerto por el que se entró");
        let waits = block["rescue"].as_sequence().unwrap().iter().any(|t| {
            t.get("ansible.builtin.wait_for").and_then(|w| w.get("port")).and_then(|p| p.as_str()).is_some_and(|p| p.contains("ansible_port"))
        });
        assert!(waits, "el deshacer no comprueba que sshd escucha en ese puerto");
    }

    // Una etapa con wildcard por DNS crea sus registros (rol dns_records) y
    // declara lo que ese rol valida; y k8s, en un servidor sin clúster, se
    // ensaya hasta donde se puede ver. Antes k8s no creaba los registros, no
    // pedía dns_zone, y su ensayo fallaba con «No package matching
    // 'containerd.io'» (lo que el propio playbook instala antes; medido en un
    // Ubuntu 24.04 limpio, 2-nov-2026). Roturas que atrapa: una etapa sin sus
    // registros; un rol de DNS sin dns_zone o sin el token declarados; el
    // control plane o los addons ensayados sin clúster.
    #[test]
    fn a_dns_stage_makes_its_records_and_k8s_rehearses_what_it_can_see() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let manifest = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let roles_of = |file: &str| -> Vec<serde_yaml::Value> {
            let plays: Vec<serde_yaml::Value> = serde_yaml::from_str(&std::fs::read_to_string(root.join(file)).unwrap()).unwrap();
            plays[0]["roles"].as_sequence().cloned().unwrap_or_default()
        };
        let name = |r: &serde_yaml::Value| r.as_str().map(str::to_string).or_else(|| r.get("role").and_then(|n| n.as_str()).map(str::to_string)).unwrap_or_default();
        for id in ["swarm", "k8s"] {
            let pb = manifest.playbooks.iter().find(|p| p.id == id).unwrap();
            assert!(roles_of(&pb.file).iter().any(|r| name(r) == "dns_records"), "{id} no crea sus registros DNS");
            for var in ["dns_zone", "base_domain", "public_ip"] {
                assert!(pb.vars.iter().any(|v| v.name == var && v.required), "{id} no pide {var}");
            }
            assert!(pb.vars.iter().any(|v| v.from.as_deref() == Some("CLOUDFLARE_DNS_TOKEN")), "{id} no declara el token de DNS");
        }
        let k8s = roles_of("playbooks/k8s-site.yml");
        for role in ["k8s_control_plane", "k8s_addons"] {
            let r = k8s.iter().find(|r| name(r) == role).unwrap();
            let when = r.get("when").and_then(|w| w.as_str()).unwrap_or("");
            assert!(when.contains("k8s_rehearsal_blind_cluster"), "{role} se ensaya sin clúster");
        }
        let node = std::fs::read_to_string(root.join("roles/k8s_node/tasks/main.yml")).unwrap();
        let tasks = ansible_tasks(&node);
        let packages = tasks.iter().find(|t| t.get("ansible.builtin.apt").is_some()).unwrap();
        assert!(serde_yaml::to_string(&packages["when"]).unwrap().contains("k8s_rehearsal_blind_install"), "los paquetes se ensayan sin su repo");
    }

    /// Las variables `ansible_<algo>` de un texto de Ansible.
    fn ansible_vars_in(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let b = text.as_bytes();
        let mut i = 0;
        while let Some(pos) = text[i..].find("ansible_") {
            let start = i + pos;
            let boundary = start == 0 || !(b[start - 1].is_ascii_alphanumeric() || b[start - 1] == b'_' || b[start - 1] == b'.');
            let end = start + text[start..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(text.len() - start);
            if boundary {
                out.push(text[start..end].to_string());
            }
            i = end.max(start + 1);
        }
        out
    }

    // ansible-core 2.24 deja de inyectar los datos del servidor como
    // `ansible_<dato>`: hay que leerlos de `ansible_facts['…']`, y
    // `inject_facts_as_vars = False` hace que un uso viejo falle en vez de
    // avisar (los avisos de k8s, 2-nov-2026). Rotura que atrapa: un
    // `ansible_swaptotal_mb` o parecido que vuelve a un rol, o quitar el
    // ajuste del ansible.cfg.
    #[test]
    fn server_facts_are_read_from_ansible_facts() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let cfg = std::fs::read_to_string(root.join("ansible.cfg")).unwrap();
        assert!(cfg.lines().any(|l| l.split_whitespace().collect::<String>() == "inject_facts_as_vars=False"), "ansible.cfg vuelve a inyectar los datos del servidor");
        // Variables de conexión y mágicas: no son datos del servidor.
        let allowed = [
            "ansible_host", "ansible_port", "ansible_user", "ansible_check_mode", "ansible_playbook_python", "ansible_managed",
            "ansible_ssh_extra_args", "ansible_facts", "ansible_python_interpreter", "ansible_become_password", "ansible_connection",
        ];
        fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "yml" || x == "j2") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(&root.join("roles"), &mut files);
        walk(&root.join("playbooks"), &mut files);
        for f in &files {
            let text = std::fs::read_to_string(f).unwrap();
            for line in text.lines().filter(|l| !l.trim_start().starts_with('#')) {
                for v in ansible_vars_in(line) {
                    assert!(allowed.contains(&v.as_str()), "{}: `{v}` es un dato del servidor: léelo de ansible_facts", f.display());
                }
            }
        }
    }

    // Un handler corre al FINAL del play: kubeadm init hablaba con el
    // containerd de antes, con el CRI apagado, y al repetir ni siquiera se
    // reiniciaba (la configuración ya estaba escrita). Rotura que atrapa:
    // quitar el flush antes de kubeadm, o la comprobación de que containerd
    // contesta por CRI.
    #[test]
    fn containerd_answers_by_cri_before_kubeadm() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/k8s_node/tasks/main.yml")).unwrap());
        let pos = |pred: &dyn Fn(&serde_yaml::Value) -> bool| tasks.iter().position(|t| pred(t));
        let configure = pos(&|t| t.get("notify").and_then(|n| n.as_str()) == Some("Reiniciar containerd")).expect("configurar containerd");
        let flush = pos(&|t| t.get("ansible.builtin.meta").and_then(|m| m.as_str()) == Some("flush_handlers")).expect("el reinicio no se adelanta");
        assert!(flush > configure, "el flush va después de configurar containerd");
        let cri = pos(&|t| {
            t.get("ansible.builtin.command").and_then(|c| c.as_str()).is_some_and(|c| c.starts_with("crictl")) && t.get("until").is_some()
        })
        .expect("nada espera a que containerd conteste por CRI");
        assert!(cri > flush);
        let restart = pos(&|t| t.get("ansible.builtin.systemd_service").and_then(|s| s.get("state")).and_then(|s| s.as_str()) == Some("restarted"))
            .expect("sin reinicio cuando containerd no contesta por CRI");
        assert!(restart > flush && restart < cri);
    }

    // Con el ufw de la etapa 1, un pod no llegaba a la API (10.96.0.1 → la IP
    // del nodo, 6443): MetalLB se reiniciaba con `i/o timeout` y helm se
    // rendía (gstd, 2-nov-2026). Rotura que atrapa: un nodo de k8s que no
    // abre el firewall a la red de pods o a la de servicios.
    #[test]
    fn a_k8s_node_lets_its_own_networks_in() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/k8s_node/tasks/main.yml")).unwrap());
        let ufw = tasks
            .iter()
            .find(|t| t.get("community.general.ufw").and_then(|u| u.get("from_ip")).is_some())
            .expect("el nodo no abre el firewall a las redes del clúster");
        assert_eq!(ufw["community.general.ufw"]["rule"].as_str(), Some("allow"));
        let items = serde_yaml::to_string(&ufw["loop"]).unwrap();
        for net in ["pod_cidr", "service_cidr"] {
            assert!(items.contains(net), "falta {net}");
        }
    }

    // cert-manager antes de 1.16.4 / 1.17.1 no puede borrar el TXT del reto
    // DNS en Cloudflare (`DELETE /zones//dns_records/…`, cert-manager#7540) y
    // el certificado no se emite nunca: gstd, 2-nov-2026, con la v1.14.0 de
    // pixel-vps. Rotura que atrapa: volver a una versión sin el arreglo.
    #[test]
    fn cert_manager_can_clean_its_cloudflare_challenge() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let v = m.playbooks.iter().find(|p| p.id == "k8s").unwrap().vars.iter().find(|v| v.name == "cert_manager_version").unwrap();
        let tag = v.default.as_ref().and_then(|d| d.as_str()).unwrap().trim_start_matches('v').to_string();
        let n: Vec<u32> = tag.split('.').map(|x| x.parse().unwrap()).collect();
        let fixed = match (n[0], n[1]) {
            (1, m) if m < 16 => false,
            (1, 16) => n[2] >= 4,
            (1, 17) => n[2] >= 1,
            _ => true,
        };
        assert!(fixed, "cert-manager {tag} no puede limpiar el reto DNS en Cloudflare (cert-manager#7540)");
    }

    // Hasta el 3-nov-2026 sólo root leía el admin.conf: un `ssh gstd kubectl`
    // como el usuario de operación contestaba «connection refused» en
    // localhost:8080 y operar el clúster exigía sudo. Roturas que atrapa:
    // quitar la copia del kubeconfig al usuario de operación; dejársela de
    // otro dueño o legible por el grupo.
    #[test]
    fn the_ops_user_runs_kubectl_without_sudo() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/k8s_control_plane/tasks/main.yml")).unwrap());
        let copy = tasks
            .iter()
            .filter_map(|t| t.get("ansible.builtin.copy"))
            .find(|c| {
                c.get("src").and_then(|s| s.as_str()) == Some("/etc/kubernetes/admin.conf")
                    && c.get("dest").and_then(|d| d.as_str()).is_some_and(|d| d.contains("{{ ops_user }}"))
            })
            .expect("el usuario de operación no recibe el admin.conf");
        assert_eq!(copy["owner"].as_str(), Some("{{ ops_user }}"), "el kubeconfig no es del usuario de operación");
        assert_eq!(copy["mode"].as_str(), Some("0600"), "el kubeconfig lo lee alguien más");
    }

    // Subir k8s_version a un parche nuevo sube los paquetes por apt, pero el
    // control plane son pods estáticos con la versión del init: sin
    // `kubeadm upgrade apply` queda un kubelet más nuevo que su apiserver, y
    // sin reiniciar kubelet sigue corriendo el binario viejo (gstd,
    // 3-nov-2026). Y los paquetes están retenidos: apt se niega a subirlos si
    // no se le dice («Held packages were changed»). Roturas que atrapa: quitar
    // el upgrade; correrlo sin mirar la versión que hay (cada pasada lo
    // repetiría); no reiniciar kubelet; subir los paquetes sin permiso sobre
    // la retención.
    #[test]
    fn a_new_kubernetes_patch_upgrades_the_control_plane() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let node = ansible_tasks(&std::fs::read_to_string(root.join("roles/k8s_node/tasks/main.yml")).unwrap());
        let apt = node.iter().find_map(|t| t.get("ansible.builtin.apt")).expect("sin paquetes");
        assert_eq!(apt["allow_change_held_packages"].as_bool(), Some(true), "apt no puede subir los paquetes retenidos");
        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/k8s_control_plane/tasks/main.yml")).unwrap());
        let when = |t: &serde_yaml::Value| serde_yaml::to_string(&t["when"]).unwrap_or_default();
        let upgrade = tasks
            .iter()
            .position(|t| t.get("ansible.builtin.command").and_then(|c| c.as_str()).is_some_and(|c| c.starts_with("kubeadm upgrade apply v{{ k8s_version }}")))
            .expect("un parche nuevo no sube el control plane");
        assert!(when(&tasks[upgrade]).contains("k8s_version"), "el upgrade no mira la versión que corre");
        // apt acaba de reiniciar containerd y kubelet: el preflight de kubeadm
        // (un Job de salud con 15 s de tope) falló a la primera (gstd,
        // 3-nov-2026). Roturas que atrapa: subir sin esperar al nodo; sin
        // reintentar.
        assert!(tasks[upgrade].get("until").is_some() && tasks[upgrade]["retries"].as_u64().unwrap_or(0) >= 2, "el upgrade no insiste");
        let ready = tasks
            .iter()
            .position(|t| t.get("ansible.builtin.command").and_then(|c| c.as_str()).is_some_and(|c| c.contains("wait --for=condition=Ready node")))
            .expect("nadie espera al nodo antes de subir el control plane");
        assert!(ready < upgrade, "la espera del nodo va después del upgrade");
        let restart = tasks
            .iter()
            .position(|t| {
                let s = t.get("ansible.builtin.systemd_service");
                s.and_then(|s| s.get("name")).and_then(|n| n.as_str()) == Some("kubelet") && s.and_then(|s| s.get("state")).and_then(|n| n.as_str()) == Some("restarted")
            })
            .expect("kubelet no se reinicia con su versión nueva");
        assert!(restart > upgrade && when(&tasks[restart]).contains("k8s_version"));
    }

    // Sin una StorageClass por defecto un PVC se queda Pending y CNPG no
    // arranca; sin metrics-server `kubectl top` no contesta (pixel-vps,
    // 3-nov-2026). Roturas que atrapa: quitar el provisioner o dejar de
    // marcarlo por defecto; quitar metrics-server; una versión sin fijar en
    // el manifiesto.
    #[test]
    fn the_cluster_has_default_storage_and_metrics() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let k8s = m.playbooks.iter().find(|p| p.id == "k8s").unwrap();
        for var in ["local_path_provisioner_version", "metrics_server_version"] {
            assert!(k8s.vars.iter().any(|v| v.name == var && v.default.is_some()), "k8s no fija {var}");
        }
        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/k8s_addons/tasks/main.yml")).unwrap());
        let command = |t: &serde_yaml::Value| t.get("ansible.builtin.command").and_then(|c| c.as_str()).unwrap_or("").to_string();
        assert!(
            tasks.iter().any(|t| t.get("ansible.builtin.get_url").and_then(|g| g.get("url")).and_then(|u| u.as_str()).is_some_and(|u| {
                u.contains("rancher/local-path-provisioner/{{ local_path_provisioner_version }}/")
            })),
            "el provisioner no se baja fijado a su versión"
        );
        assert!(tasks.iter().any(|t| command(t).contains("local-path-storage.yaml")), "el provisioner no se aplica");
        assert!(
            tasks.iter().any(|t| {
                let c = command(t);
                c.contains("patch storageclass local-path") && c.contains(r#""storageclass.kubernetes.io/is-default-class":"true""#)
            }),
            "local-path no es la StorageClass por defecto"
        );
        let metrics = tasks
            .iter()
            .filter_map(|t| t.get("kubernetes.core.helm"))
            .find(|h| h.get("name").and_then(|n| n.as_str()) == Some("metrics-server"))
            .expect("sin metrics-server");
        assert_eq!(metrics["chart_version"].as_str(), Some("{{ metrics_server_version }}"));
    }

    // Cada addon soporta una lista cerrada de menores de Kubernetes: las
    // tablas de compatibilidad río arriba, leídas el 3-nov-2026 (Cilium
    // 1.19: 1.32–1.35; Envoy Gateway 1.7 y 1.8: 1.32–1.35, 1.9: 1.33–1.36;
    // cert-manager 1.21: 1.33–1.36). Roturas que atrapa: subir k8s a un menor
    // que un addon no soporta; subir un addon a una línea que no soporta este
    // k8s, o a una que no está en la tabla (entonces se lee su tabla y se
    // añade la fila); y helm 4, con el que kubernetes.core.helm no está
    // probado.
    #[test]
    fn every_addon_supports_the_kubernetes_minor() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let k8s = m.playbooks.iter().find(|p| p.id == "k8s").unwrap();
        let default = |name: &str| -> String {
            k8s.vars.iter().find(|v| v.name == name).and_then(|v| v.default.as_ref()).and_then(|d| d.as_str()).unwrap_or_else(|| panic!("sin {name}")).to_string()
        };
        let minor = default("k8s_minor");
        assert!(default("k8s_version").starts_with(&format!("{minor}.")), "k8s_version no es de la línea k8s_minor");
        let line = |v: &str| v.trim_start_matches('v').splitn(3, '.').take(2).collect::<Vec<_>>().join(".");
        let supported: &[(&str, &str, &[&str])] = &[
            ("cilium_version", "1.19", &["1.32", "1.33", "1.34", "1.35"]),
            ("envoy_gateway_version", "1.7", &["1.32", "1.33", "1.34", "1.35"]),
            ("envoy_gateway_version", "1.8", &["1.32", "1.33", "1.34", "1.35"]),
            ("envoy_gateway_version", "1.9", &["1.33", "1.34", "1.35", "1.36"]),
            ("cert_manager_version", "1.21", &["1.33", "1.34", "1.35", "1.36"]),
        ];
        for var in ["cilium_version", "envoy_gateway_version", "cert_manager_version"] {
            let v = default(var);
            let row = supported
                .iter()
                .find(|(name, l, _)| *name == var && *l == line(&v))
                .unwrap_or_else(|| panic!("{var} {v}: su línea no está en la tabla; lee su compatibilidad y añade la fila"));
            assert!(row.2.contains(&minor.as_str()), "{var} {v} no soporta Kubernetes {minor}");
        }
        assert!(default("helm_version").starts_with("v3."), "kubernetes.core.helm no está probado con helm 4");
    }

    // pixel-vps emite UN certificado con 13 dominios por HTTP-01: añadir uno
    // es editar un objeto que tocan varios proyectos y reemitir todo, y un
    // host que deja de apuntar al servidor rompe la renovación de los demás
    // (3-nov-2026). Aquí hay un Certificate por zona, por DNS-01, todos en el
    // listener https, y las rutas entran desde cualquier namespace. Roturas
    // que atrapa: volver a un certificado fuera del bucle; un listener que no
    // enumera todos los secretos; rutas sólo desde `default`; perder el
    // solver http01 (los dominios de fuera de la zona) o el selector del
    // dns01 (que lo intentaría con todo).
    #[test]
    fn a_certificate_per_zone_and_routes_from_any_namespace() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let certs = m.playbooks.iter().find(|p| p.id == "k8s").unwrap().vars.iter().find(|v| v.name == "certificates").expect("k8s no declara certificates");
        assert_eq!(certs.kind.as_deref(), Some(VAR_KIND_LIST));
        let t = std::fs::read_to_string(root.join("roles/k8s_addons/templates/cluster.yaml.j2")).unwrap();
        let between = |a: &str, b: &str| -> String {
            let s = t.find(a).unwrap_or_else(|| panic!("falta `{a}`"));
            let e = t[s..].find(b).unwrap_or_else(|| panic!("falta `{b}` después de `{a}`"));
            t[s..s + e].to_string()
        };
        assert_eq!(t.matches("kind: Certificate").count(), 1, "más de un Certificate escrito a mano");
        assert!(between("{% for d in cert_domains %}\n---", "{% endfor %}").contains("kind: Certificate"), "el Certificate no sale del bucle de zonas");
        assert!(between("certificateRefs:", "allowedRoutes").contains("{% for d in cert_domains %}"), "el listener https no enumera todos los secretos");
        assert!(!t.contains("from: Same"), "las rutas sólo entran desde default");
        assert!(t.matches("from: All").count() >= 2, "http y https tienen que admitir rutas de cualquier namespace");
        let solvers = between("solvers:", "kind: Certificate");
        assert!(solvers.contains("dnsZones: [\"{{ dns_zone }}\"]"), "el solver dns01 no se limita a la zona");
        assert!(solvers.contains("dns01") && solvers.contains("http01"), "faltan solvers: dns01 para la zona, http01 para lo demás");
    }

    // Un wildcard de la zona (`*.guz-studio.dev`) como CERTIFICADO está bien;
    // como REGISTRO se llevó a gstd todo subdominio sin registro propio
    // (incidente 80e773bb). Roturas que atrapa: que dns_records cree registros
    // de `certificates`; que un dominio de `certificates` fuera de la zona
    // pase sin aviso (su wildcard iría al solver http01 y no saldría nunca).
    #[test]
    fn a_zone_certificate_makes_no_dns_record() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let dns = ansible_tasks(&std::fs::read_to_string(root.join("roles/dns_records/tasks/main.yml")).unwrap());
        let records = dns.iter().find(|t| t.get("community.general.cloudflare_dns").is_some()).expect("sin registros DNS");
        let items = serde_yaml::to_string(&records["loop"]).unwrap();
        assert!(items.contains("base_domain"), "los registros no son los de base_domain");
        for forbidden in ["certificates", "cert_domains", "dns_zone"] {
            assert!(!items.contains(forbidden), "dns_records crea registros de `{forbidden}`");
        }
        let addons = ansible_tasks(&std::fs::read_to_string(root.join("roles/k8s_addons/tasks/main.yml")).unwrap());
        let guard = addons
            .iter()
            .filter_map(|t| t.get("ansible.builtin.assert"))
            .find(|a| serde_yaml::to_string(&a["that"]).unwrap().contains("certificates"))
            .expect("nada comprueba que los dominios de certificates cuelgan de la zona");
        assert!(serde_yaml::to_string(&guard["that"]).unwrap().contains("dns_zone"));
    }

    // pixel-vps: CNPG 1.28 (EOL), dos instancias en el mismo disco, el barman
    // nativo (deprecado) a Azure. Aquí Postgres es su propio playbook (trae
    // sus secretos: un servidor sin base no los tiene), con una instancia, el
    // plugin barman-cloud archivando WAL, backup diario a S3, y un verify que
    // exige un backup completo. Roturas que atrapa: volver a meter CNPG en
    // `k8s`; más de una instancia por defecto; un Cluster sin archivar WAL o
    // sin backup programado; un secreto por línea de comandos o sin no_log; un
    // verify que no mira el backup ni el archivado.
    #[test]
    fn postgres_is_its_own_playbook_with_one_instance_and_s3_backups() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let k8s = m.playbooks.iter().find(|p| p.id == "k8s").unwrap();
        assert!(!k8s.vars.iter().any(|v| v.name.starts_with("cnpg") || v.name == "install_cnpg"), "CNPG vuelve a vivir dentro de k8s");
        let cnpg = m.playbooks.iter().find(|p| p.id == "cnpg").expect("sin playbook cnpg");
        assert_eq!((cnpg.risk.as_deref(), cnpg.verify.as_deref()), (Some(RISK_CHANGE), Some("cnpg-verify")));
        assert_eq!(cnpg.vars.iter().find(|v| v.name == "cnpg_instances").and_then(|v| v.default.as_ref()), Some(&serde_json::json!(1)), "más de una instancia por defecto");
        for secret in ["CNPG_S3_ACCESS_KEY_ID", "CNPG_S3_SECRET_ACCESS_KEY", "CNPG_OWNER_PASSWORD"] {
            assert!(cnpg.vars.iter().any(|v| v.secret && v.from.as_deref() == Some(secret)), "cnpg no declara el secreto {secret}");
        }
        let t = std::fs::read_to_string(root.join("roles/cnpg/templates/cnpg.yaml.j2")).unwrap();
        for needle in ["kind: ObjectStore", "s3Credentials", "isWALArchiver: true", "kind: ScheduledBackup", "instances: {{ cnpg_instances }}", "retentionPolicy"] {
            assert!(t.contains(needle), "el manifiesto de Postgres no trae `{needle}`");
        }
        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/cnpg/tasks/main.yml")).unwrap());
        let secrets = tasks.iter().find(|t| t.get("ansible.builtin.shell").and_then(|s| s.get("stdin")).is_some()).expect("los secretos no entran por stdin");
        assert_eq!(secrets["no_log"].as_bool(), Some(true), "los secretos salen en el log");
        assert!(!tasks.iter().any(|t| serde_yaml::to_string(t).unwrap().contains("--from-literal")), "un secreto va por la línea de comandos");
        let verify = std::fs::read_to_string(root.join("playbooks/cnpg-verify.yml")).unwrap();
        assert!(verify.contains("completed") && verify.contains("ContinuousArchiving"), "el verify no mira el backup o el archivado del WAL");
        // El primer arranque en gstd tardó 19 min en estar Ready: una espera
        // de 10 dio por fallido un clúster sano.
        let wait: u32 = verify
            .split("wait cluster/postgres")
            .nth(1)
            .and_then(|r| r.split("--timeout=").nth(1))
            .and_then(|r| r.split('s').next())
            .and_then(|n| n.trim().parse().ok())
            .expect("el verify no espera al clúster con un --timeout en segundos");
        assert!(wait >= 1800, "el verify espera {wait}s al clúster; el primer arranque midió 19 min");
    }

    // Valkey, el bus de cac-service. En pixel-vps era el chart de Bitnami con
    // Sentinel (que dejó de publicar imágenes gratis, y en un nodo Sentinel no
    // protege de nada). Aquí: su propio playbook con su secreto, la imagen
    // oficial fijada por digest, contraseña por un config montado (no en los
    // argumentos, que se ven en `ps`), AOF en un PVC, sin desalojo, y un
    // verify que exige que sin contraseña se niegue. Roturas que atrapa: meter
    // Valkey en `k8s`; una imagen por etiqueta; `--requirepass` en los
    // argumentos; `command` que se salta el entrypoint (y tini); un secreto
    // sin no_log; el AOF apagado; un verify que no prueba la negativa.
    #[test]
    fn valkey_is_its_own_playbook_with_auth_and_aof() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let k8s = m.playbooks.iter().find(|p| p.id == "k8s").unwrap();
        assert!(!k8s.vars.iter().any(|v| v.name.starts_with("valkey") || v.name == "install_valkey"), "Valkey vive dentro de k8s");
        let valkey = m.playbooks.iter().find(|p| p.id == "valkey").expect("sin playbook valkey");
        assert_eq!((valkey.risk.as_deref(), valkey.verify.as_deref()), (Some(RISK_CHANGE), Some("valkey-verify")));
        assert!(valkey.vars.iter().any(|v| v.secret && v.from.as_deref() == Some("VALKEY_PASSWORD")), "valkey no declara su contraseña");
        let image = valkey.vars.iter().find(|v| v.name == "valkey_image").and_then(|v| v.default.as_ref()).and_then(|d| d.as_str()).expect("sin valkey_image");
        assert!(image.starts_with("valkey/valkey:") && image.contains("@sha256:"), "Valkey no es la imagen oficial fijada por digest: {image}");

        let t = std::fs::read_to_string(root.join("roles/valkey/templates/valkey.yaml.j2")).unwrap();
        let docs: Vec<serde_yaml::Value> = serde_yaml::Deserializer::from_str(&t).map(|d| serde_yaml::Value::deserialize(d).unwrap()).collect();
        let sts = docs.iter().find(|d| d["kind"] == "StatefulSet").expect("sin StatefulSet");
        let c = &sts["spec"]["template"]["spec"]["containers"][0];
        assert!(c.get("command").is_none(), "`command` se salta el entrypoint de la imagen");
        let args: Vec<&str> = c["args"].as_sequence().unwrap().iter().filter_map(|a| a.as_str()).collect();
        assert!(!args.iter().any(|a| a.contains("requirepass")), "la contraseña va en los argumentos");
        assert!(args.windows(2).any(|w| w == ["--appendonly", "yes"]), "sin AOF");
        assert!(args.windows(2).any(|w| w == ["--maxmemory-policy", "noeviction"]), "el bus desaloja claves");
        assert!(args.contains(&"/etc/valkey/valkey.conf"), "el servidor no lee el config con la contraseña");
        let claim = &sts["spec"]["volumeClaimTemplates"][0]["spec"];
        assert_eq!(claim["storageClassName"].as_str(), Some("local-path"), "el AOF no tiene volumen");

        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/valkey/tasks/main.yml")).unwrap());
        let secret = tasks.iter().find(|t| t.get("ansible.builtin.shell").and_then(|s| s.get("stdin")).is_some()).expect("la contraseña no entra por stdin");
        assert_eq!(secret["no_log"].as_bool(), Some(true), "la contraseña sale en el log");
        let stdin = secret["ansible.builtin.shell"]["stdin"].as_str().unwrap();
        assert!(stdin.contains("valkey-password:") && stdin.contains("valkey.conf:"), "el Secret no trae la clave que copia cac-valkey o el config");

        let verify = std::fs::read_to_string(root.join("playbooks/valkey-verify.yml")).unwrap();
        assert!(verify.contains("NOAUTH") && verify.contains("PONG") && verify.contains("appendonly"), "el verify no prueba la negativa, el PONG o el AOF");
    }

    // media-core replaces Dwit's image-service as an internal stateless service
    // in the media namespace: zero secrets, non-root user 65532, read-only rootfs,
    // bounded CPU/memory, ephemeral-storage request with no eviction-triggering
    // limit (matching gstd disk-pressure guards), ClusterIP only, and
    // CiliumNetworkPolicy ingress restricted to cac-service in namespace cac plus
    // host probes.
    #[test]
    fn media_core_is_its_own_playbook_with_internal_network_and_bounded_resources() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let k8s = m.playbooks.iter().find(|p| p.id == "k8s").unwrap();
        assert!(!k8s.vars.iter().any(|v| v.name.starts_with("media_core")), "media-core lives inside k8s");

        let pb = m.playbooks.iter().find(|p| p.id == "media-core").expect("missing media-core playbook");
        assert_eq!((pb.risk.as_deref(), pb.verify.as_deref(), pb.rollback.as_deref()), (Some(RISK_CHANGE), Some("media-core-verify"), Some("manual")));
        assert!(pb.vars.iter().all(|v| !v.secret), "media-core must not require secrets");
        let default_str = |name: &str| {
            pb.vars.iter().find(|v| v.name == name).and_then(|v| v.default.as_ref()).and_then(|d| d.as_str()).unwrap_or_else(|| panic!("missing {name}"))
        };
        assert_eq!(default_str("media_core_image"), "ghcr.io/g-studio-labs/media-core:0.2.0");
        assert_eq!(default_str("media_core_namespace"), "media");

        let raw_tpl = std::fs::read_to_string(root.join("roles/media_core/templates/media-core.yaml.j2")).unwrap();
        let rendered = raw_tpl
            .replace("{{ media_core_namespace }}", "media")
            .replace("{{ media_core_image }}", "ghcr.io/g-studio-labs/media-core:0.2.0")
            .replace("{{ media_core_replicas }}", "1")
            .replace("{{ media_core_concurrency }}", "2")
            .replace("{{ media_core_cpu_request }}", "100m")
            .replace("{{ media_core_cpu_limit }}", "2")
            .replace("{{ media_core_memory_request }}", "256Mi")
            .replace("{{ media_core_memory_limit }}", "1Gi")
            .replace("{{ media_core_ephemeral_request }}", "256Mi")
            .replace("{{ media_core_tmp_size_limit }}", "1200Mi")
            .replace("{% for client in media_core_allowed_clients %}\n", "")
            .replace("{% endfor %}\n", "")
            .replace("{{ client.namespace }}", "cac")
            .replace("{{ client.app }}", "cac-service");
        let docs: Vec<serde_yaml::Value> = serde_yaml::Deserializer::from_str(&rendered)
            .map(|d| serde_yaml::Value::deserialize(d).unwrap())
            .filter(|v| !v.is_null())
            .collect();

        let ns = k8s_doc(&docs, "Namespace", "media");
        assert_eq!(ns["metadata"]["labels"]["pod-security.kubernetes.io/enforce"].as_str(), Some("restricted"));

        let dep = k8s_doc(&docs, "Deployment", "media-core");
        let pod_spec = &dep["spec"]["template"]["spec"];
        assert!(pod_spec.get("priorityClassName").is_none(), "media-core must stay at default priority below cac-production");
        assert_eq!(pod_spec["automountServiceAccountToken"].as_bool(), Some(false));
        assert_eq!(pod_spec["securityContext"]["runAsNonRoot"].as_bool(), Some(true));
        assert_eq!(pod_spec["securityContext"]["runAsUser"].as_u64(), Some(65532));

        let c = &pod_spec["containers"][0];
        assert_eq!(c["securityContext"]["readOnlyRootFilesystem"].as_bool(), Some(true));
        assert_eq!(c["securityContext"]["allowPrivilegeEscalation"].as_bool(), Some(false));
        assert!(!c["resources"]["requests"]["ephemeral-storage"].is_null(), "ephemeral-storage request missing");
        assert!(c["resources"]["limits"]["ephemeral-storage"].is_null(), "ephemeral-storage limit must stay unset under gstd disk-pressure guards");
        assert!(!c["resources"]["limits"]["cpu"].is_null() && !c["resources"]["limits"]["memory"].is_null());
        assert_eq!(c["readinessProbe"]["httpGet"]["path"].as_str(), Some("/healthz"));
        assert_eq!(c["livenessProbe"]["httpGet"]["path"].as_str(), Some("/healthz"));
        assert_eq!(pod_spec["volumes"][0]["emptyDir"]["sizeLimit"].as_str(), Some("1200Mi"));

        let svc = k8s_doc(&docs, "Service", "media-core");
        assert_eq!(svc["spec"]["type"].as_str(), Some("ClusterIP"));

        let cnp = k8s_doc(&docs, "CiliumNetworkPolicy", "media-core-ingress");
        assert_eq!(cnp["spec"]["endpointSelector"]["matchLabels"]["app"].as_str(), Some("media-core"));
        let ing = cnp["spec"]["ingress"].as_sequence().unwrap();
        assert_eq!(ing[0]["fromEndpoints"][0]["matchLabels"]["k8s:io.kubernetes.pod.namespace"].as_str(), Some("cac"));
        assert_eq!(ing[0]["fromEndpoints"][0]["matchLabels"]["app"].as_str(), Some("cac-service"));
        assert_eq!(ing[1]["fromEntities"][0].as_str(), Some("host"));

        let np = k8s_doc(&docs, "NetworkPolicy", "media-core-no-egress");
        assert_eq!(np["spec"]["egress"].as_sequence().unwrap().len(), 0);

        let verify = std::fs::read_to_string(root.join("playbooks/media-core-verify.yml")).unwrap();
        assert!(verify.contains("/healthz") && verify.contains("ClusterIP") && verify.contains("65532"), "verify playbook missing core checks");
    }

    // El runner de GitHub Actions (ARC), como el `dwit-kb` de Dwit: su propio
    // playbook con la GitHub App como secreto, controlador y scale set con la
    // misma versión, un pod por job con dind, y una cuenta de servicio sin
    // permisos (cualquier permiso suyo lo tendría todo job de todo repo).
    // Roturas que atrapa: meter el runner en `k8s`; versiones distintas para
    // los dos charts; runners siempre encendidos; la llave fuera de stdin o
    // sin no_log; permisos de clúster para `arc-runner`, o fuera de los
    // namespaces pedidos, o con `*`; un verify que no mira el listener o los
    // permisos.
    #[test]
    fn the_runner_is_its_own_playbook_and_its_pods_have_no_permissions() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let k8s = m.playbooks.iter().find(|p| p.id == "k8s").unwrap();
        assert!(!k8s.vars.iter().any(|v| v.name.starts_with("runner") || v.name == "install_runner"), "el runner vive dentro de k8s");
        let runner = m.playbooks.iter().find(|p| p.id == "runner").expect("sin playbook runner");
        assert_eq!((runner.risk.as_deref(), runner.verify.as_deref()), (Some(RISK_CHANGE), Some("runner-verify")));
        for secret in ["ARC_GITHUB_APP_ID", "ARC_GITHUB_APP_INSTALLATION_ID", "ARC_GITHUB_APP_PRIVATE_KEY"] {
            assert!(runner.vars.iter().any(|v| v.secret && v.from.as_deref() == Some(secret)), "runner no declara el secreto {secret}");
        }

        let role = std::fs::read_to_string(root.join("roles/runner/tasks/main.yml")).unwrap();
        let tasks = ansible_tasks(&role);
        let charts: Vec<&serde_yaml::Value> = tasks.iter().filter_map(|t| t.get("kubernetes.core.helm")).collect();
        assert_eq!(charts.len(), 2, "no son el controlador y el scale set");
        for c in &charts {
            assert_eq!(c["chart_version"].as_str(), Some("{{ runner_arc_version }}"), "un chart de ARC no va con runner_arc_version");
        }
        let secret = tasks
            .iter()
            .find(|t| t.get("ansible.builtin.shell").and_then(|s| s.get("stdin")).and_then(|s| s.as_str()).is_some_and(|s| s.contains("github_app_private_key")))
            .expect("la llave de la App no entra por stdin");
        assert_eq!(secret["no_log"].as_bool(), Some(true), "la llave de la App sale en el log");
        // Sobre las tareas parseadas, no el texto: un comentario que lo nombre
        // no cuenta. Permisos sí, pero sólo de namespace y sólo en los que se
        // piden: nunca de clúster, nunca `*`.
        let text = |t: &serde_yaml::Value| serde_yaml::to_string(t).unwrap();
        assert!(!tasks.iter().any(|t| text(t).contains("kind: ClusterRole")), "el rol le da permisos de clúster a la cuenta de los runners");
        let grants: Vec<&serde_yaml::Value> = tasks.iter().filter(|t| text(t).contains("RoleBinding")).collect();
        assert_eq!(grants.len(), 1, "los permisos del runner salen de más de un sitio");
        assert!(
            grants[0]["loop"].as_str().is_some_and(|l| l.contains("runner_deploy_namespaces")),
            "los permisos del runner no se limitan a runner_deploy_namespaces"
        );
        let stdin = grants[0]["ansible.builtin.shell"]["stdin"].as_str().unwrap();
        assert!(!stdin.contains('*'), "un Role del runner con `*`");
        let docs: Vec<serde_yaml::Value> = serde_yaml::Deserializer::from_str(&stdin.replace("{{ item }}", "pedido"))
            .map(|d| serde_yaml::Value::deserialize(d).unwrap())
            .collect();
        for kind in ["Role", "RoleBinding"] {
            let d = docs.iter().find(|d| d["kind"] == kind).unwrap_or_else(|| panic!("sin {kind} para el runner"));
            assert_eq!(d["metadata"]["namespace"].as_str(), Some("pedido"), "el {kind} del runner no es del namespace pedido");
        }

        let values = std::fs::read_to_string(root.join("roles/runner/templates/runner-values.yaml.j2")).unwrap();
        let v: serde_yaml::Value = serde_yaml::from_str(&values.replace("{{ runner_max }}", "3")).unwrap();
        assert_eq!(v["minRunners"].as_i64(), Some(0), "hay runners encendidos sin jobs");
        assert_eq!(v["containerMode"]["type"].as_str(), Some("dind"), "sin Docker en el job");
        assert_eq!(v["githubConfigSecret"].as_str(), Some("arc-github"));
        assert_eq!(v["template"]["spec"]["serviceAccountName"].as_str(), Some("arc-runner"), "los pods no usan la cuenta sin permisos");

        let verify = std::fs::read_to_string(root.join("playbooks/runner-verify.yml")).unwrap();
        assert!(verify.contains("runner-scale-set") || verify.contains("scale-set-name"), "el verify no mira el listener");
        assert!(verify.contains("can-i --list --as=system:serviceaccount:arc-runners:arc-runner"), "el verify no mira los permisos de los pods");
    }

    // El runner de la org de otro corre en el nodo de cac de producción, así
    // que no es una copia del de cac: sin dind (root en el nodo), su propio
    // namespace con Pod Security, una política de red que sólo deja salir a
    // internet, al DNS y al API, y ningún permiso que no ponga el chart.
    // Roturas que atrapa: volver a dind; que instale su propio controlador
    // (dos dueños, versiones mezcladas); darle un Role o RoleBinding propio;
    // la llave fuera de stdin o sin no_log; quitar Pod Security, la cuota o
    // los límites por defecto; abrir la red a `cluster`, `host`, `all` o por
    // CIDR; un verify que no prueba que cac queda fuera.
    #[test]
    fn the_isolated_runner_has_no_docker_and_cannot_reach_cac() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let pb = m.playbooks.iter().find(|p| p.id == "runner-isolated").expect("sin playbook runner-isolated");
        assert_eq!((pb.risk.as_deref(), pb.verify.as_deref()), (Some(RISK_CHANGE), Some("runner-isolated-verify")));
        for secret in ["ISOLATED_ARC_GITHUB_APP_ID", "ISOLATED_ARC_GITHUB_APP_INSTALLATION_ID", "ISOLATED_ARC_GITHUB_APP_PRIVATE_KEY"] {
            assert!(pb.vars.iter().any(|v| v.secret && v.from.as_deref() == Some(secret)), "runner-isolated no declara el secreto {secret}");
        }

        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/runner_isolated/tasks/main.yml")).unwrap());
        let text = |t: &serde_yaml::Value| serde_yaml::to_string(t).unwrap();
        let charts: Vec<&serde_yaml::Value> = tasks.iter().filter_map(|t| t.get("kubernetes.core.helm")).collect();
        assert_eq!(charts.len(), 1, "instala algo más que su scale set");
        assert!(charts[0]["chart_ref"].as_str().unwrap().ends_with("/gha-runner-scale-set"), "instala algo que no es su scale set (¿su propio controlador?)");
        assert_eq!(charts[0]["chart_version"].as_str(), Some("{{ runner_arc_version }}"));
        let helm_task = tasks.iter().find(|t| t.get("kubernetes.core.helm").is_some()).unwrap();
        assert_eq!(helm_task["loop"].as_str(), Some("{{ runner_isolated_lanes }}"), "the chart is not installed once per lane");
        for kind in ["kind: Role", "kind: RoleBinding", "kind: ClusterRole"] {
            assert!(!tasks.iter().any(|t| text(t).contains(kind)), "el rol da permisos propios ({kind}); los únicos son los del chart");
        }
        let stdin_of = |needle: &str| -> String {
            tasks
                .iter()
                .filter_map(|t| t.get("ansible.builtin.shell").and_then(|s| s.get("stdin")).and_then(|s| s.as_str()).map(|s| (t, s)))
                .find(|(_, s)| s.contains(needle))
                .map(|(t, s)| {
                    if needle == "github_app_private_key" {
                        assert_eq!(t["no_log"].as_bool(), Some(true), "la llave de la App sale en el log");
                    }
                    s.to_string()
                })
                .unwrap_or_else(|| panic!("ninguna tarea aplica «{needle}» por stdin"))
        };
        stdin_of("github_app_private_key");
        let docs = |s: String| -> Vec<serde_yaml::Value> {
            serde_yaml::Deserializer::from_str(&s.replace("{{ runner_isolated_namespace }}", "ns"))
                .map(|d| serde_yaml::Value::deserialize(d).unwrap())
                .collect()
        };
        let ns = docs(stdin_of("kind: Namespace"));
        let namespace = ns.iter().find(|d| d["kind"] == "Namespace").unwrap();
        assert_eq!(namespace["metadata"]["labels"]["pod-security.kubernetes.io/enforce"].as_str(), Some("baseline"), "sin Pod Security");
        for kind in ["ResourceQuota", "LimitRange"] {
            assert!(ns.iter().any(|d| d["kind"] == kind), "sin {kind} en su namespace");
        }

        let policy = docs(stdin_of("CiliumNetworkPolicy")).remove(0);
        assert_eq!(policy["spec"]["endpointSelector"], serde_yaml::Value::Mapping(Default::default()), "la política no elige a todo el namespace");
        let allowed = ["world", "kube-apiserver"];
        for rule in policy["spec"]["egress"].as_sequence().unwrap() {
            assert!(rule.get("toCIDR").is_none() && rule.get("toCIDRSet").is_none(), "la red se abre por CIDR");
            for e in rule["toEntities"].as_sequence().into_iter().flatten() {
                assert!(allowed.contains(&e.as_str().unwrap()), "la red se abre a {e:?}");
            }
            for ep in rule["toEndpoints"].as_sequence().into_iter().flatten() {
                let labels = &ep["matchLabels"];
                let own_namespace = ep.as_mapping().is_some_and(|m| m.is_empty());
                let dns = labels["k8s-app"].as_str() == Some("kube-dns");
                assert!(own_namespace || dns, "la red se abre a otros pods: {ep:?}");
            }
        }

        let values = std::fs::read_to_string(root.join("roles/runner_isolated/templates/runner-isolated-values.yaml.j2")).unwrap();
        let v = k8s_docs(&values).remove(0);
        assert_eq!(v["containerMode"]["type"].as_str(), Some("kubernetes"), "los jobs de otra org con Docker privilegiado");
        assert_eq!(v["minRunners"].as_i64(), Some(0), "hay runners encendidos sin jobs");
        assert!(v["template"]["spec"]["serviceAccountName"].is_null(), "los pods no usan la cuenta que el chart limita a su namespace");
        assert!(!values.contains("privileged"), "un contenedor privilegiado");

        let verify = std::fs::read_to_string(root.join("playbooks/runner-isolated-verify.yml")).unwrap();
        assert!(verify.contains("-gha-rs-kube-mode -n default"), "el verify no mira los permisos de la cuenta fuera de su namespace");
        assert!(verify.contains("scale-set-namespace={{ ns }}"), "el verify toma por suyo el listener de otro scale set con el mismo nombre");
        for target in ["postgres-rw.data:5432", "valkey.data:6379", "cac-service.cac:80"] {
            assert!(verify.contains(target), "el verify no prueba que {target} queda fuera");
        }
    }

    // A client's CI shares gstd with cac production, and heavy Playwright jobs
    // (4 shards per PR head) must queue instead of starving each other or cac.
    // The role's templates are rendered with minijinja, so units, sums and
    // timeouts are checked as values, not as text. Breaks it catches: a runner
    // or job pod without build-low; a quota that does not count every lane, the
    // job pod or the services (pods it refuses do not queue: ARC backs off for
    // up to ~16 min); a PVC count of one lane; wrong CPU/memory units in a
    // runner or job pod; a prepare-job timeout too short to wait in Pending;
    // job pods placed by nodeName; only-build-low applied before helm (a job
    // that starts in between is refused); a verify that skips the heavy lane or
    // can never fail.
    #[test]
    fn ci_pods_queue_on_the_node_and_yield_to_cac() {
        use serde_yaml::Value as Y;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");

        fn render(template: &str, ctx: &Y) -> String {
            let mut env = minijinja::Environment::new();
            env.set_undefined_behavior(minijinja::UndefinedBehavior::Strict);
            env.render_str(template, minijinja::Value::from_serialize(ctx)).unwrap_or_else(|e| panic!("{e:#}\n{template}"))
        }
        fn render_all(v: &Y, ctx: &Y) -> Y {
            match v {
                Y::String(s) => Y::String(render(s, ctx)),
                Y::Sequence(s) => Y::Sequence(s.iter().map(|x| render_all(x, ctx)).collect()),
                Y::Mapping(m) => Y::Mapping(m.iter().map(|(k, x)| (k.clone(), render_all(x, ctx))).collect()),
                other => other.clone(),
            }
        }
        fn docs(text: &str) -> Vec<Y> {
            serde_yaml::Deserializer::from_str(text).map(|d| Y::deserialize(d).unwrap()).filter(|v| !v.is_null()).collect()
        }
        let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let num = |v: &Y| -> f64 { v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or_else(|| panic!("not a number: {v:?}")) };

        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let pb = m.playbooks.iter().find(|p| p.id == "runner-isolated").unwrap();
        let mut base = serde_yaml::Mapping::new();
        for v in &pb.vars {
            if let Some(d) = &v.default {
                base.insert(Y::String(v.name.clone()), serde_yaml::to_value(d).unwrap());
            }
        }
        let default = |name: &str| -> f64 { num(base.get(name).unwrap_or_else(|| panic!("runner-isolated has no default for {name}"))) };
        assert_eq!(default("runner_isolated_heavy_max"), 4.0);
        assert!(default("runner_isolated_heavy_cpu") >= 1.0, "a heavy runner that reserves less than a core is admitted with no room");
        assert!(default("runner_isolated_heavy_memory_gi") >= 2.0);
        assert!(default("runner_isolated_heavy_memory_limit_gi") >= default("runner_isolated_heavy_memory_gi"));
        for job in ["runner_isolated_job_cpu", "runner_isolated_job_memory_gi", "runner_isolated_job_memory_limit_gi"] {
            assert!(default(job) > 0.0, "{job}");
        }

        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/runner_isolated/tasks/main.yml")).unwrap());
        let stdin_task = |needle: &str| -> usize {
            let hits: Vec<usize> = tasks
                .iter()
                .enumerate()
                .filter(|(_, t)| t.get("ansible.builtin.shell").and_then(|s| s.get("stdin")).and_then(|s| s.as_str()).is_some_and(|s| s.contains(needle)))
                .map(|(i, _)| i)
                .collect();
            assert_eq!(hits.len(), 1, "«{needle}» is applied by {} tasks", hits.len());
            hits[0]
        };
        let ns_at = stdin_task("kind: Namespace");
        let only_at = stdin_task("name: only-build-low");
        let helm_at = tasks.iter().position(|t| t.get("kubernetes.core.helm").is_some()).unwrap();
        assert!(ns_at < helm_at, "the hook template and build-low must exist before the runner pods mount them");
        assert!(only_at > helm_at, "only-build-low before helm refuses the pods of a job that starts in between");
        let assert_at = tasks.iter().position(|t| t.get("ansible.builtin.assert").is_some_and(|a| norm(&serde_yaml::to_string(&a["that"]).unwrap()) == "runner_image | default('') | length > 0")).expect("no runner_image assert");
        assert!(assert_at < ns_at);

        for (label, overrides) in [
            ("defaults", vec![]),
            ("pinned", vec![]),
            ("resized", vec![("runner_isolated_max", 6.0), ("runner_isolated_heavy_max", 2.0), ("runner_isolated_heavy_cpu", 1.5), ("runner_isolated_job_cpu", 1.0)]),
        ] {
            let mut ctx = base.clone();
            for (k, v) in [
                ("runner_isolated_name", "demo"),
                ("runner_isolated_github_config_url", "https://github.com/demo-org"),
                ("runner_image", "registry.example/runner:1"),
                ("ansible_managed", "managed"),
            ] {
                ctx.insert(k.into(), v.into());
            }
            ctx.entry("runner_isolated_max".into()).or_insert(8.into());
            for (k, v) in &overrides {
                ctx.insert((*k).into(), serde_yaml::to_value(v).unwrap());
            }
            if label == "pinned" {
                ctx.insert("runner_isolated_pvc_quota".into(), Y::from(12));
            }
            let mut ctx = Y::Mapping(ctx);
            for t in &tasks {
                if let Some(Y::Mapping(facts)) = t.get("ansible.builtin.set_fact") {
                    for (k, v) in facts {
                        let rendered = render_all(v, &ctx);
                        ctx.as_mapping_mut().unwrap().insert(k.clone(), rendered);
                    }
                }
            }
            let c = |name: &str| num(&ctx[name]);
            let lanes = ctx["runner_isolated_lanes"].as_sequence().unwrap().clone();
            assert_eq!(lanes.iter().map(|l| l["name"].as_str().unwrap()).collect::<Vec<_>>(), ["demo", "demo-heavy"], "{label}");
            let expected = [
                (c("runner_isolated_max"), 0.5, 2.0, 6.0),
                (c("runner_isolated_heavy_max"), c("runner_isolated_heavy_cpu"), c("runner_isolated_heavy_memory_gi"), c("runner_isolated_heavy_memory_limit_gi")),
            ];
            for (l, (max, cpu, mem, limit)) in lanes.iter().zip(expected) {
                assert_eq!((num(&l["max"]), num(&l["cpu"]), num(&l["memory_gi"]), num(&l["memory_limit_gi"])), (max, cpu, mem, limit), "{label}: lane {}", l["name"].as_str().unwrap());
            }

            let (svc_cpu, svc_mem) = (c("runner_isolated_service_cpu"), c("runner_isolated_service_memory_gi"));
            let quota_cpu = expected.iter().map(|(max, cpu, ..)| max * (cpu + c("runner_isolated_job_cpu") + 2.0 * svc_cpu)).sum::<f64>();
            let quota_mem = expected.iter().map(|(max, _, mem, _)| max * (mem + c("runner_isolated_job_memory_gi") + 2.0 * svc_mem)).sum::<f64>();
            let pvcs = if label == "pinned" { 12.0 } else { expected.iter().map(|e| e.0).sum::<f64>() * 2.0 };

            let ns = docs(&render(tasks[ns_at]["ansible.builtin.shell"]["stdin"].as_str().unwrap(), &ctx));
            let ours = k8s_doc(&ns, "PriorityClass", "build-low");
            let theirs = k8s_doc(&k8s_docs(&std::fs::read_to_string(root.join("roles/build_box/templates/build-box.yaml.j2")).unwrap()), "PriorityClass", "build-low").clone();
            for f in ["value", "preemptionPolicy", "globalDefault"] {
                assert_eq!(ours[f], theirs[f], "build-low's {f} differs between runner_isolated and build_box");
            }
            let hard = &k8s_doc(&ns, "ResourceQuota", "ci")["spec"]["hard"];
            assert_eq!(hard["requests.cpu"].as_str(), Some(format!("{}m", (quota_cpu * 1000.0).round() as i64).as_str()), "{label}: CPU quota");
            assert_eq!(hard["requests.memory"].as_str(), Some(format!("{}Mi", (quota_mem * 1024.0).round() as i64).as_str()), "{label}: memory quota");
            assert_eq!(hard["persistentvolumeclaims"].as_str(), Some(format!("{}", pvcs as i64).as_str()), "{label}: PVC quota");
            let limit_range = &k8s_doc(&ns, "LimitRange", "ci")["spec"]["limits"][0]["defaultRequest"];
            assert_eq!(
                (limit_range["cpu"].as_str().map(str::to_string), limit_range["memory"].as_str().map(str::to_string)),
                (Some(format!("{}m", (svc_cpu * 1000.0) as i64)), Some(format!("{}Mi", (svc_mem * 1024.0) as i64))),
                "{label}: the quota counts services at one size and the LimitRange gives another"
            );
            let hook = k8s_doc(&ns, "ConfigMap", "hook-template");
            let job_pod: Y = serde_yaml::from_str(hook["data"]["job.yaml"].as_str().unwrap()).unwrap();
            assert_eq!(job_pod["spec"]["priorityClassName"].as_str(), Some("build-low"), "job pods run without build-low");
            let job = job_pod["spec"]["containers"].as_sequence().unwrap().iter().find(|c| c["name"] == "$job").expect("the template does not size the job container");
            assert_eq!(job["resources"]["requests"]["cpu"].as_str(), Some(format!("{}m", (c("runner_isolated_job_cpu") * 1000.0) as i64).as_str()), "{label}: job CPU");
            assert_eq!(job["resources"]["requests"]["memory"].as_str(), Some(format!("{}Mi", (c("runner_isolated_job_memory_gi") * 1024.0) as i64).as_str()), "{label}: job memory");
            assert_eq!(job["resources"]["limits"]["memory"].as_str(), Some(format!("{}Mi", (c("runner_isolated_job_memory_limit_gi") * 1024.0) as i64).as_str()), "{label}: job memory limit");

            let only = docs(&render(tasks[only_at]["ansible.builtin.shell"]["stdin"].as_str().unwrap(), &ctx));
            let only_low = k8s_doc(&only, "ResourceQuota", "only-build-low");
            assert_eq!(only_low["spec"]["hard"]["pods"].as_str(), Some("0"));
            let expr = &only_low["spec"]["scopeSelector"]["matchExpressions"][0];
            assert_eq!(
                (expr["scopeName"].as_str(), expr["operator"].as_str(), expr["values"][0].as_str(), expr["values"].as_sequence().map(|v| v.len())),
                (Some("PriorityClass"), Some("NotIn"), Some("build-low"), Some(1)),
                "pods of another priority are not refused"
            );

            let values_src = std::fs::read_to_string(root.join("roles/runner_isolated/templates/runner-isolated-values.yaml.j2")).unwrap();
            let mut lane_values = Vec::new();
            for (l, (max, cpu, mem, limit)) in lanes.iter().zip(expected) {
                let mut lane_ctx = ctx.clone();
                lane_ctx.as_mapping_mut().unwrap().insert("lane".into(), l.clone());
                let v = docs(&render(&values_src, &lane_ctx)).remove(0);
                let name = l["name"].as_str().unwrap();
                assert_eq!(v["runnerScaleSetName"].as_str(), Some(name));
                assert_eq!(v["maxRunners"].as_f64(), Some(max), "{label}: {name} max");
                assert_eq!(v["githubConfigUrl"].as_str(), Some("https://github.com/demo-org"), "a lane registers somewhere else (bbabe50f)");
                let spec = &v["template"]["spec"];
                assert_eq!(spec["priorityClassName"].as_str(), Some("build-low"), "runner pods run without build-low");
                let runner = &spec["containers"][0];
                assert_eq!(runner["image"].as_str(), Some("registry.example/runner:1"));
                let res = &runner["resources"];
                assert_eq!(res["requests"]["cpu"].as_str(), Some(format!("{}m", (cpu * 1000.0) as i64).as_str()), "{label}: {name} runner CPU");
                assert_eq!(res["requests"]["memory"].as_str(), Some(format!("{}Mi", (mem * 1024.0) as i64).as_str()), "{label}: {name} runner memory");
                assert_eq!(res["limits"]["memory"].as_str(), Some(format!("{}Mi", (limit * 1024.0) as i64).as_str()), "{label}: {name} runner memory limit");
                let env = |n: &str| runner["env"].as_sequence().unwrap().iter().find(|e| e["name"] == n).and_then(|e| e["value"].as_str()).map(str::to_string);
                assert_eq!(env("ACTIONS_RUNNER_USE_KUBE_SCHEDULER").as_deref(), Some("true"), "job pods skip the scheduler and fail on a full node");
                let timeout: u64 = env("ACTIONS_RUNNER_PREPARE_JOB_TIMEOUT_SECONDS").expect("no prepare-job timeout").parse().unwrap();
                assert!(timeout >= 600, "{name}: a job pod Pending on a full node fails after {timeout}s instead of waiting");
                let template_path = env("ACTIONS_RUNNER_CONTAINER_HOOK_TEMPLATE").expect("the hook gets no template");
                let mount = runner["volumeMounts"].as_sequence().unwrap().iter().find(|m| template_path.starts_with(m["mountPath"].as_str().unwrap())).expect("the template path is not mounted");
                let volume = spec["volumes"].as_sequence().unwrap().iter().find(|v| v["name"] == mount["name"]).unwrap();
                assert_eq!(volume["configMap"]["name"].as_str(), Some("hook-template"));
                assert!(template_path.ends_with("/job.yaml"));
                lane_values.push((name.to_string(), format!("{} {}", spec["priorityClassName"].as_str().unwrap(), template_path)));
            }

            let chart = &tasks[helm_at];
            assert_eq!(chart["loop"].as_str(), Some("{{ runner_isolated_lanes }}"), "the chart is not installed once per lane");
            let values_files = render_all(&chart["kubernetes.core.helm"]["values_files"], &{
                let mut lane_ctx = ctx.clone();
                lane_ctx.as_mapping_mut().unwrap().insert("lane".into(), lanes[1].clone());
                lane_ctx
            });
            let values_task = tasks.iter().find(|t| t.get("ansible.builtin.template").is_some()).unwrap();
            assert_eq!(values_task["loop"].as_str(), Some("{{ runner_isolated_lanes }}"));
            let mut lane_ctx = ctx.clone();
            lane_ctx.as_mapping_mut().unwrap().insert("lane".into(), lanes[1].clone());
            assert_eq!(values_files[0].as_str(), Some(render(values_task["ansible.builtin.template"]["dest"].as_str().unwrap(), &lane_ctx).as_str()), "helm reads another file than the one the lane's values are written to");

            let dropin = base.get("runner_isolated_logind_dropin").and_then(|v| v.as_str()).expect("no drop-in default").to_string();
            assert!(dropin.starts_with("/etc/systemd/logind.conf.d/") && dropin.ends_with(".conf"), "logind only reads drop-ins from logind.conf.d: {dropin}");
            let verify_pb = m.playbooks.iter().find(|p| p.id == "runner-isolated-verify").unwrap();
            let verify_dropin = verify_pb.vars.iter().find(|v| v.name == "runner_isolated_logind_dropin").and_then(|v| v.default.as_ref()).map(|d| serde_yaml::to_value(d).unwrap());
            assert_eq!(verify_dropin.as_ref().and_then(|v| v.as_str()), Some(dropin.as_str()), "the verify reads another drop-in than the role writes");
            let dir_at = tasks.iter().position(|t| t.get("ansible.builtin.file").is_some_and(|f| f["state"].as_str() == Some("directory") && f["path"].as_str() == Some("{{ runner_isolated_logind_dropin | dirname }}"))).expect("nothing creates logind.conf.d, which does not exist on gstd, and copy does not create parents");
            let copy_at = tasks.iter().position(|t| t.get("ansible.builtin.copy").is_some_and(|c| render(c["dest"].as_str().unwrap(), &ctx) == dropin)).expect("no logind drop-in");
            assert!(dir_at < copy_at, "the drop-in is copied before its directory exists");
            let shm_task = &tasks[copy_at];
            assert_eq!(shm_task["ansible.builtin.copy"]["dest"].as_str(), Some("{{ runner_isolated_logind_dropin }}"), "the role hardcodes the drop-in path the verify reads from a variable");
            assert_eq!(shm_task["ansible.builtin.copy"]["content"].as_str().map(norm).as_deref(), Some("[Login] RemoveIPC=no"), "logind deletes the runner's /dev/shm files when the ops user logs out");
            let enable = tasks.iter().find(|t| t["ansible.builtin.command"]["cmd"].as_str().is_some_and(|c| c.starts_with("loginctl enable-linger"))).expect("no enable-linger");
            assert_eq!(enable["ansible.builtin.command"]["cmd"].as_str(), Some("loginctl enable-linger {{ ops_user }}"));
            assert_eq!(enable["when"].as_str(), Some("ops_linger.stdout | trim != 'yes'"));
            let linger_read = tasks.iter().find(|t| t["register"].as_str() == Some("ops_linger")).expect("no linger read");
            assert_eq!(linger_read["ansible.builtin.command"]["cmd"].as_str(), Some("loginctl show-user {{ ops_user }} -p Linger --value"));
            assert_eq!(linger_read["check_mode"].as_bool(), Some(false), "under --check the linger read is skipped and ops_linger.stdout does not exist");
            assert_eq!(base.get("ops_user").and_then(|v| v.as_str()), Some("infra_devops"));
            let keys = |t: &Y| -> Vec<String> { let mut k: Vec<String> = t.as_mapping().unwrap().keys().map(|k| k.as_str().unwrap().to_string()).collect(); k.sort(); k };
            let scan_at = tasks.iter().position(|t| t.get("ansible.builtin.set_fact").is_some_and(|f| f.get("runner_isolated_wait_scan").is_some())).expect("no wait scan");
            let drain_at = tasks.iter().position(|t| t["register"].as_str() == Some("pods_without_low")).expect("nothing waits for pods without build-low");
            assert!(helm_at < scan_at && scan_at < drain_at && drain_at < only_at, "the wait for old pods goes after helm and before only-build-low");
            let drain = &tasks[drain_at];
            // An exhausted wait must be fatal: failed_when/ignore_errors on it lets only-build-low apply over runners on the old template.
            assert_eq!(
                keys(drain),
                ["ansible.builtin.shell", "changed_when", "check_mode", "delay", "name", "register", "retries", "until", "when"],
                "the wait task carries a key that can swallow its failure"
            );
            assert_eq!(keys(&tasks[only_at]), ["ansible.builtin.shell", "changed_when", "name", "register"], "only-build-low carries a key that can swallow its failure");
            assert_eq!(drain["retries"].as_u64().unwrap() * drain["delay"].as_u64().unwrap(), 1800, "the wait is not the 30 min the dry run announces");
            assert_eq!(drain["when"].as_str(), Some("not ansible_check_mode"), "the dry run would wait for pods helm never changes");
            assert_eq!(drain["check_mode"].as_bool(), Some(false));
            assert_eq!(drain["ansible.builtin.shell"]["cmd"].as_str(), Some("{{ runner_isolated_wait_scan }}"));
            assert_eq!(drain["ansible.builtin.shell"]["executable"].as_str(), Some("/bin/bash"));
            let until = drain["until"].as_str().unwrap().to_string();
            let preview = tasks.iter().find(|t| t["register"].as_str() == Some("wait_preview")).expect("the dry run does not read what the apply will wait for");
            assert_eq!(preview["ansible.builtin.shell"]["cmd"].as_str(), Some("{{ runner_isolated_wait_scan }}"));
            assert_eq!((preview["when"].as_str(), preview["check_mode"].as_bool()), (Some("ansible_check_mode"), Some(false)));
            assert!(tasks.iter().any(|t| t["when"].as_str() == Some("ansible_check_mode") && t["ansible.builtin.debug"]["msg"].as_str().is_some_and(|m| m.contains("up to 30 min") && m.contains("wait_preview"))), "the dry run does not say the apply can wait 30 min");

            // The scan runs for real against a fake kubectl that accepts only the exact reads, so a wrong
            // namespace, column or flag prints nothing and the wait would end at once.
            let scan = render(ctx["runner_isolated_wait_scan"].as_str().unwrap(), &ctx);
            let ns_name = render("{{ runner_isolated_namespace }}", &ctx);
            let pods_args = format!("-n {ns_name} get pods --field-selector=status.phase!=Succeeded,status.phase!=Failed -o custom-columns=NAME:.metadata.name,PRIO:.spec.priorityClassName,CREATED:.metadata.creationTimestamp --no-headers");
            let er_args = format!("-n {ns_name} get ephemeralrunners -o custom-columns=NAME:.metadata.name,PRIO:.spec.spec.priorityClassName --no-headers");
            let ago = |hours: u32| -> String {
                let out = std::process::Command::new("date").args(["-u", "-d", &format!("-{hours} hours"), "+%Y-%m-%dT%H:%M:%SZ"]).output().unwrap();
                String::from_utf8(out.stdout).unwrap().trim().to_string()
            };
            let run_scan = |pods: &str, ers: &str, kubectl_fails: bool| -> (i32, String, String) {
                let fake = if kubectl_fails {
                    format!("kubectl() {{ case \"$*\" in \"{pods_args}\") return 1;; *) printf '%s' \"$ERS\";; esac; }}")
                } else {
                    format!("kubectl() {{ case \"$*\" in \"{pods_args}\") printf '%s' \"$PODS\";; \"{er_args}\") printf '%s' \"$ERS\";; *) echo \"unexpected: kubectl $*\" >&2; return 9;; esac; }}")
                };
                let out = std::process::Command::new("bash").arg("-c").arg(format!("{fake}\n{scan}")).env("PODS", pods).env("ERS", ers).output().unwrap();
                (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
            };
            let ends_wait = |rc: i32, stdout: &str| -> bool {
                let mut env = minijinja::Environment::new();
                env.set_undefined_behavior(minijinja::UndefinedBehavior::Strict);
                let v = minijinja::Value::from_serialize(serde_json::json!({"pods_without_low": {"rc": rc, "stdout": stdout}}));
                env.render_str(&format!("{{{{ {until} }}}}"), v).unwrap() == "True"
            };
            let (old, young) = (ago(7), ago(1));
            let ok_pods = format!("r-runner-a build-low {young}\nr-runner-a-workflow build-low {young}\n");
            let cases: Vec<(&str, String, &str, bool, bool)> = vec![
                ("everything on build-low", ok_pods.clone(), "r-a build-low\n", false, true),
                ("a runner pod without a priority", format!("{ok_pods}r-runner-b <none> {young}\n"), "", false, false),
                ("a job pod without a priority", format!("{ok_pods}r-runner-b-workflow <none> {young}\n"), "", false, false),
                ("a pod of another priority", format!("{ok_pods}r-runner-b cac-production {young}\n"), "", false, false),
                ("an EphemeralRunner on the old template", ok_pods.clone(), "r-a build-low\nr-b <none>\n", false, false),
                ("an old pod that is not a job pod", format!("{ok_pods}r-runner-b <none> {old}\n"), "", false, false),
                ("an orphan job pod past the timeout", format!("{ok_pods}r-runner-c-workflow <none> {old}\n"), "", false, true),
                ("the pods read failing while the EphemeralRunner read succeeds", String::new(), "", true, false),
            ];
            for (what, pods, ers, fails, ends) in cases {
                let (rc, stdout, stderr) = run_scan(&pods, ers, fails);
                assert_eq!(ends_wait(rc, &stdout), ends, "{label}: {what}: rc {rc}, stdout {stdout:?}, stderr {stderr:?}");
            }
            let (_, _, stderr) = run_scan(&format!("{ok_pods}r-runner-c-workflow <none> {old}\n"), "", false);
            assert!(stderr.contains("orphan r-runner-c-workflow"), "an orphan is left out of the wait without being reported: {stderr:?}");

            let verify_src = std::fs::read_to_string(root.join("playbooks/runner-isolated-verify.yml")).unwrap();
            let verify_play: Y = serde_yaml::from_str::<Y>(&verify_src).unwrap()[0].clone();
            let verify_lanes: Vec<String> =
                verify_play["vars"]["lanes"].as_sequence().unwrap().iter().map(|l| render(l.as_str().unwrap(), &ctx)).collect();
            assert_eq!(verify_lanes, ["demo", "demo-heavy"], "the verify does not look at every lane");
            let vt = ansible_tasks(&verify_src);
            let reg = |r: &str| vt.iter().find(|t| t["register"].as_str() == Some(r)).unwrap_or_else(|| panic!("verify has no task registering {r}"));
            for t in &vt {
                assert!(t.get("ignore_errors").is_none_or(|v| v.as_bool() != Some(true)), "a verify task ignores its errors");
                assert!(t.get("failed_when").is_none_or(|v| v.as_bool() != Some(false)), "a verify task can never fail");
                let cmd = t.get("ansible.builtin.shell").and_then(|s| s.get("cmd")).and_then(|c| c.as_str()).unwrap_or("");
                if cmd.contains("{{ item }}") {
                    assert_eq!(t["loop"].as_str(), Some("{{ lanes }}"), "a per-lane check does not loop over every lane: {}", t["name"].as_str().unwrap());
                }
            }
            for r in ["listener", "ars", "lane_spec", "perms"] {
                assert_eq!(reg(r)["loop"].as_str(), Some("{{ lanes }}"), "{r} does not loop over every lane");
            }
            for (name, expected_lane_spec) in &lane_values {
                assert!(verify_lanes.contains(name));
                assert_eq!(
                    norm(reg("lane_spec")["failed_when"].as_str().unwrap()),
                    format!("lane_spec.rc != 0 or lane_spec.stdout != '{expected_lane_spec}'"),
                    "the verify expects another priority or template path than {name} gets"
                );
            }
            assert_eq!(
                norm(reg("hook_template")["failed_when"].as_str().unwrap()),
                "hook_template.rc != 0 or 'priorityClassName: build-low' not in hook_template.stdout"
            );
            assert_eq!(
                norm(reg("shm_keep")["failed_when"].as_str().unwrap()),
                "shm_keep.rc != 0 or shm_keep.stdout_lines[0] != 'yes' or 'RemoveIPC=no' not in shm_keep.stdout_lines"
            );
            let shm_cmd = norm(reg("shm_keep")["ansible.builtin.shell"]["cmd"].as_str().unwrap());
            assert!(shm_cmd.contains("show-user {{ ops_user | default('infra_devops') }} -p Linger --value") && shm_cmd.ends_with("cat {{ runner_isolated_logind_dropin }}"), "{shm_cmd}");
            let net_cmd = reg("net")["ansible.builtin.shell"]["cmd"].as_str().unwrap();
            assert!(net_cmd.contains(r#"--overrides='{"spec":{"priorityClassName":"build-low"}}'"#), "the netcheck pod would be refused by only-build-low");
            assert_eq!(norm(reg("prio_check")["failed_when"].as_str().unwrap()), "'only-build-low' not in prio_check.stdout");
            assert!(reg("prio_check")["ansible.builtin.shell"]["cmd"].as_str().unwrap().contains("--dry-run=server"));
        }
    }

    // Los secretos de cac no pasan por GitHub: los pone el playbook
    // cac-secrets desde 1Password (la cuenta Familia no permite service
    // accounts, y así no hay token de larga vida en el repo). Roturas que
    // atrapa: una clave de cac-secret que el playbook no escribe; un secreto
    // que no sale de 1Password (sin `from`); los valores fuera de stdin o sin
    // no_log; un valor sin `to_json` (unas comillas o un `\n` rompen el YAML);
    // reiniciar cac-service aunque nada cambiara, o no reiniciarlo nunca.
    #[test]
    fn cac_secrets_come_from_1password_and_never_from_github() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let pb = m.playbooks.iter().find(|p| p.id == "cac-secrets").expect("sin playbook cac-secrets");
        assert_eq!((pb.risk.as_deref(), pb.verify.as_deref()), (Some(RISK_CHANGE), Some("cac-secrets-verify")));

        // Las claves que lee cac-service: las mismas que deploy.sh exige.
        let keys = [
            "DATABASE_URL", "JWT_SECRET_ACCESS", "JWT_SECRET_REFRESH",
            "REPORTS_MEDIA_BUCKET", "REPORTS_MEDIA_REGION", "REPORTS_MEDIA_ACCESS_KEY_ID", "REPORTS_MEDIA_SECRET_ACCESS_KEY",
            "BACKUPS_BUCKET", "BACKUPS_REGION", "BACKUPS_PREFIX", "BACKUPS_ACCESS_KEY_ID", "BACKUPS_SECRET_ACCESS_KEY",
            "EMAIL_REGION", "EMAIL_FROM", "EMAIL_CONFIGURATION_SET", "EMAIL_ACCESS_KEY_ID", "EMAIL_SECRET_ACCESS_KEY",
            "INGEST_KEY_SECRET", "REPORTS_KEK", "REPORT_TOKEN_SECRET", "LIVEKIT_URL", "LIVEKIT_API_KEY", "LIVEKIT_API_SECRET",
            "RECORDINGS_MUX_KEY", "GITHUB_APP_SLUG", "GITHUB_WEBHOOK_SECRET", "GITHUB_APP_ID", "GITHUB_APP_PRIVATE_KEY",
            "VAPID_PUBLIC_KEY", "VAPID_PRIVATE_KEY", "BASECAMP_CLIENT_ID", "BASECAMP_CLIENT_SECRET",
        ];
        let others = ["VALKEY_ADDR", "VALKEY_PASSWORD", "RECORDINGS_MUX_ACCESS_KEY_ID", "RECORDINGS_MUX_SECRET_ACCESS_KEY", "EGRESS_S3_ACCESS_KEY_ID", "EGRESS_S3_SECRET_ACCESS_KEY"];
        for k in keys.iter().chain(others.iter()) {
            let var = format!("cac_{}", k.to_lowercase());
            assert!(
                pb.vars.iter().any(|v| v.name == var && v.secret && v.from.as_deref() == Some(*k)),
                "cac-secrets no saca {var} de 1Password ({k})"
            );
        }

        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/cac_secrets/tasks/main.yml")).unwrap());
        let apply = tasks
            .iter()
            .find(|t| t.get("ansible.builtin.shell").and_then(|s| s.get("stdin")).is_some())
            .expect("los secretos no entran por stdin");
        assert_eq!(apply["no_log"].as_bool(), Some(true), "los secretos salen en el log");
        let stdin = apply["ansible.builtin.shell"]["stdin"].as_str().unwrap();
        for k in keys {
            let line = format!("\n  {k}: {{{{ cac_{} | to_json }}}}", k.to_lowercase());
            assert!(stdin.contains(&line), "cac-secret no escribe {k} (o sin to_json)");
        }
        // Egress: su configuración entera, con las direcciones del namespace
        // donde se despliega (en pixel-vps estaban fijas en `default`).
        assert!(stdin.contains("name: livekit-egress-secret") && stdin.contains("EGRESS_CONFIG_BODY: {{ cac_egress_config | to_json | to_json }}"), "cac-secrets no escribe la configuración de Egress");
        let cfg = std::fs::read_to_string(root.join("roles/cac_secrets/vars/main.yml")).unwrap();
        for addr in ["ws://livekit.{{ cac_namespace }}.svc", "livekit-redis.{{ cac_namespace }}.svc"] {
            assert!(cfg.contains(addr), "la configuración de Egress no usa el namespace de cac ({addr})");
        }
        let restart = tasks
            .iter()
            .find(|t| t.get("ansible.builtin.command").and_then(|c| c.as_str()).is_some_and(|c| c.contains("rollout restart")))
            .expect("cac-service no se reinicia al cambiar un secreto");
        let when = serde_yaml::to_string(&restart["when"]).unwrap();
        assert!(when.contains("cac_secrets is changed") && when.contains("cac_secrets_prune is changed"), "cac-service restart guard missing secret/prune checks: {when}");

        let prune = tasks
            .iter()
            .find(|t| t.get("ansible.builtin.command").and_then(|c| c.get("cmd")).and_then(|c| c.as_str()).is_some_and(|c| c.contains("patch secret cac-secret")))
            .expect("cac-secrets does not prune retired IMAGE_SERVICE_* keys from .data");
        let patch_cmd = prune["ansible.builtin.command"]["cmd"].as_str().unwrap();
        for retired in ["IMAGE_SERVICE_URL", "IMAGE_SERVICE_CERT_CN", "IMAGE_SERVICE_API_KEY"] {
            assert!(patch_cmd.contains(&format!("\"{retired}\":null")), "prune patch omits {retired}: {patch_cmd}");
        }
        let prune_when = serde_yaml::to_string(&prune["when"]).unwrap();
        assert!(prune_when.contains("not ansible_check_mode") && prune_when.contains("cac_retired_keys"), "prune task missing check-mode or presence guard: {prune_when}");
    }

    // En gstd la salida por IPv6 cortaba las capas grandes de GHCR a medias
    // (incidente 4b2b4ad0). Se rechaza desde ufw, sólo donde se pide. Roturas
    // que atrapa: encenderlo para todos los servidores; `deny` en vez de
    // `reject` (cada conexión esperaría su timeout antes de pasar a IPv4);
    // rechazar también la entrada o la salida IPv4; quitarle la guarda.
    #[test]
    fn ipv6_egress_is_rejected_only_where_asked() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let baseline = m.playbooks.iter().find(|p| p.id == "baseline").unwrap();
        let var = baseline.vars.iter().find(|v| v.name == "block_ipv6_egress").expect("baseline no declara block_ipv6_egress");
        assert_eq!(var.default, Some(serde_json::json!(false)), "se rechaza IPv6 en todos los servidores");

        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/baseline/tasks/main.yml")).unwrap());
        let rule = tasks
            .iter()
            .find(|t| t.get("community.general.ufw").and_then(|u| u.get("to_ip")).and_then(|v| v.as_str()) == Some("::/0"))
            .expect("no hay regla para la salida IPv6");
        let ufw = &rule["community.general.ufw"];
        assert_eq!(ufw["rule"].as_str(), Some("reject"), "con deny cada conexión espera su timeout antes de pasar a IPv4");
        assert_eq!(ufw["direction"].as_str(), Some("out"), "la regla no es de salida");
        assert!(rule["when"].as_str().is_some_and(|w| w.contains("block_ipv6_egress")), "la regla no depende de block_ipv6_egress");
    }

    // TURN y los puertos UDP de LiveKit son opcionales: un servidor sin voz
    // no abre nada. Y la verificación espera a TODOS los certificados, no
    // sólo al primero. Roturas que atrapa: el listener turn-tls sin su
    // guarda, en Passthrough (LiveKit espera TURN en claro), sin el
    // certificado de su zona o sin admitir TCPRoute; los puertos UDP sin su variable o por TCP;
    // un verify que sólo mira un certificado.
    #[test]
    fn turn_and_udp_are_opt_in_and_verify_waits_for_every_certificate() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let t = std::fs::read_to_string(root.join("roles/k8s_addons/templates/cluster.yaml.j2")).unwrap();
        let guard = t.find("{% if livekit_turn_host").expect("el listener turn-tls no es opcional");
        let turn = t.find("name: turn-tls").expect("sin listener turn-tls");
        let end = t[turn..].find("{% endif %}").map(|e| turn + e).expect("el listener turn-tls no cierra su guarda");
        // Envoy termina el TLS y pasa el TURN en claro: es lo que LiveKit
        // espera (`external_tls: true`). En Passthrough no conectaba nada.
        let listener = &t[turn..end];
        assert!(guard < turn && listener.contains("mode: Terminate"), "el TURN no termina el TLS en Envoy");
        assert!(!listener.contains("Passthrough"), "el TURN vuelve a Passthrough");
        assert!(listener.contains("certificateRefs") && listener.contains("turn.zone"), "el TURN no usa el certificado de su zona");
        assert!(listener.contains("kind: TCPRoute"), "el listener del TURN no admite el TCPRoute de LiveKit");
        let base = ansible_tasks(&std::fs::read_to_string(root.join("roles/base/tasks/main.yml")).unwrap());
        let udp = base
            .iter()
            .filter_map(|t| t.get("community.general.ufw").map(|u| (u, t)))
            .find(|(u, _)| u.get("proto").and_then(|p| p.as_str()) == Some("udp"))
            .expect("el firewall no abre UDP");
        assert!(serde_yaml::to_string(&udp.1["loop"]).unwrap().contains("firewall_udp_ports"), "los puertos UDP no salen de la config");
        let verify = ansible_tasks(&std::fs::read_to_string(root.join("playbooks/k8s-verify.yml")).unwrap());
        assert!(
            verify.iter().any(|t| t.get("ansible.builtin.command").and_then(|c| c.as_str()).is_some_and(|c| c.contains("wait certificate --all"))),
            "la verificación no espera a todos los certificados"
        );
    }

    // Helm no sube los CRD de un chart en un upgrade: gstd se quedó con los de
    // Gateway API v1.4.1 bajo Envoy Gateway v1.9.3, que no vigila TCPRoute, y
    // el TURN no se enganchaba sin ningún error (5-nov-2026). Roturas que
    // atrapa: quitar la aplicación de los CRD del chart, aplicarlos sin
    // `--server-side` (no caben en la anotación last-applied), no reiniciar
    // el controlador, una verificación que no los compara, o que su versión
    // de Envoy Gateway se separe de la de `k8s`.
    #[test]
    fn the_gateway_api_crds_follow_the_envoy_gateway_chart() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let addons = std::fs::read_to_string(root.join("roles/k8s_addons/tasks/main.yml")).unwrap();
        let tasks = ansible_tasks(&addons);
        let shell = |t: &serde_yaml::Value| {
            t.get("ansible.builtin.shell").map(|s| serde_yaml::to_string(s).unwrap()).unwrap_or_default()
        };
        let apply = tasks.iter().map(shell).find(|c| c.contains("helm show crds")
            && c.contains("kubectl apply")).expect("los CRD del chart no se aplican");
        assert!(apply.contains("--server-side"), "{apply}");
        assert!(tasks.iter().map(shell).any(|c| c.contains("rollout restart deploy/envoy-gateway")),
            "el controlador no se reinicia: sólo mira los tipos al arrancar");
        let verify = std::fs::read_to_string(root.join("playbooks/k8s-verify.yml")).unwrap();
        assert!(verify.contains("helm show crds") && verify.contains("bundle-version"), "la verificación no compara los CRD");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let version = |id: &str| m.playbooks.iter().find(|p| p.id == id).unwrap()
            .vars.iter().find(|v| v.name == "envoy_gateway_version").and_then(|v| v.default.clone());
        assert!(version("k8s").is_some());
        assert_eq!(version("k8s"), version("k8s-verify"), "k8s y su verificación hablan de otro Envoy Gateway");
    }

    // v2: sin inventario y sin referencias. Roturas que atrapa: aceptar un
    // op:// en el manifiesto; un default en un secreto; become_password_ref en
    // v2; un nombre de secreto en minúsculas.
    #[test]
    fn a_v2_manifest_names_secrets_and_never_references_them() {
        let ok = "version: 2\nplaybooks:\n  - {id: swarm, risk: read, file: s.yml, name: S, become: true, become_password_from: OPS_PASSWORD, vars: [{name: tok, secret: true, from: CF_TOKEN}, {name: img, default: 'traefik:v3.6'}]}\n";
        let m = parse_manifest(ok).unwrap();
        assert_eq!(m.playbooks[0].become_password_from.as_deref(), Some("OPS_PASSWORD"));
        assert_eq!(m.playbooks[0].vars[1].default, Some(serde_json::json!("traefik:v3.6")));
        for bad in [
            "version: 2\nplaybooks:\n  - {id: a, risk: read, file: a.yml, name: a, vars: [{name: t, secret: true, from: 'op://v/i/f'}]}\n",
            "version: 2\nplaybooks:\n  - {id: a, risk: read, file: a.yml, name: a, vars: [{name: t, secret: true, from: cf_token}]}\n",
            "version: 2\nplaybooks:\n  - {id: a, risk: read, file: a.yml, name: a, vars: [{name: t, secret: true, from: CF, default: x}]}\n",
            "version: 2\nplaybooks:\n  - {id: a, risk: read, file: a.yml, name: a, become: true, become_password_ref: 'op://v/i/f'}\n",
            "version: 2\nplaybooks:\n  - {id: a, risk: read, file: a.yml, name: a, become: true, become_password_from: 'op://v/i/f'}\n",
            "version: 1\nplaybooks:\n  - {id: a, file: a.yml, name: a}\n",
        ] {
            assert!(parse_manifest(bad).is_err(), "{bad}");
        }
    }

    fn host() -> HostSpec {
        HostSpec {
            name: "gstd".into(),
            address: "13.140.235.112".into(),
            port: 7337,
            user: "infra_devops".into(),
            groups: vec!["swarm".into()],
            vars: serde_json::json!({ "base_domain": "gstd.guz-studio.dev", "ssh_port": 7337 })
                .as_object()
                .unwrap()
                .clone(),
        }
    }

    // El inventario generado: un host con su conexión y sus variables, en el
    // grupo del playbook. Roturas que atrapa: perder el grupo; que la
    // conexión pise un `ansible_host` puesto a propósito en la config.
    #[test]
    fn the_generated_inventory_is_one_host_in_its_group() {
        let inv: serde_json::Value = serde_json::from_str(&inventory_json(&host(), &[])).unwrap();
        let h = &inv["all"]["hosts"]["gstd"];
        assert_eq!(h["ansible_host"], "13.140.235.112");
        assert_eq!(h["ansible_port"], 7337);
        assert_eq!(h["ansible_user"], "infra_devops");
        assert_eq!(h["base_domain"], "gstd.guz-studio.dev");
        assert!(inv["all"]["children"]["swarm"]["hosts"].get("gstd").is_some());

        let mut alias = host();
        alias.vars.insert("ansible_host".into(), serde_json::json!("gstd"));
        let inv: serde_json::Value = serde_json::from_str(&inventory_json(&alias, &[])).unwrap();
        assert_eq!(inv["all"]["hosts"]["gstd"]["ansible_host"], "gstd");
    }

    // Por IP, ssh sólo ofrece las llaves que el servidor autoriza; si no, el
    // agente de 1Password ofrece todas y el servidor corta (medido en gstd el
    // 31-oct-2026: «Too many authentication failures»). Roturas que atrapa: no
    // poner IdentitiesOnly; aceptar como llave algo que no es una pública; que
    // la config no pueda poner sus propios argumentos de ssh.
    #[test]
    fn ssh_offers_only_the_keys_the_server_authorizes() {
        let mut h = host();
        h.vars.insert(
            AUTHORIZED_KEYS_VAR.into(),
            serde_json::json!(["ssh-ed25519 AAAA jose", "  ecdsa-sha2-nistp256 BBBB otra ", "-oProxyCommand=sh", 3]),
        );
        assert_eq!(authorized_keys(&h), vec!["ssh-ed25519 AAAA jose", "ecdsa-sha2-nistp256 BBBB otra"]);
        let files = [PathBuf::from("/tmp/a.pub"), PathBuf::from("/tmp/b.pub")];
        let inv: serde_json::Value = serde_json::from_str(&inventory_json(&h, &files)).unwrap();
        assert_eq!(
            inv["all"]["hosts"]["gstd"]["ansible_ssh_extra_args"],
            "-o IdentitiesOnly=yes -o IdentityFile=/tmp/a.pub -o IdentityFile=/tmp/b.pub"
        );
        h.vars.insert("ansible_ssh_extra_args".into(), serde_json::json!("-o IdentityAgent=none"));
        let inv: serde_json::Value = serde_json::from_str(&inventory_json(&h, &files)).unwrap();
        assert_eq!(inv["all"]["hosts"]["gstd"]["ansible_ssh_extra_args"], "-o IdentityAgent=none");
        let none: serde_json::Value = serde_json::from_str(&inventory_json(&host(), &[])).unwrap();
        assert!(none["all"]["hosts"]["gstd"].get("ansible_ssh_extra_args").is_none());
    }

    // Un host de cac no puede colar una opción de ssh, ni un secreto como
    // variable, ni venir junto con el inventario del repo.
    #[test]
    fn a_host_from_cac_is_checked_before_it_reaches_ssh() {
        let with = |f: &dyn Fn(&mut HostSpec)| {
            let mut s = spec();
            s.inventory = String::new();
            let mut h = host();
            f(&mut h);
            s.host = Some(h);
            validate(&s)
        };
        assert!(with(&|_| {}).is_ok());
        assert!(with(&|h| h.address = "-oProxyCommand=sh".into()).is_err());
        // Sólo caracteres de dirección, pero leído por ssh como una opción.
        assert!(with(&|h| h.address = "-p2222".into()).is_err());
        assert!(with(&|h| h.address = "1.2.3.4 -p 2".into()).is_err());
        assert!(with(&|h| h.user = "-l".into()).is_err());
        assert!(with(&|h| h.port = 0).is_err());
        assert!(with(&|h| h.groups = vec!["a b".into()]).is_err());
        assert!(with(&|h| { h.vars.insert("ansible_become_password".into(), serde_json::json!("x")); }).is_err());
        let mut both = spec();
        both.host = Some(host());
        assert!(validate(&both).is_err(), "inventario del repo y host de cac a la vez");
        let mut neither = spec();
        neither.inventory = String::new();
        assert!(validate(&neither).is_err());
    }

    fn v2() -> Manifest {
        parse_manifest(
            r#"
version: 2
venv: .venv
playbooks:
  - id: swarm
    file: playbooks/swarm-site.yml
    name: Swarm
    hosts: swarm
    risk: change
    verify: swarm-verify
    rollback: manual
    become: true
    become_password_from: OPS_PASSWORD
    vars:
      - { name: traefik_image, default: "traefik:v3.6" }
      - { name: base_domain, required: true }
      - { name: cloudflare_dns_token, secret: true, from: CLOUDFLARE_DNS_TOKEN }
  - { id: swarm-verify, file: playbooks/swarm-verify.yml, name: Verificar, hosts: swarm, risk: read }
"#,
        )
        .unwrap()
    }

    // Cada playbook v2 declara su riesgo; lo que cambia o destruye nombra un
    // verify de lectura de este manifiesto y un rollback (otro playbook, o
    // `manual`). Roturas que atrapa: aceptar un riesgo inventado o ausente,
    // un change sin verify o sin rollback, un verify que no es de lectura o
    // que no existe, y un rollback que no existe.
    #[test]
    fn every_v2_playbook_declares_its_risk() {
        let pb = |extra: &str| {
            format!(
                "version: 2\nplaybooks:\n  - {{id: v, file: v.yml, name: v, risk: read}}\n  - {{id: w, file: w.yml, name: w, risk: change, verify: v, rollback: manual}}\n  - {{id: a, file: a.yml, name: a{extra}}}\n"
            )
        };
        for ok in [", risk: read", ", risk: change, verify: v, rollback: manual", ", risk: destructive, verify: v, rollback: w"] {
            assert!(parse_manifest(&pb(ok)).is_ok(), "{ok}: {:?}", parse_manifest(&pb(ok)).err());
        }
        for bad in [
            "",
            ", risk: low",
            ", risk: change, rollback: manual",
            ", risk: change, verify: v",
            ", risk: change, verify: w, rollback: manual",
            ", risk: change, verify: nadie, rollback: manual",
            ", risk: destructive, verify: v, rollback: nadie",
        ] {
            assert!(parse_manifest(&pb(bad)).is_err(), "aceptó `{bad}`");
        }
        // Un manifiesto v1 sigue sin riesgos: es el de un repo de fuera, y
        // un agente no puede pedir nada con él.
        assert!(parse_manifest("version: 1\ninventory: i.ini\nplaybooks:\n  - {id: a, file: a.yml, name: a}\n").is_ok());
    }

    // El ensayo es el mismo comando con `--check --diff`, y sin ellos no se
    // ensaya. Rotura que atrapa: olvidar uno de los dos.
    #[test]
    fn a_dry_run_is_check_and_diff() {
        let mut s = spec();
        assert!(!build_args(&s, Path::new("/tmp/v.json"), None).iter().any(|a| a == "--check" || a == "--diff"));
        s.check = true;
        let args = build_args(&s, Path::new("/tmp/v.json"), None);
        assert!(args.contains(&"--check".to_string()) && args.contains(&"--diff".to_string()), "{args:?}");
    }

    /// La app ensaya con el mismo comando con el que aplica: lo que decide si
    /// es ensayo es el parámetro, y sin él no es ensayo. Si el comando
    /// ignorara el parámetro, «Ensayar» aplicaría de verdad.
    #[test]
    fn the_app_rehearses_through_the_check_parameter() {
        let src = include_str!("ansible.rs");
        let body = src.split("pub fn ansible_run_with_config(").nth(1).and_then(|r| r.split("\n}\n").next()).unwrap();
        assert!(body.contains("spec.check = check.unwrap_or(false);"), "el ensayo de la app no llega a Rust");
    }

    fn effective() -> serde_json::Value {
        serde_json::json!({
            "configSeq": 4,
            "vars": { "base_domain": "gstd.guz-studio.dev", "traefik_image": "traefik:v3.7", "acme_email": "j@x" },
            "opRefs": {
                "OPS_PASSWORD": "op://Employee/gstd infra_devops/password",
                "CLOUDFLARE_DNS_TOKEN": "op://Employee/cf/credential"
            },
            "connection": { "name": "gstd (pruebas)", "host": "13.140.235.112", "sshPort": 7337, "sshUser": "infra_devops" }
        })
    }

    // La receta única: defaults del manifiesto con la config encima, secretos
    // por su referencia, sudo con la suya, y el host en el grupo del playbook.
    // Roturas que atrapa: los defaults encima de la config; un secreto que no
    // se tacharía; perder la contraseña de sudo; un nombre de servidor con
    // espacios llegando tal cual al inventario.
    #[test]
    fn a_run_is_planned_from_the_servers_config() {
        let (spec, gaps) = plan_run("/p", &v2(), "swarm", &effective()).unwrap();
        assert_eq!(gaps, PlanGaps::default());
        let h = spec.host.as_ref().unwrap();
        assert_eq!((h.name.as_str(), h.port, h.groups.clone()), ("gstd--pruebas", 7337, vec!["swarm".to_string()]));
        assert_eq!(h.vars["traefik_image"], "traefik:v3.7", "el default pisó a la config");
        assert_eq!(h.vars["acme_email"], "j@x");
        assert!(spec.inventory.is_empty());
        assert_eq!(spec.vars.len(), 1);
        assert_eq!(spec.vars[0].from.as_deref(), Some("op://Employee/cf/credential"));
        assert!(spec.vars[0].secret);
        assert_eq!(spec.become_password_ref.as_deref(), Some("op://Employee/gstd infra_devops/password"));
        assert!(validate(&spec).is_ok());
        assert!(!spec.var_names().iter().any(|n| n.contains("op://")));

        // Sin el token ni el dominio: se dice qué falta, y no se corre.
        let mut e = effective();
        e["opRefs"].as_object_mut().unwrap().remove("CLOUDFLARE_DNS_TOKEN");
        e["opRefs"].as_object_mut().unwrap().remove("OPS_PASSWORD");
        e["vars"].as_object_mut().unwrap().remove("base_domain");
        let (_, gaps) = plan_run("/p", &v2(), "swarm", &e).unwrap();
        assert_eq!(gaps.vars, vec!["base_domain"]);
        assert_eq!(gaps.secrets, vec!["CLOUDFLARE_DNS_TOKEN", "OPS_PASSWORD"]);
        assert!(gaps.check().is_err());
        assert!(plan_run("/p", &v2(), "nada", &effective()).is_err());
    }

    // Una lista declarada (`type: list`) que no trae default: las llaves SSH.
    // Roturas que atrapa: aceptar otro tipo, o un default que no es lista; y
    // dejar pasar una sola llave pegada como texto, que el `join('\n')` del
    // rol partiría letra a letra en el authorized_keys.
    #[test]
    fn a_list_written_as_text_becomes_a_list() {
        let m = parse_manifest(
            "version: 2\nplaybooks:\n  - {id: b, risk: read, file: b.yml, name: B, vars: [{name: keys, type: list, required: true}, {name: ports, default: [80]}]}\n",
        )
        .unwrap();
        assert_eq!(m.playbooks[0].vars[0].kind.as_deref(), Some("list"));
        for bad in [
            "version: 2\nplaybooks:\n  - {id: b, risk: read, file: b.yml, name: B, vars: [{name: k, type: lista}]}\n",
            "version: 2\nplaybooks:\n  - {id: b, risk: read, file: b.yml, name: B, vars: [{name: k, type: list, default: x}]}\n",
        ] {
            assert!(parse_manifest(bad).is_err(), "{bad}");
        }
        let plan = |keys: serde_json::Value| {
            let e = serde_json::json!({ "vars": { "keys": keys }, "connection": { "name": "s", "host": "h", "sshPort": 22, "sshUser": "u" } });
            plan_run("/p", &m, "b", &e).unwrap().0.host.unwrap().vars["keys"].clone()
        };
        assert_eq!(plan(serde_json::json!("ssh-ed25519 AAA a@b")), serde_json::json!(["ssh-ed25519 AAA a@b"]));
        assert_eq!(plan(serde_json::json!("ssh-ed25519 A\n\n ssh-rsa B \n")), serde_json::json!(["ssh-ed25519 A", "ssh-rsa B"]));
        assert_eq!(plan(serde_json::json!(["x", "y"])), serde_json::json!(["x", "y"]));
    }

    // Correr de verdad con un inventario generado: Ansible lo recibe por
    // `-i`, es 0600 y no sobrevive a la ejecución.
    #[cfg(unix)]
    #[test]
    fn a_generated_inventory_is_private_and_does_not_outlive_the_run() {
        use std::os::unix::fs::PermissionsExt;
        let inv = VarsFile::write(&inventory_json(&host(), &[])).unwrap();
        let vars = VarsFile::write(&vars_json(&[], None)).unwrap();
        let path = inv.0.clone();
        let mut s = spec();
        s.inventory = String::new();
        s.host = Some(host());
        let args = build_args(&s, &vars.0, Some(&inv.0));
        assert_eq!(args[1], "-i");
        assert_eq!(args[2], path.display().to_string());
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        drop(inv);
        assert!(!path.exists(), "el inventario generado sobrevivió");
    }

    // `--list` trae las variables de cada host; de ahí sólo salen nombres.
    #[test]
    fn the_inventory_returns_names_not_variables() {
        let hosts = parse_inventory(
            r#"{"_meta":{"hostvars":{"tds-rh":{"ansible_host":"tds","ansible_become_pass":"secreto"}}},
               "all":{"children":["tds","ungrouped"]},"tds":{"hosts":["tds-rh"]}}"#,
        )
        .unwrap();
        assert_eq!(
            hosts,
            vec![InventoryHost {
                name: "tds-rh".into(),
                groups: vec!["tds".into()],
                ansible_host: Some("tds".into())
            }]
        );
        assert!(!serde_json::to_string(&hosts).unwrap().contains("secreto"));
    }

    // Dentro de una AppImage, nada que apunte a la imagen llega a Ansible: con
    // su PYTHONHOME, el Python del venv no arranca.
    #[test]
    fn the_appimage_environment_does_not_reach_ansible() {
        let env: Vec<(String, String)> = [
            ("APPDIR", "/tmp/.mount_cac.Ab12/"),
            ("PYTHONHOME", "/tmp/.mount_cac.Ab12/usr/"),
            ("PYTHONPATH", "/tmp/.mount_cac.Ab12/usr/share/pyshared/"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_cac.Ab12/usr/lib/:/usr/lib"),
            ("PERLLIB", "/tmp/.mount_cac.Ab12/usr/share/perl5/"),
            ("PYTHONDONTWRITEBYTECODE", "1"),
            ("PATH", "/tmp/.mount_cac.Ab12/usr/bin:/usr/local/bin:/usr/bin"),
            ("HOME", "/home/rv"),
            ("SSH_AUTH_SOCK", "/home/rv/.1password/agent.sock"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let (mut remove, path) = appimage_cleanup(&env);
        remove.sort();
        assert_eq!(
            remove,
            vec!["APPDIR", "LD_LIBRARY_PATH", "PERLLIB", "PYTHONDONTWRITEBYTECODE", "PYTHONHOME", "PYTHONPATH"]
        );
        assert_eq!(path.as_deref(), Some("/usr/local/bin:/usr/bin"));

        // Fuera de una AppImage no se toca nada.
        let plain: Vec<(String, String)> = vec![("PYTHONHOME".into(), "/opt/py".into()), ("PATH".into(), "/usr/bin".into())];
        assert_eq!(appimage_cleanup(&plain), (vec![], None));
    }

    // Correr de verdad: la salida llega por líneas, tachada, y el fichero de
    // variables no sobrevive a la ejecución.
    #[cfg(unix)]
    #[test]
    fn a_real_run_streams_redacts_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!("cac-ansible-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(".venv/bin")).unwrap();
        // Un `ansible-playbook` falso que enseña lo que recibe y sale con 3.
        let fake = dir.join(".venv/bin/ansible-playbook");
        std::fs::write(&fake, "#!/bin/sh\necho \"args $*\"\nf=$(echo \"$*\" | sed 's/.*@//')\ncat \"$f\"; echo\necho err >&2\nexit 3\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut s = spec();
        s.project_dir = dir.to_string_lossy().into_owned();
        s.become_password = Some("sudo-secreto".into());
        let vars = VarsFile::write(&vars_json(&[], s.become_password.as_deref())).unwrap();
        let path = vars.0.clone();
        let out = Command::new(&fake)
            .args(build_args(&s, &vars.0, None))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(3));
        assert!(
            redact(&text, &["sudo-secreto".into()]).contains("\"ansible_become_password\":\"***\"")
        );
        #[cfg(unix)]
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        drop(vars);
        assert!(!path.exists(), "el fichero de variables sobrevivió");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Los documentos de un manifiesto de k8s hecho con Jinja: cada `{{ … }}`
    /// pasa a ser `x` para que se pueda leer como YAML.
    fn k8s_docs(template: &str) -> Vec<serde_yaml::Value> {
        let mut text = String::new();
        let mut rest = template;
        while let Some(start) = rest.find("{{") {
            text.push_str(&rest[..start]);
            let end = rest[start..].find("}}").expect("un {{ sin cerrar") + start + 2;
            text.push('x');
            rest = &rest[end..];
        }
        text.push_str(rest);
        serde_yaml::Deserializer::from_str(&text)
            .map(|d| serde_yaml::Value::deserialize(d).unwrap())
            .filter(|v| !v.is_null())
            .collect()
    }

    fn k8s_doc<'a>(docs: &'a [serde_yaml::Value], kind: &str, name: &str) -> &'a serde_yaml::Value {
        docs.iter()
            .find(|d| d["kind"].as_str() == Some(kind) && d["metadata"]["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("no hay {kind}/{name}"))
    }

    // La caja de compilación llenó el disco de gstd con `target/` (272 GB en un
    // PVC de `local-path`, que no pone tope) y el kubelet desalojó cac-service
    // (28-nov-2026, command-and-control-580). Su volumen es ahora un fichero de
    // tamaño fijo, reservado entero y montado en el nodo. Roturas que atrapa:
    // volver a `local-path`; un PV que apunta al montaje mismo y no a una
    // carpeta de dentro (si no se monta, escribiría sin tope en el disco del
    // nodo); no reservar el fichero entero; un mkfs sin mirar antes si ya hay
    // sistema de ficheros (borraría la caché en cada pasada); reservar sin
    // comprobar que al nodo le queda margen; un montaje que no es un loop o
    // sin el último acceso exacto que usa la purga; una verificación que no lo
    // mira.
    #[test]
    fn the_build_box_cache_has_a_real_cap_on_the_node() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let role = root.join("roles/build_box");
        let docs = k8s_docs(&std::fs::read_to_string(role.join("templates/build-box.yaml.j2")).unwrap());
        let box_ = k8s_doc(&docs, "StatefulSet", "rust-box");
        let claim = &box_["spec"]["volumeClaimTemplates"][0]["spec"];
        assert_eq!(claim["storageClassName"].as_str(), Some("rust-box"), "la caja vuelve a un volumen sin tope");
        assert_eq!(claim["volumeName"].as_str(), Some("rust-box-work"));
        let pv = k8s_doc(&docs, "PersistentVolume", "rust-box-work");
        assert_eq!(pv["spec"]["storageClassName"].as_str(), Some("rust-box"));
        assert_eq!(pv["spec"]["claimRef"]["name"].as_str(), Some("work-rust-box-0"), "el volumen no está reservado para la caja");
        assert_eq!(k8s_doc(&docs, "StorageClass", "rust-box")["provisioner"].as_str(), Some("kubernetes.io/no-provisioner"));
        let vars: serde_yaml::Value = serde_yaml::from_str(&std::fs::read_to_string(role.join("vars/main.yml")).unwrap()).unwrap();
        let dir = vars["build_box_volume_dir"].as_str().unwrap();
        assert!(
            pv["spec"]["local"]["path"].as_str().unwrap().ends_with("/mnt/work"),
            "el PV tiene que ser una carpeta DENTRO del montaje, que no existe si no se monta"
        );

        let text = std::fs::read_to_string(role.join("tasks/main.yml")).unwrap();
        let tasks = ansible_tasks(&text);
        let cmd = |t: &serde_yaml::Value| {
            ["ansible.builtin.command", "ansible.builtin.shell"]
                .iter()
                .filter_map(|m| t.get(*m))
                .map(|c| c.get("cmd").unwrap_or(c).as_str().unwrap_or_default().to_string())
                .next()
                .unwrap_or_default()
        };
        let pos = |needle: &str| tasks.iter().position(|t| cmd(t).contains(needle)).unwrap_or_else(|| panic!("ninguna tarea corre «{needle}»"));
        let room = tasks
            .iter()
            .position(|t| {
                t.get("ansible.builtin.assert").and_then(|a| a["that"].as_str()).is_some_and(|that| {
                    ["avail", "want", ">=", "build_box_host_free_percent"].iter().all(|w| that.contains(w))
                })
            })
            .expect("nadie comprueba que, tras reservar, al nodo le quede su margen libre");
        let alloc = pos("fallocate -l");
        assert!(room < alloc, "el margen se comprueba después de reservar");
        let mkfs = cmd(&tasks[pos("mkfs.ext4")]);
        assert!(mkfs.find("blkid").is_some_and(|b| b < mkfs.find("mkfs.ext4").unwrap()), "mkfs sin mirar si ya hay sistema de ficheros");
        let unit = tasks
            .iter()
            .find_map(|t| t.get("ansible.builtin.copy").and_then(|c| c["content"].as_str()).filter(|c| c.contains("[Mount]")))
            .expect("no hay unidad de montaje");
        assert!(unit.contains("Where={{ build_box_volume_dir }}/mnt"), "{unit}");
        let options = unit.lines().find(|l| l.starts_with("Options=")).unwrap();
        assert!(options.contains("loop") && options.contains("strictatime"), "{options}");
        let workdir = tasks
            .iter()
            .position(|t| t.get("ansible.builtin.file").and_then(|f| f["path"].as_str()).is_some_and(|p| p.ends_with("/mnt/work")))
            .expect("nadie crea la carpeta de la caja dentro del volumen");
        assert!(pos("mountpoint -q") < workdir, "la carpeta se crearía en el disco del nodo si no está montado");
        assert_eq!(
            vars["build_box_mount_unit"].as_str().unwrap(),
            format!("{}.mount", format!("{dir}/mnt").trim_start_matches('/').replace('/', "-")),
            "el nombre de la unidad no es su ruta escapada: systemd no la arranca"
        );

        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let pb = m.playbooks.iter().find(|p| p.id == "build-box").unwrap();
        assert!(pb.vars.iter().any(|v| v.name == "build_box_host_free_percent" && v.default.is_some()));
        let verify = std::fs::read_to_string(root.join("playbooks/build-box-verify.yml")).unwrap();
        assert!(verify.contains("mountpoint -q") && verify.contains("rust-box-work"), "la verificación no mira el volumen");
    }

    // No development cache may land on an uncapped volume or node ephemeral disk on gstd:
    // Go, Bun, npm, and XDG caches must stay inside /work, disposable Postgres must run in RAM-backed /dev/shm,
    // and toolchain versions must match backend.yml and app.yml (command-and-control-532).
    #[test]
    fn the_build_box_provisions_go_bun_postgres_with_bounded_caches() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let dockerfile = std::fs::read_to_string(root.join("infra/build-box/Dockerfile")).unwrap();
        assert!(!dockerfile.contains("http://apt.postgresql.org"), "pgdg repo must use HTTPS");
        for needle in [
            "node_24.x",
            "nodejs",
            "https://apt.postgresql.org/pub/repos/apt",
            "postgresql-18",
            "postgresql-18-pgvector",
            "(pg_dropcluster 18 main || true)",
            "go.dev/dl/go",
            "bun.sh/install",
            "/usr/local/bin/with-ephemeral-postgres",
            "node --version",
            "go version",
            "bun --version",
            "postgres --version",
            "/usr/share/postgresql/18/extension/vector.control",
        ] {
            assert!(dockerfile.contains(needle), "infra/build-box/Dockerfile is missing {needle}");
        }

        let helper = std::fs::read_to_string(root.join("infra/build-box/with-ephemeral-postgres.sh")).unwrap();
        for needle in [
            "--locale=C --encoding=UTF8",
            "fsync=off",
            "synchronous_commit=off",
            "unix_socket_directories",
            "trap cleanup EXIT",
            "CAC_WORKTREE",
            "reap_stale_clusters",
            "/dev/shm",
        ] {
            assert!(helper.contains(needle), "with-ephemeral-postgres.sh is missing {needle}");
        }

        let docs = k8s_docs(&std::fs::read_to_string(root.join("infra/ansible/roles/build_box/templates/build-box.yaml.j2")).unwrap());
        let box_ = k8s_doc(&docs, "StatefulSet", "rust-box");
        let pod = &box_["spec"]["template"]["spec"];
        assert_eq!(pod["priorityClassName"].as_str(), Some("build-low"));

        let dshm = pod["volumes"]
            .as_sequence()
            .unwrap()
            .iter()
            .find(|v| v["name"].as_str() == Some("dshm"))
            .expect("missing dshm volume for disposable Postgres");
        assert_eq!(dshm["emptyDir"]["medium"].as_str(), Some("Memory"));
        assert!(!dshm["emptyDir"]["sizeLimit"].is_null(), "dshm must have a sizeLimit");

        let container = &pod["containers"][0];
        let mounts = container["volumeMounts"].as_sequence().unwrap();
        assert!(mounts.iter().any(|m| m["name"].as_str() == Some("dshm") && m["mountPath"].as_str() == Some("/dev/shm")));

        let env = container["env"].as_sequence().unwrap();
        for var in [
            "HOME",
            "CARGO_HOME",
            "CARGO_TARGET_DIR",
            "TMPDIR",
            "GOCACHE",
            "GOMODCACHE",
            "GOPATH",
            "BUN_INSTALL_CACHE_DIR",
            "npm_config_cache",
            "XDG_CACHE_HOME",
        ] {
            let val = env
                .iter()
                .find(|e| e["name"].as_str() == Some(var))
                .and_then(|e| e["value"].as_str())
                .unwrap_or_else(|| panic!("build-box container missing env {var}"));
            assert!(val.starts_with("/work/"), "{var}={val} must stay inside the capped /work volume");
        }
    }

    // Con el disco del nodo lleno, el kubelet desaloja antes a quien gasta más
    // disco efímero del que pidió y después por prioridad; el 28-nov-2026 se
    // llevó cac-service por delante de la caja (command-and-control-580). El
    // Postgres lleva la misma prioridad que cac-service, y la declara él
    // también para no depender de que alguien la aplicara antes. Roturas que
    // atrapa: un Postgres sin prioridad o sin disco efímero pedido; una
    // PriorityClass que en el Postgres y en backend/k8s dicen cosas distintas;
    // una caja que no queda por debajo de producción.
    #[test]
    fn production_outranks_the_build_box_when_the_disk_fills() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let cnpg = k8s_docs(&std::fs::read_to_string(root.join("infra/ansible/roles/cnpg/templates/cnpg.yaml.j2")).unwrap());
        let backend = k8s_docs(&std::fs::read_to_string(root.join("backend/k8s/0-priority-cluster.yaml")).unwrap());
        let ours = k8s_doc(&backend, "PriorityClass", "cac-production");
        let theirs = k8s_doc(&cnpg, "PriorityClass", "cac-production");
        assert_eq!(ours["value"], theirs["value"], "la prioridad de producción vale distinto en el Postgres y en cac-service");
        let cluster = &k8s_doc(&cnpg, "Cluster", "postgres")["spec"];
        assert_eq!(cluster["priorityClassName"].as_str(), Some("cac-production"), "el Postgres no tiene la prioridad de producción");
        assert!(!cluster["resources"]["requests"]["ephemeral-storage"].is_null(), "el Postgres no pide disco efímero");
        assert!(cluster["resources"]["limits"]["ephemeral-storage"].is_null(), "un tope de disco efímero desalojaría al Postgres");

        let build = k8s_docs(&std::fs::read_to_string(root.join("infra/ansible/roles/build_box/templates/build-box.yaml.j2")).unwrap());
        let low = k8s_doc(&build, "PriorityClass", "build-low")["value"].as_i64().unwrap();
        assert!(low < ours["value"].as_i64().unwrap() && low < 0, "la caja no queda por debajo de producción");
    }

    // El 28-nov-2026 el disco de gstd se llenó sin que nadie se enterara hasta
    // que cac se cayó (command-and-control-580). Roturas que atrapa: un
    // umbral por encima del desalojo del kubelet (el aviso llegaría con cac
    // caído); el token sin nombre de secreto o escrito en un fichero legible
    // o en el registro; un timer que no se habilita; una verificación que
    // avisa de verdad en vez de sólo comprobar.
    #[test]
    fn a_full_disk_is_told_in_cac_before_the_kubelet_evicts() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let pb = m.playbooks.iter().find(|p| p.id == "disk-alert").expect("no hay playbook disk-alert");
        assert_eq!(pb.verify.as_deref(), Some("disk-alert-verify"));
        let percent = pb.vars.iter().find(|v| v.name == "disk_alert_percent").and_then(|v| v.default.clone()).unwrap();
        assert!(percent.as_u64().unwrap() < 85, "el aviso llega después de que el kubelet empiece a desalojar");
        let token = pb.vars.iter().find(|v| v.name == "disk_alert_token").unwrap();
        assert!(token.secret && token.from.as_deref() == Some("CAC_NOTIFY_TOKEN"));

        let tasks = ansible_tasks(&std::fs::read_to_string(root.join("roles/disk_alert/tasks/main.yml")).unwrap());
        let env = tasks
            .iter()
            .find(|t| t.get("ansible.builtin.copy").is_some_and(|c| c["content"].as_str().is_some_and(|x| x.contains("disk_alert_token"))))
            .expect("el token no llega al servidor");
        assert_eq!(env["ansible.builtin.copy"]["mode"].as_str(), Some("0600"));
        assert_eq!(env["no_log"].as_bool(), Some(true), "el token saldría en el registro de Ansible");
        let timer = tasks
            .iter()
            .find(|t| t.get("ansible.builtin.systemd").is_some_and(|s| s["name"].as_str() == Some("cac-disk-alert.timer")))
            .expect("el timer no se arranca");
        assert_eq!(timer["ansible.builtin.systemd"]["enabled"].as_bool(), Some(true), "tras reiniciar no miraría nadie");
        let script = std::fs::read_to_string(root.join("roles/disk_alert/files/disk_alert.py")).unwrap();
        assert!(script.contains("/api/v1/notifications/self"));
        assert!(script.contains("\"dryRun\""), "--check no le pregunta a cac por el aviso, sólo por el token");
        // Con varias organizaciones y sin `disk_alert_org_id` el aviso de verdad
        // da 409: aplicar y verificar tienen que fallar ahí, no salir en verde.
        let applies = tasks
            .iter()
            .find(|t| t.get("ansible.builtin.shell").is_some_and(|s| s["cmd"].as_str().is_some_and(|c| c.contains("disk_alert.py --check"))))
            .expect("aplicar no comprueba que el aviso se pueda mandar");
        assert!(applies["failed_when"].as_str().is_some_and(|f| f.contains("aviso: se puede mandar")));
        let verify = std::fs::read_to_string(root.join("playbooks/disk-alert-verify.yml")).unwrap();
        assert!(verify.contains("disk_alert.py --check"), "la verificación avisaría de verdad");
        assert!(verify.contains("'aviso: se puede mandar' not in check.stdout"), "la verificación sólo mira el token");
    }

    fn foundry_tasks(file: &str) -> Vec<serde_yaml::Value> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible/roles/foundry/tasks");
        ansible_tasks(&std::fs::read_to_string(root.join(file)).unwrap())
    }

    fn copy_content<'a>(tasks: &'a [serde_yaml::Value], dest_contains: &str) -> &'a str {
        tasks
            .iter()
            .filter_map(|t| t.get("ansible.builtin.copy"))
            .find(|c| c["dest"].as_str().is_some_and(|d| d.contains(dest_contains)))
            .and_then(|c| c["content"].as_str())
            .unwrap_or_else(|| panic!("no file is written to {dest_contains}"))
    }

    fn gib(size: &str) -> f64 {
        size.strip_suffix('G').and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{size} is not in G"))
    }

    fn task_named<'a>(tasks: &'a [serde_yaml::Value], name: &str) -> &'a serde_yaml::Value {
        tasks.iter().find(|t| t["name"].as_str() == Some(name)).unwrap_or_else(|| panic!("no task named `{name}`"))
    }

    fn task_keys(t: &serde_yaml::Value) -> Vec<String> {
        let mut keys: Vec<String> = t.as_mapping().unwrap().keys().filter_map(|k| k.as_str().map(String::from)).collect();
        keys.sort();
        keys
    }

    fn that_of(t: &serde_yaml::Value) -> Vec<String> {
        t["ansible.builtin.assert"]["that"].as_sequence().expect("not an assert").iter().map(|c| c.as_str().unwrap().to_string()).collect()
    }

    fn body_lines(content: &str) -> Vec<&str> {
        content.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
    }

    fn task_position(tasks: &[serde_yaml::Value], name: &str) -> usize {
        tasks.iter().position(|t| t["name"].as_str() == Some(name)).unwrap_or_else(|| panic!("no task named `{name}`"))
    }

    // On 03-12 eight reviewers with Playwright and Supabase ran José's laptop
    // out of memory and it froze until rebooted. On sf the foundry total sits on
    // user.slice, capped below the host's 23.5 GiB, each person on their
    // user-UID.slice, and systemd-oomd kills the worst session under sustained
    // pressure, with zram as the cushion before that. The managers must stay
    // in user-UID.slice: systemd reads the owning uid from that name, and under
    // a custom foundry.slice rootless runc took itself for root and no container
    // started (sf, 03-12). Files are compared line by line, so an added or
    // altered line fails; the per-person tasks must run for every user that
    // exists (exact `when`); logins must go through systemd-run and the verify
    // must read the login's cgroup.
    #[test]
    fn foundry_sessions_are_capped_and_pressure_kills_a_session_not_the_host() {
        let users = foundry_tasks("users.yml");
        assert_eq!(
            body_lines(copy_content(&users, "/etc/systemd/system/user.slice.d/")),
            [
                "[Slice]",
                "MemoryAccounting=yes",
                "MemoryHigh={{ foundry_memory_high }}",
                "MemoryMax={{ foundry_memory_max }}",
                "MemorySwapMax={{ foundry_swap_max }}",
                "CPUWeight={{ foundry_cpu_weight }}",
                "CPUQuota={{ foundry_cpu_quota }}",
                "TasksMax={{ foundry_tasks_max }}",
                "ManagedOOMMemoryPressure=kill",
                "ManagedOOMMemoryPressureLimit={{ foundry_oomd_pressure_limit }}",
                "ManagedOOMSwap=kill",
            ]
        );
        assert_eq!(body_lines(copy_content(&users, "/etc/systemd/system/system.slice.d/")), ["[Slice]", "MemoryLow={{ foundry_system_memory_low }}"]);
        assert_eq!(body_lines(copy_content(&users, "50-{{ foundry_prefix }}-ops.conf")), ["[Slice]", "ManagedOOMPreference=omit"]);
        assert_eq!(
            task_named(&users, "The ops login slice is never an oomd victim")["ansible.builtin.copy"]["dest"].as_str(),
            Some("/etc/systemd/system/user-{{ ansible_facts['getent_passwd'][foundry_ops_user][1] }}.slice.d/50-{{ foundry_prefix }}-ops.conf"),
            "the omit must sit on the ops user's own slice"
        );
        assert_eq!(body_lines(copy_content(&users, "/etc/systemd/system/session-.scope.d/50-{{ foundry_prefix }}.conf")), ["[Scope]", "ManagedOOMPreference=omit"], "the ops shell lives in a root-owned session scope, the one oomd honors");
        assert_eq!(task_named(&users, "Login session scopes are never an oomd victim")["ansible.builtin.copy"]["dest"].as_str(), Some("/etc/systemd/system/session-.scope.d/50-{{ foundry_prefix }}.conf"));
        assert_eq!(task_named(&users, "Drop-in directory of login session scopes")["ansible.builtin.file"]["path"].as_str(), Some("/etc/systemd/system/session-.scope.d"));
        root_owned_config_is_not_writable();
        // cron runs jobs in system.slice, outside every cap: only an allow list
        // of root and the ops user keeps a session from scheduling one.
        assert_eq!(copy_content(&users, "/etc/cron.allow"), "root\n{{ foundry_ops_user }}\n");
        assert_eq!(copy_content(&users, "/etc/at.allow"), "root\n{{ foundry_ops_user }}\n");
        assert_eq!(task_named(&users, "Only root and the ops user may use crontab")["ansible.builtin.copy"]["dest"].as_str(), Some("/etc/cron.allow"));
        assert_eq!(task_keys(task_named(&users, "Only root and the ops user may use crontab")), ["ansible.builtin.copy", "name"], "the allow list can be skipped");
        let at = task_named(&users, "Only root and the ops user may use at");
        assert_eq!(at["when"].as_str(), Some("foundry_at.stat.exists"));
        assert_eq!(task_keys(at), ["ansible.builtin.copy", "name", "when"]);
        assert_eq!(task_named(&users, "at is installed on this host")["ansible.builtin.stat"]["path"].as_str(), Some("/usr/bin/at"));
        assert_eq!(task_named(&users, "No crontab left by a foundry user")["ansible.builtin.file"], yaml("{path: '/var/spool/cron/crontabs/{{ foundry_prefix }}-{{ item.name }}', state: absent}"));
        assert!(users.iter().all(|t| t.get("ansible.builtin.copy").is_none_or(|c| c["dest"].as_str() != Some("/etc/cron.deny"))), "a deny list lets any new user through");
        let per_user = copy_content(&users, "/etc/systemd/system/user-{{ foundry_uid[item.name] }}.slice.d/");
        assert_eq!(
            body_lines(per_user),
            ["[Slice]", "MemoryHigh={{ foundry_user_memory_high }}", "MemoryMax={{ foundry_user_memory_max }}", "MemorySwapMax={{ foundry_user_swap_max }}", "TasksMax={{ foundry_user_tasks_max }}"]
        );
        let manager = copy_content(&users, ".service.d/50-{{ foundry_prefix }}.conf");
        assert_eq!(
            body_lines(manager),
            [
                "[Unit]",
                "RequiresMountsFor={{ foundry_root }}",
                "[Service]",
                "Delegate=cpu cpuset io memory pids",
                "Environment=TMPDIR={{ foundry_root }}/tmp/{{ foundry_prefix }}-{{ item.name }}",
                "Environment=PATH={{ foundry_root }}/home/{{ foundry_prefix }}-{{ item.name }}/.local/bin:/usr/local/bin:/usr/bin:/bin",
                "Environment=DOCKER_HOST=unix:///run/user/{{ foundry_uid[item.name] }}/docker.sock",
                "Environment=DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/{{ foundry_uid[item.name] }}/bus",
            ],
            "the user manager must stay in user-UID.slice, with the disk mounted and the user's environment from root"
        );
        assert_eq!(task_named(&users, "Drop-in directories of each user manager and user slice")["when"].as_str(), Some("item.0.name in foundry_uid | default({})"));
        for name in [
            "The user manager starts only with the disk mounted, and delegates to containers",
            "Each person's cap, on their user slice",
        ] {
            assert_eq!(task_named(&users, name)["when"].as_str(), Some("item.name in foundry_uid | default({})"), "`{name}` can be skipped");
        }
        let ops = "foundry_ops_user in ansible_facts['getent_passwd'] and not ansible_check_mode";
        for name in ["Drop-in directory of the ops login slice", "The ops login slice is never an oomd victim"] {
            assert_eq!(task_named(&users, name)["when"].as_str(), Some(ops), "`{name}` can be skipped");
        }
        let restart = task_named(&users, "Managers whose drop-in changed are restarted");
        assert_eq!(restart["ansible.builtin.systemd_service"]["state"].as_str(), Some("restarted"));
        assert_eq!(
            restart["when"].as_str().map(|w| w.split_whitespace().collect::<Vec<_>>().join(" ")),
            Some("not ansible_check_mode and item.name in (foundry_manager_dropins.results | default([])) | select('changed') | map(attribute='item.name') | list".to_string())
        );
        assert!(users.iter().all(|t| !serde_yaml::to_string(t).unwrap().contains("environment.d") || t["ansible.builtin.file"]["state"].as_str() == Some("absent")), "the user's own files must not drive restarts");

        let shell = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible/roles/foundry/templates/shell.j2")).unwrap();
        assert_eq!(shell.lines().next(), Some("#!/bin/bash"));
        assert_eq!(
            body_lines(&shell),
            [
                "uid=$(id -u)",
                "export XDG_RUNTIME_DIR=/run/user/$uid",
                "export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus",
                "export TMPDIR={{ foundry_root }}/tmp/$(id -un)",
                "export DOCKER_HOST=unix://$XDG_RUNTIME_DIR/docker.sock",
                "export PATH=$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin",
                "scope_flag={{ foundry_prefix | upper }}_IN_SCOPE",
                r#"if [ -z "${!scope_flag:-}" ]; then"#,
                r#"export "$scope_flag=1""#,
                r#"exec systemd-run --user --scope --quiet --collect -- /bin/bash -l "$@""#,
                "fi",
                r#"exec /bin/bash -l "$@""#,
            ],
            "logins would stay outside the user's caps, loop, or lose their login shell"
        );
        let user_task = users.iter().find(|t| t.get("ansible.builtin.user").is_some()).unwrap();
        assert_eq!(user_task["ansible.builtin.user"]["shell"].as_str(), Some("{{ foundry_shell }}"));
        let shell_install = task_named(&users, "Login shell that lands in the user's slice");
        assert_eq!(
            shell_install["ansible.builtin.template"],
            yaml("{src: shell.j2, dest: '{{ foundry_shell }}', owner: root, group: root, mode: '0755'}"),
            "the login shell must be root-owned and not writable by a session"
        );

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let defaults: serde_yaml::Value = serde_yaml::from_str(&std::fs::read_to_string(root.join("roles/foundry/defaults/main.yml")).unwrap()).unwrap();
        let d = |k: &str| defaults[k].as_str().unwrap_or_else(|| panic!("no default {k}")).to_string();
        let (max, high, user, swap) = (gib(&d("foundry_memory_max")), gib(&d("foundry_memory_high")), gib(&d("foundry_user_memory_max")), gib(&d("foundry_swap_max")));
        assert!(max + swap <= 20.5, "sf has 23.47 GiB: {max}G of memory plus {swap}G of zram (outside the cgroup, as large in RAM when data does not compress) leaves the system under 3 GiB");
        let zram_gib = defaults["foundry_zram_mb"].as_f64().unwrap() / 1024.0;
        let swap_limit: f64 = d("foundry_oomd_swap_used_limit").trim_end_matches('%').parse().unwrap();
        assert!(zram_gib * swap_limit / 100.0 < swap, "ManagedOOMSwap could never fire: the foundry may hold at most {swap}G of the {zram_gib} GiB of zram, oomd acts at {swap_limit}%");
        assert!(swap >= zram_gib * 0.05, "oomd only picks cgroups using more than 5% of the zram");
        assert_eq!(
            ["foundry_oomd_pressure_limit", "foundry_oomd_pressure_duration", "foundry_cpu_weight", "foundry_system_memory_low", "foundry_tasks_max", "foundry_shell"].map(|k| defaults[k].as_str().map(String::from).or_else(|| defaults[k].as_i64().map(|n| n.to_string())).unwrap()),
            ["50%", "20s", "50", "1G", "16384", "/usr/local/bin/{{ foundry_prefix }}-shell"]
        );
        assert!(high < max && user * 2.0 <= max, "MemoryHigh must throttle before MemoryMax, and one user must not take more than half of the foundry");
        let quota: u32 = d("foundry_cpu_quota").trim_end_matches('%').parse().unwrap();
        assert!(quota < 600, "sf has 6 threads: the foundry must leave one to the system");

        let memory = foundry_tasks("memory.yml");
        let packages: Vec<&str> = memory
            .iter()
            .find_map(|t| t.get("ansible.builtin.apt").and_then(|a| a["name"].as_sequence()))
            .expect("nothing installs zram or oomd")
            .iter()
            .filter_map(|n| n.as_str())
            .collect();
        assert_eq!(packages, ["linux-image-generic", "systemd-zram-generator", "systemd-oomd"]);
        let extras = task_named(&memory, "zram module for every installed kernel");
        assert_eq!(extras["ansible.builtin.apt"]["name"].as_str(), Some("{{ foundry_kernels.stdout_lines | map('regex_replace', '^(.*)$', 'linux-modules-extra-\\1') | list }}"));
        let kernels_cmd = cmd_of(task_named(&memory, "Kernels installed on the host"));
        let dpkg = "dpkg-query() { printf '%s\n' 'install ok installed linux-image-6.8.0-147-generic' 'install ok installed linux-image-6.8.0-151-generic' 'deinstall ok config-files linux-image-6.8.0-100-generic' 'unknown ok not-installed linux-image-6.8.0-90-generic' 'install ok half-installed linux-image-6.8.0-80-generic'; }; ";
        assert!(kernels_cmd.contains("${Status} ${Package}"), "the kernel list must carry each package's status");
        assert_eq!(run_bash(&format!("{dpkg}{kernels_cmd}")), ["6.8.0-147-generic", "6.8.0-151-generic"], "only installed kernels get a modules package");
        let oomd = memory
            .iter()
            .find(|t| t.get("ansible.builtin.systemd_service").is_some_and(|s| s["name"].as_str() == Some("systemd-oomd.service")))
            .expect("systemd-oomd is never started");
        assert_eq!(oomd["ansible.builtin.systemd_service"]["enabled"].as_bool(), Some(true), "oomd would not survive a reboot");
        assert_eq!(oomd["ansible.builtin.systemd_service"]["state"].as_str(), Some("{{ 'restarted' if foundry_oomd_conf is changed else 'started' }}"), "oomd is not left running");
        assert_eq!(
            body_lines(copy_content(&memory, "oomd.conf.d/50-sessions.conf")),
            ["[OOM]", "SwapUsedLimit={{ foundry_oomd_swap_used_limit }}", "DefaultMemoryPressureDurationSec={{ foundry_oomd_pressure_duration }}"]
        );
        assert!(copy_content(&memory, "zram-generator.conf").contains("compression-algorithm = zstd"));
        assert!(
            !memory.iter().any(|t| t.get("ansible.builtin.systemd_service").is_some_and(|s| s["name"].as_str() == Some("systemd-oomd.service") && s["state"].as_str() == Some("stopped")))
        );

        let verify = std::fs::read_to_string(root.join("playbooks/foundry-verify.yml")).unwrap();
        for needle in [
            "oomctl",
            "swap-monitored=1",
            "Path: /user.slice$",
            "/sys/fs/cgroup/user.slice",
            "memory.max",
            "cpu.max",
            "/dev/zram0",
            "systemd-oomd.service",
            r#"grep -q "^0::/user.slice/user-$uid.slice/user@$uid.service/" /proc/$pid/cgroup && echo in-user-slice=yes"#,
            r#"echo "login=$(sudo -iu {{ foundry_prefix }}-{{ item.name }} -- cat /proc/self/cgroup)""#,
            r#"item.stdout is search('login=0::/user.slice/user-' ~ uid ~ '.slice/user@' ~ uid ~ '.service/')"#,
            r#"'swap.max=' ~ (foundry_swap_max | human_to_bytes) in caps.stdout_lines"#,
            r#"'system.memory.low=' ~ (foundry_system_memory_low | human_to_bytes) in caps.stdout_lines"#,
            "shared.stdout != '3775 ' ~ foundry_group",
            r#"'swap-limit=Swap Used Limit: ' ~ (foundry_oomd_swap_used_limit | replace('%', '')) ~ '.00%' in memory.stdout_lines"#,
            "systemd-run --scope --quiet --unit=session-probe.scope",
            r#"'session-omit=1' in memory.stdout_lines"#,
            "'home-mode=700' in item.stdout_lines",
            "'tmp-mode=700' in item.stdout_lines",
            r#"echo "home-mode=$(stat -c %a {{ foundry_root }}/home/{{ foundry_prefix }}-{{ item.name }})""#,
            r#"echo "tmp-mode=$(stat -c %a {{ foundry_root }}/tmp/{{ foundry_prefix }}-{{ item.name }})""#,
            r#"'manager-tmpdir=' ~ foundry_root ~ '/tmp/' ~ foundry_prefix ~ '-' ~ item.item.name in item.stdout_lines"#,
            r#"'record-mode=600 root' in record.stdout_lines"#,
            "record.stdout_lines[1] | replace('record-gid=', '') == record.stdout_lines[2] | replace('live-gid=', '')",
            "record.stdout_lines[3] | replace('record-users=', '') == record.stdout_lines[4] | replace('live-users=', '')",
            r#"echo "crontab=$(sudo -iu {{ foundry_prefix }}-{{ item.name }} -- crontab -l 2>&1 || true)""#,
            "item.stdout is search('crontab=.*not allowed')",
            r#"echo "docker-enabled=$(sudo -iu {{ foundry_prefix }}-{{ item.name }} -- systemctl --user is-enabled docker || true)""#,
            "'docker-enabled=enabled' in item.stdout_lines",
            r#"echo "session-procs=$(for p in $(pgrep -u $uid || true); do grep -q '/session-[^/]*\.scope' /proc/$p/cgroup 2>/dev/null && echo $p; done | wc -l)""#,
            "'session-procs=0' in item.stdout_lines",
        ] {
            assert!(verify.contains(needle), "foundry-verify does not check `{needle}`");
        }
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let pb = m.playbooks.iter().find(|p| p.id == "foundry").expect("no foundry playbook");
        assert_eq!(pb.verify.as_deref(), Some("foundry-verify"));
        assert_eq!(pb.become_password_from.as_deref(), Some("OPS_PASSWORD"));
    }

    // sf has a second, empty 931 GB disk, and its system disk sits next to it.
    // The play formats the data disk only when lsblk shows no partitions and
    // neither blkid (probing the device) nor wipefs finds a signature; our own
    // ext4 is mounted as it is; anything else stops the play before mkfs. The
    // conditions are asserts whose `that` lists are compared exactly (an `or`
    // for an `and`, a dropped or altered line, fails), and so are the commands
    // that feed them, the `when` of mkfs and its flags.
    #[test]
    fn the_foundry_disk_is_formatted_only_when_it_is_blank() {
        let tasks = foundry_tasks("disk.yml");
        let children = "(foundry_disk_lsblk.stdout | from_json).blockdevices[0].children | default([]) | length == 0";

        assert_eq!(cmd_of(task_named(&tasks, "Disks that hold /")), r#"set -o pipefail; lsblk -nslo NAME,TYPE "$(findmnt -nvo SOURCE /)" | awk '$2=="disk"{print $1}'"#);
        assert_eq!(cmd_of(task_named(&tasks, "Type of the foundry disk")), "lsblk -dno TYPE {{ foundry_disk }}");
        assert_eq!(cmd_of(task_named(&tasks, "What lsblk sees on the foundry disk")), "lsblk -J -o NAME,TYPE,FSTYPE,LABEL,UUID,MOUNTPOINTS {{ foundry_disk }}");
        assert_eq!(cmd_of(task_named(&tasks, "Signature blkid finds on the device itself")), "blkid -p -o export {{ foundry_disk }}");
        assert_eq!(cmd_of(task_named(&tasks, "Every signature wipefs finds (lists only, erases nothing)")), "wipefs --no-act --noheadings {{ foundry_disk }}");

        let guard = task_named(&tasks, "The foundry disk is a whole disk and not the one holding /");
        assert_eq!(that_of(guard), ["foundry_root_disk.stdout_lines | length > 0", "foundry_disk_type.stdout | trim == 'disk'", "foundry_disk | basename not in foundry_root_disk.stdout_lines"]);
        root_disk_guard_runs_on_real_lsblk(&cmd_of(task_named(&tasks, "Disks that hold /")));
        let probe = ["ansible.builtin.command", "changed_when", "check_mode", "name", "register"];
        let blkid = task_named(&tasks, "Signature blkid finds on the device itself");
        assert_eq!(task_keys(blkid), ["ansible.builtin.command", "changed_when", "check_mode", "failed_when", "name", "register"]);
        assert_eq!(blkid["failed_when"].as_str(), Some("foundry_disk_blkid.rc not in [0, 2]"));
        let wipefs = task_named(&tasks, "Every signature wipefs finds (lists only, erases nothing)");
        assert_eq!(task_keys(wipefs), probe, "a failing wipefs would count as a blank disk");
        let blank = task_named(&tasks, "Is the disk blank");
        assert_eq!(that_of(blank), [children, "foundry_disk_blkid.rc == 2", "foundry_disk_wipefs.stdout | trim == ''"]);
        let ours = task_named(&tasks, "Is the disk our ext4");
        assert_eq!(that_of(ours), [children, "foundry_disk_blkid.rc == 0", "'TYPE=ext4' in foundry_disk_blkid.stdout_lines", "('LABEL=' ~ foundry_disk_label) in foundry_disk_blkid.stdout_lines"]);
        assert_eq!(task_keys(guard), ["ansible.builtin.assert", "name"], "the guard can be skipped or ignored");
        assert_eq!(task_keys(blank), ["ansible.builtin.assert", "ignore_errors", "name", "register"]);
        assert_eq!(task_keys(ours), ["ansible.builtin.assert", "ignore_errors", "name", "register"]);
        assert_eq!(blank["register"].as_str(), Some("foundry_disk_blank_check"));
        assert_eq!(ours["register"].as_str(), Some("foundry_disk_ours_check"));

        let facts = task_named(&tasks, "Blank, ours, or neither");
        assert_eq!(facts["ansible.builtin.set_fact"]["foundry_disk_blank"].as_str(), Some("{{ foundry_disk_blank_check is succeeded }}"));
        assert_eq!(facts["ansible.builtin.set_fact"]["foundry_disk_ours"].as_str(), Some("{{ foundry_disk_ours_check is succeeded }}"));
        assert_eq!(facts["ansible.builtin.set_fact"].as_mapping().unwrap().len(), 2);

        let stop = task_named(&tasks, "Stop when the disk holds something that is not ours");
        assert!(stop.get("ansible.builtin.fail").is_some());
        assert_eq!(stop["when"].as_str(), Some("not (foundry_disk_blank | bool) and not (foundry_disk_ours | bool)"));
        assert_eq!(task_keys(stop), ["ansible.builtin.fail", "name", "when"]);

        let mkfs = task_named(&tasks, "ext4 on the blank disk");
        assert_eq!(cmd_of(mkfs), "mkfs.ext4 -q -L {{ foundry_disk_label }} -m 1 {{ foundry_disk }}");
        assert_eq!(mkfs["when"].as_str(), Some("foundry_disk_blank | bool"), "mkfs runs without the disk being blank");
        assert_eq!(task_keys(mkfs), ["ansible.builtin.command", "name", "when"]);
        let forces = |f: &str| if f.starts_with("--") { f == "--force" } else { f.contains('F') };
        for flag in cmd_of(mkfs).split_whitespace().filter(|w| w.starts_with('-')) {
            assert!(!forces(flag), "mkfs flag `{flag}` can force past a filesystem");
        }
        assert_eq!(tasks.iter().filter(|t| cmd_of(t).contains("mkfs")).count(), 1);
        no_other_way_to_write_the_disk();

        let at = mkfs_before(&tasks);
        for name in [
            "Disks that hold /",
            "Type of the foundry disk",
            "The foundry disk is a whole disk and not the one holding /",
            "What lsblk sees on the foundry disk",
            "Signature blkid finds on the device itself",
            "Every signature wipefs finds (lists only, erases nothing)",
            "Is the disk blank",
            "Is the disk our ext4",
            "Blank, ours, or neither",
            "Stop when the disk holds something that is not ours",
        ] {
            assert!(task_position(&tasks, name) < at, "`{name}` runs after mkfs");
        }
        assert!(task_position(&tasks, "The foundry disk is a whole disk and not the one holding /") < task_position(&tasks, "What lsblk sees on the foundry disk"));
        let mount = tasks.iter().find_map(|t| t.get("ansible.posix.mount")).expect("the disk is never mounted");
        assert!(mount["src"].as_str().unwrap().starts_with("UUID="), "mounted by device name, which can change between boots");
        assert_eq!(mount["opts"].as_str(), Some("defaults,noatime,nofail,x-systemd.device-timeout=30s"), "without nofail a missing disk blocks boot and SSH");
        assert_eq!((mount["fstype"].as_str(), mount["state"].as_str()), (Some("ext4"), Some("mounted")));
        assert_eq!(mount["passno"].as_i64(), Some(2), "no fsck of /srv at boot");
        let immutable = task_named(&tasks, "The bare mount point is immutable");
        assert_eq!(cmd_of(immutable), "mkdir -p {{ foundry_mount }} && { lsattr -d {{ foundry_mount }} | cut -d' ' -f1 | grep -q i || { chattr +i {{ foundry_mount }} && echo set; }; }");
        assert_eq!(immutable["when"].as_str(), Some("foundry_mounted.rc != 0 and not ansible_check_mode"), "nothing stops writes to / when the disk is missing");

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible");
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let disk = m.playbooks.iter().find(|p| p.id == "foundry").unwrap().vars.iter().find(|v| v.name == "foundry_disk").unwrap();
        assert!(disk.required && disk.default.is_none(), "a default disk name would be formatted on any server");
        let defaults = std::fs::read_to_string(root.join("roles/foundry/defaults/main.yml")).unwrap();
        assert!(!defaults.lines().any(|l| l.starts_with("foundry_disk:")));
        assert_eq!(task_named(&tasks, "The foundry disk is named")["ansible.builtin.assert"]["that"].as_str(), Some("foundry_disk | default('') is regex('^/dev/[a-z0-9]+$')"));
    }

    // `lsblk -s` prints the chain from a partition up to its disk as a tree
    // ("└─sda"), so the name only matches in list form (-l). The first two pairs
    // are real output (sf and a laptop), the LVM one follows lsblk's format for a
    // root on a logical volume over one disk.
    const LSBLK_FIXTURES: [(&str, &str, &str, &[&str]); 3] = [
        ("/dev/sda1", "sda1  part\n└─sda disk\n", "sda1 part\nsda  disk\n", &["sda"]),
        ("/dev/nvme1n1p2", "nvme1n1p2 part\n└─nvme1n1 disk\n", "nvme1n1p2 part\nnvme1n1   disk\n", &["nvme1n1"]),
        ("/dev/mapper/ubuntu--vg-ubuntu--lv", "ubuntu--vg-ubuntu--lv lvm\n└─sda3 part\n  └─sda disk\n", "ubuntu--vg-ubuntu--lv lvm\nsda3 part\nsda disk\n", &["sda"]),
    ];

    fn run_bash(script: &str) -> Vec<String> {
        let out = Command::new("bash").arg("-c").arg(script).output().expect("bash");
        assert!(out.status.success(), "{script}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().lines().map(String::from).collect()
    }

    // Evaluates the three `that` lines of the guard (compared verbatim by the
    // caller) for a foundry disk against what the command printed.
    fn guard_passes(foundry_disk: &str, disk_type: &str, root_disks: &[String]) -> bool {
        let name = foundry_disk.rsplit('/').next().unwrap();
        !root_disks.is_empty() && disk_type == "disk" && !root_disks.iter().any(|d| d == name)
    }

    fn root_disk_guard_runs_on_real_lsblk(cmd: &str) {
        let run = |source: &str, tree: &str, list: &str| {
            // A fake lsblk that answers like the real one: a tree unless -l is given.
            let fake = format!(
                r#"findmnt() {{ echo '{source}'; }}; lsblk() {{ for a in "$@"; do case "$a" in -*l*) printf '%s' '{list}'; return;; esac; done; printf '%s' '{tree}'; }}; "#
            );
            run_bash(&format!("{fake}{cmd}"))
        };
        for (source, tree, list, disks) in LSBLK_FIXTURES {
            let found = run(source, tree, list);
            assert_eq!(found, disks, "root on {source}: the command must print bare disk names");
            for other in ["/dev/sdb", "/dev/nvme0n1"] {
                assert!(guard_passes(other, "disk", &found), "{other} is refused while root is on {source}");
            }
            let root = format!("/dev/{}", disks[0]);
            assert!(!guard_passes(&root, "disk", &found), "the disk holding / ({root}) passes the guard");
        }
        assert!(run("/dev/x", "", "").is_empty());
        assert!(!guard_passes("/dev/sdb", "disk", &[]), "no root disk found must stop the play");
        assert!(!guard_passes("/dev/sdb1", "part", &["sda".to_string()]));
    }

    // The disk is only ever written by the one mkfs after the verdict: no other
    // formatter, partitioner or eraser, in any form (command, shell, argv or the
    // filesystem module), and wipefs only when it erases nothing.
    fn no_other_way_to_write_the_disk() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible/roles/foundry/tasks");
        for file in std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|f| f.ends_with(".yml")) {
            for task in foundry_tasks(&file) {
                let name = task["name"].as_str().unwrap_or_default();
                let Some(module) = task_module(&task) else {
                    assert!(task.get("block").is_some(), "{file}: `{name}` has no module from the closed list");
                    continue;
                };
                if ["ansible.builtin.copy", "ansible.builtin.file", "ansible.builtin.template", "ansible.builtin.lineinfile", "ansible.posix.mount"].contains(&module.as_str()) {
                    let args: String = serde_yaml::to_string(&task[module.as_str()]).unwrap().split_whitespace().collect();
                    assert!(!args.contains("{{foundry_disk}}") && !args.contains("/dev/"), "{file}: `{name}` ({module}) names a device");
                }
                let cmd = cmd_of(&task);
                let tokens: Vec<&str> = cmd.split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '_' || c == '-')).collect();
                for bad in ["sgdisk", "sfdisk", "fdisk", "parted", "dd", "blkdiscard", "mkswap", "pvcreate", "cryptsetup", "shred", "truncate"] {
                    assert!(!tokens.contains(&bad), "{file}: `{name}` runs {bad}");
                }
                if tokens.iter().any(|t| t.starts_with("mkfs")) {
                    assert_eq!(name, "ext4 on the blank disk", "{file}: `{name}` formats");
                }
                if tokens.contains(&"wipefs") {
                    assert!(tokens.contains(&"--no-act"), "{file}: `{name}` erases signatures");
                }
            }
        }
    }

    const FOUNDRY_MODULES: [&str; 21] = [
        "ansible.builtin.apt",
        "ansible.builtin.assert",
        "ansible.builtin.command",
        "ansible.builtin.copy",
        "ansible.builtin.deb822_repository",
        "ansible.builtin.fail",
        "ansible.builtin.file",
        "ansible.builtin.find",
        "ansible.builtin.getent",
        "ansible.builtin.group",
        "ansible.builtin.import_tasks",
        "ansible.builtin.lineinfile",
        "ansible.builtin.set_fact",
        "ansible.builtin.shell",
        "ansible.builtin.slurp",
        "ansible.builtin.stat",
        "ansible.builtin.systemd_service",
        "ansible.builtin.template",
        "ansible.builtin.user",
        "ansible.posix.acl",
        "ansible.posix.mount",
    ];
    const TASK_KEYWORDS: [&str; 15] = ["name", "when", "loop", "loop_control", "register", "become_user", "environment", "args", "changed_when", "failed_when", "check_mode", "ignore_errors", "block", "rescue", "always"];

    // The module of a task, or a panic when any key is neither a known keyword
    // nor on the closed list: `raw`, `script`, `action`, `ansible.legacy.*` and
    // short names (`command:`) are all refused, so `cmd_of` sees whatever can
    // run a command.
    fn task_module(t: &serde_yaml::Value) -> Option<String> {
        let mut found = None;
        for key in t.as_mapping().unwrap().keys().filter_map(|k| k.as_str()) {
            if TASK_KEYWORDS.contains(&key) {
                continue;
            }
            assert!(FOUNDRY_MODULES.contains(&key), "`{key}` is neither a known keyword nor a module of the closed list");
            assert!(found.replace(key.to_string()).is_none(), "two modules in one task");
        }
        found
    }

    // Root-owned configuration: every copy/file/template under these paths is
    // explicitly root:root and not writable by group or others, otherwise a
    // session could rewrite what root loads (a drop-in `ExecStartPre=+` is root).
    fn root_owned_config_is_not_writable() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible/roles/foundry/tasks");
        let mut seen = 0;
        for file in std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|f| f.ends_with(".yml")) {
            for task in foundry_tasks(&file) {
                for module in ["ansible.builtin.copy", "ansible.builtin.file", "ansible.builtin.template"] {
                    let Some(m) = task.get(module) else { continue };
                    if m.get("state").and_then(|s| s.as_str()) == Some("absent") {
                        continue;
                    }
                    let path = m.get("dest").or_else(|| m.get("path")).and_then(|p| p.as_str()).unwrap_or_default();
                    if !["/etc/systemd", "/etc/apparmor.d", "/usr/local/bin", "/etc/cron", "/etc/at", "{{ foundry_shell }}"].iter().any(|p| path.starts_with(p)) {
                        continue;
                    }
                    seen += 1;
                    let name = task["name"].as_str().unwrap_or_default();
                    assert_eq!(m["owner"].as_str(), Some("root"), "{file}: `{name}` ({path}) is not explicitly root-owned");
                    assert_eq!(m["group"].as_str(), Some("root"), "{file}: `{name}` ({path}) is not explicitly root-grouped");
                    let mode = u32::from_str_radix(m["mode"].as_str().unwrap_or_else(|| panic!("{file}: `{name}` ({path}) has no mode")), 8).unwrap();
                    assert_eq!(mode & 0o7022, 0, "{file}: `{name}` ({path}) is writable by group or others, or special");
                }
            }
        }
        assert!(seen >= 18, "only {seen} root-owned files were found");
    }

    fn yaml(s: &str) -> serde_yaml::Value {
        serde_yaml::from_str(s).unwrap()
    }

    fn mkfs_before(tasks: &[serde_yaml::Value]) -> usize {
        tasks.iter().position(|t| cmd_of(t).contains("mkfs.ext4")).expect("nothing formats the disk")
    }

    // Private homes and tmp hold each person's Claude, gh and op credentials; the
    // other per-person and per-disk tasks are compared whole so that a dropped
    // `when`, `creates`, a widened mode or a different key list fails.
    #[test]
    fn foundry_homes_are_private_and_the_remaining_tasks_are_pinned() {
        let users = foundry_tasks("users.yml");
        let homes = task_named(&users, "Private homes and tmp on the data disk");
        assert_eq!(
            homes["ansible.builtin.file"],
            yaml("{path: '{{ item.0 }}/{{ foundry_prefix }}-{{ item.1.name }}', state: directory, owner: '{{ foundry_prefix }}-{{ item.1.name }}', group: '{{ foundry_group }}', mode: '0700'}")
        );
        assert_eq!(homes["loop"].as_str(), Some("{{ [foundry_root ~ '/home', foundry_root ~ '/tmp'] | product(foundry_users) | list }}"));
        assert_eq!(homes["when"].as_str(), Some("not ansible_check_mode"));
        let config = task_named(&users, "Config directories");
        assert_eq!(config["ansible.builtin.file"]["mode"].as_str(), Some("0700"));
        assert_eq!(config["loop"].as_str(), Some("{{ ['.config', '.ssh'] | product(foundry_users) | list }}"));

        let keys = task_named(&users, "Authorized keys, only the ones given");
        assert_eq!(
            keys["ansible.builtin.copy"],
            yaml(
                r##"{dest: '{{ foundry_root }}/home/{{ foundry_prefix }}-{{ item.name }}/.ssh/authorized_keys', owner: root, group: root, mode: '0644', content: "# Managed by Ansible: authorized_keys per user\n{% for key in item.authorized_keys | default([]) %}{{ key }}\n{% endfor %}"}"##
            )
        );
        let acl = task_named(&users, "What is created in shared stays writable by the group");
        assert_eq!(acl["ansible.posix.acl"], yaml("{path: '{{ foundry_root }}/shared', etype: '{{ item }}', permissions: rwx, default: true, state: present}"));
        assert_eq!(acl["loop"], yaml("[user, group]"), "a default ACL entry for `other` would open shared to everyone");
        let linger = task_named(&users, "Linger");
        assert_eq!(linger["ansible.builtin.command"].as_str(), Some("loginctl enable-linger {{ foundry_prefix }}-{{ item.name }}"));
        assert_eq!(linger["args"]["creates"].as_str(), Some("/var/lib/systemd/linger/{{ foundry_prefix }}-{{ item.name }}"));
        assert_eq!(linger["when"].as_str(), Some("not ansible_check_mode"));
        assert_eq!(linger["loop"].as_str(), Some("{{ foundry_users }}"));
        let up = task_named(&users, "Every user manager is up");
        assert_eq!(up["when"].as_str(), Some("not ansible_check_mode and item.name in foundry_uid | default({})"));

        let disk = foundry_tasks("disk.yml");
        let empty = task_named(&disk, "The mount point is empty before the first mount");
        assert_eq!(cmd_of(empty), r#"test -z "$(find {{ foundry_mount }} -mindepth 1 -maxdepth 1 -print -quit 2>/dev/null)""#);
        assert_eq!(empty["when"].as_str(), Some("foundry_mounted.rc != 0"));
        assert!(task_position(&disk, "The mount point is empty before the first mount") < task_position(&disk, "Mounted on /srv by UUID"));

        let containers = foundry_tasks("containers.yml");
        let profile = copy_content(&containers, "usr.bin.rootlesskit");
        assert_eq!(body_lines(profile), ["abi <abi/4.0>,", "include <tunables/global>", "/usr/bin/rootlesskit flags=(unconfined) {", "userns,", "include if exists <local/usr.bin.rootlesskit>", "}"]);
    }

    // Membership of the docker group (or sudo) makes a session root on sf.
    // Foundry users get only group foundry and a rootless dockerd each; the system
    // daemon is masked. Breaks it catches: a supplementary group sneaking back
    // (`append: true` or a groups list); a system docker left enabled; a
    // verify that does not check the groups or the rootless daemon.
    #[test]
    fn foundry_users_get_no_root_equivalent_group() {
        let users = foundry_tasks("users.yml");
        let all = ["users.yml", "containers.yml", "disk.yml", "memory.yml", "tools.yml", "claude.yml", "main.yml"].map(|f| std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible/roles/foundry/tasks").join(f)).unwrap());
        assert_eq!(all.iter().map(|f| f.matches("ansible.builtin.user:").count()).sum::<usize>(), 1, "a second task could add groups");
        assert!(all.iter().all(|f| !f.contains("sudoers")), "a sudoers rule for a foundry user");
        assert_eq!(task_named(&users, "Shared directory (group foundry, new files keep the group)")["ansible.builtin.file"]["mode"].as_str(), Some("3775"), "users could rewrite or delete each other's files");
        let user = users.iter().find_map(|t| t.get("ansible.builtin.user")).expect("no foundry users");
        assert_eq!(user["groups"].as_str(), Some(""), "foundry users get supplementary groups");
        assert_eq!(user["append"].as_bool(), Some(false), "existing supplementary groups would be kept");
        let containers = foundry_tasks("containers.yml");
        let masked = containers
            .iter()
            .find(|t| t.get("ansible.builtin.systemd_service").is_some_and(|s| s["masked"].as_bool() == Some(true)))
            .expect("the system docker daemon is not masked");
        assert_eq!(masked["when"].as_str(), Some("not ansible_check_mode"), "the mask can be skipped");
        assert_eq!(masked["ansible.builtin.systemd_service"], yaml("{name: '{{ item }}', state: stopped, enabled: false, masked: true}"));
        let units: Vec<&str> = masked["loop"].as_sequence().unwrap().iter().filter_map(|u| u.as_str()).collect();
        assert!(["docker.socket", "docker.service"].iter().all(|u| units.contains(u)), "{units:?}");
        assert!(containers.iter().any(|t| cmd_of(t).contains("dockerd-rootless-setuptool.sh install")), "no rootless dockerd");
        let setup = task_named(&containers, "Rootless dockerd for each user, under its user manager");
        assert_eq!(cmd_of(setup), "dockerd-rootless-setuptool.sh install");
        assert_eq!(setup["when"].as_str(), Some("not ansible_check_mode"), "no rootless dockerd would be installed");
        assert_eq!(setup["loop"].as_str(), Some("{{ foundry_users }}"));
        let rootless = task_named(&containers, "Each rootless dockerd is running and starts with its manager");
        assert_eq!(rootless["ansible.builtin.systemd_service"], yaml("{name: docker.service, scope: user, state: started, enabled: true}"), "dockerd would not come back after a reboot");
        assert_eq!(rootless["when"].as_str(), Some("not ansible_check_mode"));
        let verify = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible/playbooks/foundry-verify.yml")).unwrap();
        assert!(verify.contains("'groups=' ~ foundry_group in item.stdout_lines") && verify.contains("rootless"));
    }

    // Everything a task can run: the module's string or its argv/cmd, whether
    // given inline or through `args`.
    fn cmd_of(t: &serde_yaml::Value) -> String {
        let args = t.get("args");
        ["ansible.builtin.command", "ansible.builtin.shell"]
            .iter()
            .filter_map(|m| t.get(*m))
            .map(|c| {
                let from = |v: &serde_yaml::Value| match v.get("argv").and_then(|a| a.as_sequence()) {
                    Some(argv) => Some(argv.iter().filter_map(|a| a.as_str()).collect::<Vec<_>>().join(" ")),
                    None => v.get("cmd").and_then(|c| c.as_str()).map(String::from),
                };
                c.as_str().map(String::from).or_else(|| from(c)).or_else(|| args.and_then(from)).unwrap_or_default()
            })
            .next()
            .unwrap_or_default()
    }

    fn ansible_root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../infra/ansible")
    }

    fn files_under(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            if path.is_dir() {
                files_under(&path, out);
            } else {
                out.push(path);
            }
        }
    }

    // The role was called by another name until round 4; the old word must not
    // come back in the role, its playbooks, the manifest, the README or this file.
    #[test]
    fn the_old_name_of_the_role_does_not_come_back() {
        let old = ["fl", "eet"].concat();
        let root = ansible_root();
        let mut files = Vec::new();
        files_under(&root.join("roles/foundry"), &mut files);
        for f in ["README.md", MANIFEST_FILE, "playbooks/foundry-site.yml", "playbooks/foundry-verify.yml", "playbooks/foundry-teardown.yml", "playbooks/foundry-teardown-verify.yml"] {
            files.push(root.join(f));
        }
        files.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ansible.rs"));
        assert!(files.len() > 15);
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            let rel = f.strip_prefix(&root).map(|r| r.display().to_string()).unwrap_or_else(|_| "src/ansible.rs".to_string());
            assert!(!rel.to_lowercase().contains(&old), "{rel} is named after the old role");
            for (n, line) in text.lines().enumerate() {
                assert!(!line.to_lowercase().contains(&old), "{rel}:{} names the old role", n + 1);
            }
        }
        assert!(!root.join("roles").join(&old).exists());
    }

    // What a task would write on the host, with the prefix swapped for another
    // one: task names are left out (they only show in Ansible's output) and so
    // are the names of variables (`foundry_*`), which never reach the host.
    fn host_visible(text: &str) -> String {
        let text = text.replace("{{ foundry_prefix | upper }}", "ZZ").replace("{{ foundry_prefix }}", "zz").replace("foundry-harness-teardown.yml", "").replace("foundry-site.yml", "");
        let mut out = String::new();
        let mut rest = text.as_str();
        while let Some(i) = rest.find("foundry_") {
            out.push_str(&rest[..i]);
            let after = &rest[i + "foundry_".len()..];
            let end = after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(after.len());
            rest = &after[end..];
        }
        out.push_str(rest);
        out
    }

    fn without_names(v: &serde_yaml::Value) -> serde_yaml::Value {
        let mut v = v.clone();
        if let Some(m) = v.as_mapping_mut() {
            m.remove("name");
        }
        v
    }

    // One variable names everything the foundry puts on a host. Rendered with
    // another prefix, no user, group, unit, drop-in, path, shell or template
    // carries the default name.
    #[test]
    fn every_name_on_the_host_comes_from_the_prefix() {
        let root = ansible_root();
        let word = "foundry";
        let mut checked = 0;
        for file in ["users.yml", "disk.yml", "memory.yml", "tools.yml", "containers.yml", "claude.yml", "teardown.yml", "prefix.yml"] {
            for task in foundry_tasks(file) {
                let text = host_visible(&serde_yaml::to_string(&without_names(&task)).unwrap());
                assert!(!text.to_lowercase().contains(word), "{file}: `{}` keeps a fixed name:\n{text}", task["name"].as_str().unwrap_or_default());
                checked += 1;
            }
        }
        assert!(checked > 60, "only {checked} tasks were checked");
        let shell = std::fs::read_to_string(root.join("roles/foundry/templates/shell.j2")).unwrap();
        assert!(!host_visible(&shell).to_lowercase().contains(word), "the login shell template keeps a fixed name");
        assert!(shell.contains("scope_flag={{ foundry_prefix | upper }}_IN_SCOPE"));

        for play in ["foundry-verify.yml", "foundry-teardown-verify.yml"] {
            let doc = yaml(&std::fs::read_to_string(root.join("playbooks").join(play)).unwrap());
            for task in doc[0]["tasks"].as_sequence().unwrap().iter().filter(|t| t.get("ansible.builtin.import_tasks").is_none()) {
                let text = host_visible(&serde_yaml::to_string(&without_names(task)).unwrap());
                assert!(!text.to_lowercase().contains(word), "{play}: `{}` keeps a fixed name:\n{text}", task["name"].as_str().unwrap_or_default());
            }
        }

        let defaults = yaml(&std::fs::read_to_string(root.join("roles/foundry/defaults/main.yml")).unwrap());
        assert_eq!(defaults["foundry_prefix"].as_str(), Some("foundry"));
        assert_eq!(defaults["foundry_disk_label"].as_str(), Some("{{ foundry_prefix }}"));
        assert_eq!(defaults["foundry_root"].as_str(), Some("{{ foundry_mount }}/{{ foundry_prefix }}"));
        assert_eq!(defaults["foundry_group"].as_str(), Some("{{ foundry_prefix }}"));
        assert_eq!(defaults["foundry_shell"].as_str(), Some("/usr/local/bin/{{ foundry_prefix }}-shell"));
        let mapping = defaults.as_mapping().unwrap();
        for (k, v) in mapping {
            let key = k.as_str().unwrap();
            if key != "foundry_prefix" {
                assert!(!host_visible(&serde_yaml::to_string(v).unwrap()).to_lowercase().contains(word), "default {key} keeps a fixed name");
            }
        }
    }

    // prefix.yml, ownership.yml and adopt.yml are compared whole: one more
    // set_fact, a dropped `when` or a loosened condition fails here, whatever the
    // behaviour tests below happen to cover.
    #[test]
    fn the_prefix_and_ownership_tasks_are_pinned_whole() {
        let pinned = |file: &str, expected: &str| {
            let (actual, expected) = (foundry_tasks(file), ansible_tasks(expected));
            assert_eq!(actual.len(), expected.len(), "{file}: the task list changed");
            for (a, e) in actual.iter().zip(&expected) {
                assert_eq!(a, e, "{file}: task `{}` changed", e["name"].as_str().unwrap_or_default());
            }
        };
        pinned("prefix.yml", r####"---
# Every name on the host comes from foundry_prefix, and teardown deletes paths,
# users and a group built from it. Server config vars reach the play as host
# vars and win over the role defaults, so each derived name is checked too.
# What the role may delete is decided by an exact record, not by a guess about
# the name: <root>/.<prefix>-owned.json (root, 0600) lists the group (name,
# gid) and each user (name, uid) the role created. A group or user that
# already exists and is not in the record with the same id is refused, and
# teardown deletes only what the record lists. foundry_adopt=true writes the
# record once for a host built before it existed (adopt.yml, imported only by
# main.yml, never by teardown or the teardown verify).
# Checked before anything else runs.
- name: Groups, accounts and names of the host
  ansible.builtin.import_tasks: names.yml

- name: Record of what the role created
  ansible.builtin.stat: {path: "{{ foundry_root }}/.{{ foundry_prefix }}-owned.json"}
  register: foundry_record_stat
  check_mode: false

- name: Read the record
  ansible.builtin.slurp: {src: "{{ foundry_root }}/.{{ foundry_prefix }}-owned.json"}
  register: foundry_record_raw
  when: foundry_record_stat.stat.exists
  check_mode: false

- name: What the record says
  ansible.builtin.set_fact:
    foundry_owned: "{{ (foundry_record_raw.content | b64decode | from_json) if foundry_record_stat.stat.exists else {} }}"

# Verdict on the record against the host (ownership.yml, read from foundry_owned).
- name: Ownership of what exists already
  ansible.builtin.import_tasks: ownership.yml
"####);
        pinned("names.yml", r####"---
# Reads the groups and accounts of the host and checks the names every other
# task builds paths, users and a group from. Server config vars reach the play
# as host vars and win over the role defaults, so each derived name is checked.
# The denylist is only an early, readable error: the record is the gate.
- name: Groups and users of the host
  ansible.builtin.getent: {database: group}
  check_mode: false

- name: Accounts of the host
  ansible.builtin.getent: {database: passwd}
  check_mode: false

- name: The prefix is a short lowercase name and every name derives from it
  ansible.builtin.assert:
    that:
      - foundry_prefix is regex('[a-z][a-z0-9]{1,15}', match_type='fullmatch')
      - foundry_prefix not in ['root', 'sudo', 'wheel', 'adm', 'admin', 'disk', 'docker', 'lxd', 'shadow', 'staff', 'kvm', 'users', 'video', 'audio', 'tty', 'dialout', 'cdrom', 'floppy', 'plugdev', 'netdev', 'operator', 'systemd', 'daemon', 'bin', 'sys', 'man', 'mail', 'lp', 'games', 'nobody', 'nogroup', 'render', 'input', 'libvirt', 'podman', 'crontab', 'utmp', 'onepassword']
      - foundry_mount == '/srv'
      - foundry_root == foundry_mount ~ '/' ~ foundry_prefix
      - foundry_group == foundry_prefix
      - foundry_shell == '/usr/local/bin/' ~ foundry_prefix ~ '-shell'
    fail_msg: "foundry_prefix must fully match [a-z][a-z0-9]{1,15}, not be a well-known system group, and foundry_mount, foundry_root, foundry_group and foundry_shell must be the ones derived from it."
    quiet: true

"####);
        pinned("ownership.yml", r####"---
# The verdict on ownership. Needs the getent facts and foundry_owned (the parsed
# record, {} when there is none). A group or user of the role that exists must
# be in the record with the same gid or uid; every user the record lists must
# still have its uid if it exists. A dry run with foundry_adopt=true forgives
# the verdict only while there is no record (adopt.yml has checked the host).
- name: Groups and users that exist and are not the role's
  ansible.builtin.set_fact:
    foundry_unowned: >-
      {%- set pw = ansible_facts['getent_passwd'] -%}
      {%- set gr = ansible_facts['getent_group'] -%}
      {%- set rec_users = foundry_owned.users | default({}) -%}
      {%- set bad = [] -%}
      {%- if foundry_owned != {} and foundry_owned.prefix | default('') != foundry_prefix -%}{%- set _ = bad.append('record of another prefix') -%}{%- endif -%}
      {%- if foundry_group in gr and (foundry_owned.group | default({})) != {'name': foundry_group, 'gid': gr[foundry_group][1] | int} -%}{%- set _ = bad.append('group ' ~ foundry_group) -%}{%- endif -%}
      {%- for u in foundry_users -%}{%- set n = foundry_prefix ~ '-' ~ u.name -%}{%- if n in pw and rec_users.get(n) != pw[n][1] | int -%}{%- set _ = bad.append('user ' ~ n) -%}{%- endif -%}{%- endfor -%}
      {%- for n, uid in rec_users.items() -%}{%- if not n.startswith(foundry_prefix ~ '-') or (n in pw and pw[n][1] | int != uid) -%}{%- set _ = bad.append('user ' ~ n) -%}{%- endif -%}{%- endfor -%}
      {{- bad -}}

- name: Everything that exists already is the role's
  ansible.builtin.assert:
    that: foundry_unowned | length == 0 or (foundry_adopt | default(false) | bool and ansible_check_mode and not foundry_record_stat.stat.exists)
    fail_msg: "Not created by this role (no matching entry in {{ foundry_root }}/.{{ foundry_prefix }}-owned.json): {{ foundry_unowned }}. Nothing was changed. For a host built by an earlier version of the role, run once with -e foundry_adopt=true."
    quiet: true
"####);
        pinned("adopt.yml", r####"---
# Writes the ownership record for a host the role built before the record
# existed. Only when the group and the users are exactly what the role would
# create (prefix, foundry_users, foundry_shell) and nothing else; the one
# tolerated extra is <prefix>-apply as a supplementary member, the session
# harness account, which is never recorded. The group must hold at least one of
# those users: an empty or unrelated group (sgx, crontab...) is never adopted.
# An existing record is left alone. Only main.yml imports this file, after
# names.yml (the getent facts and the derived names it checks).
- name: Record already there
  ansible.builtin.stat: {path: "{{ foundry_root }}/.{{ foundry_prefix }}-owned.json"}
  register: foundry_adopt_stat
  check_mode: false

- name: The accounts the role would have created
  ansible.builtin.set_fact:
    foundry_adopt_all: "{{ foundry_users | map(attribute='name') | map('regex_replace', '^', foundry_prefix ~ '-') | list }}"
    foundry_adopt_names: "{{ foundry_users | map(attribute='name') | map('regex_replace', '^', foundry_prefix ~ '-') | select('in', ansible_facts['getent_passwd']) | sort | list }}"
    foundry_adopt_gid: "{{ (ansible_facts['getent_group'].get(foundry_group) or ['', ''])[1] }}"

- name: Group and users are exactly what the role creates
  ansible.builtin.assert:
    that:
      - foundry_adopt_gid != ''
      - foundry_adopt_names | length > 0
      - ansible_facts['getent_group'][foundry_group][2].split(',') | reject('equalto', '') | difference(foundry_adopt_all + [foundry_prefix ~ '-apply']) | length == 0
      - ansible_facts['getent_passwd'] | dict2items | selectattr('value.2', 'equalto', foundry_adopt_gid) | map(attribute='key') | sort | list == foundry_adopt_names
      - foundry_adopt_names | map('extract', ansible_facts['getent_passwd']) | map(attribute='5') | unique | difference([foundry_shell]) | length == 0
      - foundry_adopt_names | map('extract', ansible_facts['getent_passwd']) | map(attribute='4') | list == foundry_adopt_names | map('regex_replace', '^', foundry_root ~ '/home/') | list
    fail_msg: "Nothing adopted: the group {{ foundry_group }} must exist, hold no member but those users and {{ foundry_prefix }}-apply, be the primary group of at least one and exactly the {{ foundry_prefix }}-<name> users of foundry_users that exist, and those users must have shell {{ foundry_shell }} and home under {{ foundry_root }}/home."
    quiet: true
  when: not foundry_adopt_stat.stat.exists

- name: Record written
  ansible.builtin.copy:
    dest: "{{ foundry_root }}/.{{ foundry_prefix }}-owned.json"
    owner: root
    group: root
    mode: "0600"
    force: false
    content: "{{ {'prefix': foundry_prefix, 'group': {'name': foundry_group, 'gid': foundry_adopt_gid | int}, 'users': dict(foundry_adopt_names | zip(foundry_adopt_names | map('extract', ansible_facts['getent_passwd']) | map(attribute='1') | map('int')))} | to_nice_json }}\n"
  when: not foundry_adopt_stat.stat.exists
"####);
    }

    #[test]
    fn the_prefix_is_checked_before_anything_else() {
        let names = foundry_tasks("names.yml");
        let door = task_named(&names, "The prefix is a short lowercase name and every name derives from it");
        assert_eq!(task_keys(door), ["ansible.builtin.assert", "name"], "no ignore_errors, failed_when or when on the door");
        assert!(that_of(door)[0].contains("match_type='fullmatch'"), "`$` lets a trailing newline through");
        let prefix = foundry_tasks("prefix.yml");
        assert_eq!(prefix[0]["ansible.builtin.import_tasks"].as_str(), Some("names.yml"));
        assert!(task_position(&prefix, "Read the record") < task_position(&prefix, "Ownership of what exists already"));
        assert!(prefix.iter().all(|t| t["ansible.builtin.import_tasks"].as_str() != Some("adopt.yml")), "prefix.yml is shared with teardown and its verify: it never adopts");
        let main = foundry_tasks("main.yml");
        assert_eq!(main[0]["ansible.builtin.import_tasks"].as_str(), Some("names.yml"), "adoption writes under a root that names.yml has checked");
        assert_eq!(main[1]["ansible.builtin.import_tasks"].as_str(), Some("adopt.yml"), "adoption comes before the verdict, in apply only");
        assert_eq!(main[1]["when"].as_str(), Some("foundry_adopt | default(false) | bool"));
        assert_eq!(main[2]["ansible.builtin.import_tasks"].as_str(), Some("prefix.yml"));
        let teardown = foundry_tasks("teardown.yml");
        assert_eq!(teardown[0]["ansible.builtin.assert"]["that"].as_str(), Some("not (foundry_adopt | default(false) | bool)"), "a teardown never adopts");
        assert_eq!(teardown[1]["ansible.builtin.import_tasks"].as_str(), Some("prefix.yml"), "teardown builds paths from the prefix: check it first");
        let verify = yaml(&std::fs::read_to_string(ansible_root().join("playbooks/foundry-teardown-verify.yml")).unwrap());
        assert_eq!(verify[0]["tasks"][0]["ansible.builtin.assert"]["that"].as_str(), Some("not (foundry_adopt | default(false) | bool)"));
        assert_eq!(verify[0]["tasks"][1]["ansible.builtin.import_tasks"].as_str(), Some("../roles/foundry/tasks/prefix.yml"));
        for file in ["prefix.yml", "ownership.yml", "names.yml", "teardown.yml"] {
            assert!(foundry_tasks(file).iter().all(|t| t["ansible.builtin.import_tasks"].as_str() != Some("adopt.yml")), "{file} imports adopt.yml");
        }
    }

    // Apply writes the record teardown relies on, after the group and the users
    // exist (their ids are read back), root-owned and private, and keeps the users
    // it already listed.
    #[test]
    fn apply_writes_the_ownership_record_after_the_group_and_users() {
        let users = foundry_tasks("users.yml");
        let expected = ansible_tasks(r####"---
- name: Numeric id of the foundry group
  ansible.builtin.getent: {database: group}
  check_mode: false

# What teardown may delete is only what this file lists. It keeps the users it
# already had (a name taken out of foundry_users is still ours).
- name: Record of what the role created
  ansible.builtin.copy:
    dest: "{{ foundry_root }}/.{{ foundry_prefix }}-owned.json"
    owner: root
    group: root
    mode: "0600"
    content: "{{ {'prefix': foundry_prefix, 'group': {'name': foundry_group, 'gid': ansible_facts['getent_group'][foundry_group][1] | int}, 'users': (foundry_owned.users | default({})) | combine(dict((foundry_uid | default({})).keys() | map('regex_replace', '^', foundry_prefix ~ '-') | zip((foundry_uid | default({})).values() | map('int')) | list))} | to_nice_json }}\n"
  when: not ansible_check_mode

"####);
        for e in &expected {
            assert_eq!(task_named(&users, e["name"].as_str().unwrap()), e, "`{}` changed", e["name"].as_str().unwrap());
        }
        let at = |n: &str| task_position(&users, n);
        assert!(at("Group foundry") < at("Numeric id of the foundry group"));
        assert!(at("Users, no sudo and no extra groups") < at("Record of what the role created"));
        assert!(at("Uids by name") < at("Record of what the role created"));
        assert!(at("Numeric id of the foundry group") < at("Record of what the role created"));
    }

    // ---- Ownership, run for real with Ansible against a fake `getent` ----
    //
    // The tests below run the role's own task files with a `getent` shim on PATH
    // that prints a fixture, so a group or a user "exists" without touching the
    // machine. They are skipped (loudly) when there is no ansible-playbook:
    // `make setup` in infra/ansible creates it, or point ANSIBLE_PLAYBOOK at one.

    fn ansible_playbook() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("ANSIBLE_PLAYBOOK") {
            return Some(PathBuf::from(p));
        }
        let venv = ansible_root().join(".venv/bin/ansible-playbook");
        venv.exists().then_some(venv)
    }

    struct Play {
        ok: bool,
        out: String,
    }

    // `group` and `passwd` are the lines `getent` would print. `extra` is a JSON
    // object of extra vars. Prefixes used here never exist under /srv.
    fn run_ansible(case: &str, tasks: &str, group: &str, passwd: &str, extra: serde_json::Value, check: bool) -> Option<Play> {
        let Some(bin) = ansible_playbook() else {
            // CI installs ansible-core: there, a missing binary is a failure, never a skip.
            assert!(std::env::var("CI").is_err(), "{case}: CI has no ansible-playbook (install ansible-core, or set ANSIBLE_PLAYBOOK)");
            eprintln!("SKIPPED {case}: no ansible-playbook (run `make setup` in infra/ansible)");
            return None;
        };
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/foundry-ansible").join(case);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("group"), group).unwrap();
        std::fs::write(dir.join("passwd"), passwd).unwrap();
        let shim = format!("#!/bin/sh\ncase \"$1\" in group) cat '{0}/group';; passwd) cat '{0}/passwd';; *) exit 2;; esac\n", dir.display());
        std::fs::write(dir.join("bin/getent"), shim).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join("bin/getent"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let roles = ansible_root().join("roles/foundry");
        let play = format!(
            "- hosts: localhost\n  gather_facts: false\n  vars_files: [{}/defaults/main.yml]\n  tasks:\n{}\n",
            roles.display(),
            tasks.replace("ROLE", &roles.display().to_string())
        );
        std::fs::write(dir.join("play.yml"), play).unwrap();
        let mut cmd = Command::new(bin);
        cmd.current_dir(&dir).args(["-i", "localhost,", "-c", "local", "play.yml", "-e"]).arg(extra.to_string());
        if check {
            cmd.args(["--check", "--diff"]);
        }
        let path = format!("{}:{}", dir.join("bin").display(), std::env::var("PATH").unwrap_or_default());
        let o = cmd
            .env("PATH", path)
            .env("ANSIBLE_HOME", dir.join("home"))
            .env("ANSIBLE_NOCOLOR", "1")
            .env("ANSIBLE_LOCALHOST_WARNING", "False")
            .env("ANSIBLE_INVENTORY_UNPARSED_WARNING", "False")
            .output()
            .expect("ansible-playbook did not start");
        Some(Play { ok: o.status.success(), out: format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) })
    }

    const PREFIX_PLAY: &str = "    - ansible.builtin.import_tasks: ROLE/tasks/prefix.yml\n";

    fn refuses(play: &Option<Play>, why: &str) {
        if let Some(p) = play {
            assert!(!p.ok && p.out.contains(why), "expected a refusal with `{why}`:\n{}", p.out);
        }
    }

    fn passes(play: &Option<Play>) {
        if let Some(p) = play {
            assert!(p.ok, "expected the play to pass:\n{}", p.out);
        }
    }

    // No record exists for these prefixes, so every group below is "not ours".
    #[test]
    fn an_existing_group_the_role_does_not_own_is_refused() {
        // gid >= 1000, a system gid outside the denylist, and a group with members.
        for (case, prefix, group) in [
            ("own-gid1500", "labteam", "labteam:x:1500:\n"),
            ("own-gid994", "sgx", "sgx:x:994:\n"),
            ("own-members", "labteam", "labteam:x:1500:somebody\n"),
        ] {
            let p = run_ansible(case, PREFIX_PLAY, group, "root:x:0:0:root:/root:/bin/bash\n", serde_json::json!({"foundry_prefix": prefix}), false);
            refuses(&p, "Not created by this role");
        }
        // Names that exist as system groups are stopped early, with a readable error.
        for (case, prefix, group) in [("own-crontab", "crontab", "crontab:x:997:\n"), ("own-utmp", "utmp", "utmp:x:43:\n"), ("own-onepassword", "onepassword", "onepassword:x:1001:\n")] {
            let p = run_ansible(case, PREFIX_PLAY, group, "root:x:0:0:root:/root:/bin/bash\n", serde_json::json!({"foundry_prefix": prefix}), false);
            refuses(&p, "well-known system group");
        }
        // Control: a prefix nobody holds goes through.
        let p = run_ansible("own-none", PREFIX_PLAY, "root:x:0:\n", "root:x:0:0:root:/root:/bin/bash\n", serde_json::json!({"foundry_prefix": "labteam"}), false);
        passes(&p);
    }

    #[test]
    fn a_user_of_the_prefix_the_role_does_not_own_is_refused() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\nlabteam-jose:x:1100:100::/home/labteam-jose:/bin/bash\n";
        let p = run_ansible("own-user", PREFIX_PLAY, "root:x:0:\n", passwd, serde_json::json!({"foundry_prefix": "labteam"}), false);
        refuses(&p, "user labteam-jose");
    }

    const OWNERSHIP_PLAY: &str = "    - ansible.builtin.set_fact:\n        ansible_facts:\n          getent_group: \"{{ group_fixture }}\"\n          getent_passwd: \"{{ passwd_fixture }}\"\n    - ansible.builtin.import_tasks: ROLE/tasks/ownership.yml\n";

    fn ownership(case: &str, group: serde_json::Value, passwd: serde_json::Value, record: serde_json::Value, check: bool, extra: serde_json::Value) -> Option<Play> {
        let exists = record.as_object().is_some_and(|r| !r.is_empty());
        let mut vars = serde_json::json!({"foundry_prefix": "labteam", "foundry_owned": record, "foundry_record_stat": {"stat": {"exists": exists}}, "group_fixture": group, "passwd_fixture": passwd, "foundry_users": [{"name": "jose"}]});
        for (k, v) in extra.as_object().unwrap() {
            vars[k] = v.clone();
        }
        run_ansible(case, OWNERSHIP_PLAY, "", "", vars, check)
    }

    fn record(gid: u32, uid: u32) -> serde_json::Value {
        serde_json::json!({"prefix": "labteam", "group": {"name": "labteam", "gid": gid}, "users": {"labteam-jose": uid}})
    }

    fn live(gid: &str, uid: &str) -> (serde_json::Value, serde_json::Value) {
        (serde_json::json!({"labteam": ["x", gid, ""]}), serde_json::json!({"labteam-jose": ["x", uid, gid, "", "/srv/labteam/home/labteam-jose", "/bin/sh"]}))
    }

    #[test]
    fn a_record_that_matches_the_host_lets_the_role_proceed() {
        let (g, u) = live("987", "1002");
        passes(&ownership("rec-match", g, u, record(987, 1002), false, serde_json::json!({})));
        // Nothing exists yet and there is no record: a first apply.
        passes(&ownership("rec-fresh", serde_json::json!({}), serde_json::json!({}), serde_json::json!({}), false, serde_json::json!({})));
    }

    #[test]
    fn a_record_with_the_wrong_id_refuses() {
        let (g, u) = live("987", "1002");
        refuses(&ownership("rec-gid", g.clone(), u.clone(), record(986, 1002), false, serde_json::json!({})), "group labteam");
        refuses(&ownership("rec-uid", g.clone(), u.clone(), record(987, 1003), false, serde_json::json!({})), "user labteam-jose");
        let mut other = record(987, 1002);
        other["prefix"] = "other".into();
        refuses(&ownership("rec-prefix", g.clone(), u.clone(), other, false, serde_json::json!({})), "record of another prefix");
        let mut foreign = record(987, 1002);
        foreign["users"] = serde_json::json!({"labteam-jose": 1002, "root": 0});
        refuses(&ownership("rec-foreign", g, u, foreign, false, serde_json::json!({})), "user root");
        // A record that lists a user whose uid moved is refused even if foundry_users no longer names it.
        let (g, u) = live("987", "1099");
        refuses(&ownership("rec-moved", g, u, record(987, 1002), false, serde_json::json!({"foundry_users": []})), "user labteam-jose");
    }

    #[test]
    fn adopting_only_waives_the_verdict_in_a_dry_run_with_no_record() {
        let (g, u) = live("987", "1002");
        let extra = serde_json::json!({"foundry_adopt": true});
        passes(&ownership("rec-adopt-check", g.clone(), u.clone(), serde_json::json!({}), true, extra.clone()));
        refuses(&ownership("rec-adopt-real", g.clone(), u.clone(), serde_json::json!({}), false, extra.clone()), "Not created by this role");
        refuses(&ownership("rec-check-only", g.clone(), u.clone(), serde_json::json!({}), true, serde_json::json!({})), "Not created by this role");
        // A record that does not match is never forgiven by a dry run: the real run would refuse.
        refuses(&ownership("rec-adopt-badrec", g, u, record(986, 1002), true, extra), "group labteam");
    }

    const ADOPT_PLAY: &str = "    - ansible.builtin.getent: {database: group}\n    - ansible.builtin.getent: {database: passwd}\n    - ansible.builtin.import_tasks: ROLE/tasks/adopt.yml\n";

    // The fixtures reach the role through the `getent` shim, like on a host.
    fn adopt(case: &str, group: serde_json::Value, passwd: serde_json::Value) -> Option<Play> {
        let groups: String = group.as_object().unwrap().iter().map(|(n, v)| format!("{n}:x:{}:{}\n", v[1].as_str().unwrap(), v[2].as_str().unwrap())).collect();
        let users: String = passwd
            .as_object()
            .unwrap()
            .iter()
            .map(|(n, v)| format!("{n}:x:{}:{}:{}:{}:{}\n", v[1].as_str().unwrap(), v[2].as_str().unwrap(), v[3].as_str().unwrap(), v[4].as_str().unwrap(), v[5].as_str().unwrap()))
            .collect();
        let vars = serde_json::json!({"foundry_prefix": "labteam", "foundry_root": root_of(case), "foundry_users": [{"name": "jose"}, {"name": "ana"}]});
        run_ansible(case, ADOPT_PLAY, &groups, &format!("root:x:0:0:root:/root:/bin/bash\n{users}"), vars, true)
    }

    fn account(name: &str, uid: u32, gid: u32, root: &str, shell: &str) -> (String, serde_json::Value) {
        (format!("labteam-{name}"), serde_json::json!(["x", uid.to_string(), gid.to_string(), "", format!("{root}/home/labteam-{name}"), shell]))
    }

    fn fake_host(gid: u32, members: &str, accounts: Vec<(String, serde_json::Value)>) -> (serde_json::Value, serde_json::Value) {
        (serde_json::json!({"labteam": ["x", gid.to_string(), members]}), serde_json::Value::Object(accounts.into_iter().collect()))
    }

    fn root_of(case: &str) -> String {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target/foundry-ansible").join(case).join("root").display().to_string()
    }

    const SHELL: &str = "/usr/local/bin/labteam-shell";

    #[test]
    fn adoption_writes_the_record_only_for_exactly_what_the_role_creates() {
        let case = "adopt-ok";
        let root = root_of(case);
        let (g, u) = fake_host(987, "labteam-ana,labteam-apply", vec![account("jose", 1002, 987, &root, SHELL), account("ana", 1003, 987, &root, SHELL), account("apply", 999, 985, &root, "/usr/sbin/nologin")]);
        let p = adopt(case, g, u);
        passes(&p);
        if let Some(p) = &p {
            let compact: String = p.out.split_whitespace().collect();
            assert!(compact.contains("\"gid\":987") && compact.contains("\"labteam-jose\":1002") && compact.contains("\"labteam-ana\":1003"), "{}", p.out);
            assert!(!compact.contains("labteam-apply\":"), "the harness account must not be recorded:\n{}", p.out);
        }
    }

    #[test]
    fn adoption_refuses_anything_the_role_would_not_have_created() {
        let cases: [(&str, u32, &str, Vec<(&str, u32, u32, &str)>, &str); 7] = [
            ("adopt-empty-group", 994, "", vec![], "Nothing adopted"),
            ("adopt-unrelated-members", 994, "somebody", vec![], "Nothing adopted"),
            ("adopt-member", 987, "labteam-apply,bob", vec![("jose", 1002, 987, SHELL)], "Nothing adopted"),
            ("adopt-extra-primary", 987, "", vec![("jose", 1002, 987, SHELL), ("stranger", 1500, 987, SHELL)], "Nothing adopted"),
            ("adopt-shell", 987, "", vec![("jose", 1002, 987, "/bin/bash")], "Nothing adopted"),
            ("adopt-other-group", 987, "", vec![("jose", 1002, 100, SHELL)], "Nothing adopted"),
            ("adopt-no-group", 0, "", vec![], "Nothing adopted"),
        ];
        for (case, gid, members, accounts, why) in cases {
            let root = root_of(case);
            let accounts = accounts.into_iter().map(|(n, uid, g, sh)| account(n, uid, g, &root, sh)).collect();
            let (mut g, u) = fake_host(gid, members, accounts);
            if gid == 0 {
                g = serde_json::json!({});
            }
            refuses(&adopt(case, g, u), why);
        }
        // A home outside the prefix directory.
        let case = "adopt-home";
        let (g, u) = fake_host(987, "", vec![account("jose", 1002, 987, "/elsewhere", SHELL)]);
        refuses(&adopt(case, g, u), "Nothing adopted");
    }

    // `--list-tasks` of the real playbooks: adoption is a step of foundry-site
    // only. A teardown or a verify that carried it could write the record and
    // delete in the same run.
    fn list_tasks(playbook: &str) -> Option<String> {
        let bin = ansible_playbook()?;
        let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/foundry-ansible/list-home");
        std::fs::create_dir_all(&home).unwrap();
        let inventory = home.join("inventory.json");
        std::fs::write(&inventory, r#"{"all":{"hosts":{"x":{}}}}"#).unwrap();
        let o = Command::new(bin)
            .current_dir(ansible_root())
            .args(["-i"])
            .arg(&inventory)
            .args(["--list-tasks", playbook, "-e", "foundry_adopt=true", "-e", "foundry_disk=/dev/null"])
            .env("ANSIBLE_HOME", home)
            .env("ANSIBLE_NOCOLOR", "1")
            .output()
            .expect("ansible-playbook did not start");
        assert!(o.status.success(), "{playbook}: {}", String::from_utf8_lossy(&o.stderr));
        Some(String::from_utf8_lossy(&o.stdout).into_owned())
    }

    #[test]
    fn adoption_is_part_of_foundry_site_and_of_nothing_else() {
        let Some(site) = list_tasks("playbooks/foundry-site.yml") else {
            assert!(std::env::var("CI").is_err(), "CI has no ansible-playbook");
            eprintln!("SKIPPED adoption_is_part_of_foundry_site_and_of_nothing_else: no ansible-playbook");
            return;
        };
        assert!(site.contains("Record written"), "foundry-site lost its adoption step:\n{site}");
        for pb in ["playbooks/foundry-teardown.yml", "playbooks/foundry-teardown-verify.yml", "playbooks/foundry-verify.yml"] {
            let tasks = list_tasks(pb).unwrap();
            assert!(!tasks.contains("Record written"), "{pb} carries the adoption:\n{tasks}");
        }
        let nobody = "root:x:0:0:root:/root:/bin/bash\n";
        let vars = serde_json::json!({"foundry_prefix": "zzprobe", "foundry_users": [], "foundry_adopt": true});
        refuses(&run_ansible("td-adopt", TEARDOWN_PLAY, "root:x:0:\n", nobody, vars, true), "only for playbooks/foundry-site.yml");
    }

    // The record task of foundry-verify is compared whole: a fixed echo or a
    // dropped non-empty check would still hold the strings the older test looked for.
    #[test]
    fn the_verify_of_the_record_is_pinned_whole() {
        let doc = yaml(&std::fs::read_to_string(ansible_root().join("playbooks/foundry-verify.yml")).unwrap());
        let tasks = doc[0]["tasks"].as_sequence().unwrap();
        let pinned = ansible_tasks(r####"---
- name: The ownership record is root's, private, and names the live group and users
  ansible.builtin.shell:
    cmd: |
      set -e
      f={{ foundry_root }}/.{{ foundry_prefix }}-owned.json
      echo "record-mode=$(stat -c '%a %U' $f)"
      echo "record-gid=$(jq -r .group.gid $f)"
      echo "live-gid=$(getent group {{ foundry_group }} | cut -d: -f3)"
      echo "record-users=$(jq -r '.users | to_entries[] | "\(.key):\(.value)"' $f | sort | tr '\n' ' ')"
      echo "live-users=$(for u in $(jq -r '.users | keys[]' $f); do echo "$u:$(id -u $u)"; done | sort | tr '\n' ' ')"
  register: record
  changed_when: false
  check_mode: false

- name: The record matches the host
  ansible.builtin.assert:
    that:
      - "'record-mode=600 root' in record.stdout_lines"
      - record.stdout_lines[1] | replace('record-gid=', '') == record.stdout_lines[2] | replace('live-gid=', '')
      - record.stdout_lines[3] | replace('record-users=', '') == record.stdout_lines[4] | replace('live-users=', '')
      - record.stdout_lines[3] | replace('record-users=', '') | trim != ''
    fail_msg: "{{ record.stdout_lines }}"
"####);
        for e in &pinned {
            assert_eq!(task_named(tasks, e["name"].as_str().unwrap()), e, "`{}` changed", e["name"].as_str().unwrap());
        }
    }

    const TEARDOWN_PLAY: &str = "    - ansible.builtin.import_tasks: ROLE/tasks/teardown.yml\n";

    #[test]
    fn teardown_without_a_record_refuses_and_with_nothing_left_has_nothing_to_refuse() {
        let nobody = "root:x:0:0:root:/root:/bin/bash\n";
        let vars = serde_json::json!({"foundry_prefix": "zzprobe", "foundry_users": []});
        // A user of the prefix and no record: refused before anything is removed.
        let passwd = format!("{nobody}zzprobe-bob:x:1100:1100::/srv/zzprobe/home/zzprobe-bob:/bin/sh\n");
        refuses(&run_ansible("td-user", TEARDOWN_PLAY, "root:x:0:\n", &passwd, vars.clone(), true), "is missing and the group or users of the prefix exist");
        // The group and no record: refused by the ownership verdict.
        refuses(&run_ansible("td-group", TEARDOWN_PLAY, "zzprobe:x:1700:\n", nobody, vars.clone(), true), "Not created by this role");
        // Control: nothing of the prefix is left, so the second run of a teardown is not refused.
        if let Some(p) = run_ansible("td-none", TEARDOWN_PLAY, "root:x:0:\n", nobody, vars, true) {
            assert!(!p.out.contains("is missing and the group") && !p.out.contains("Not created by this role"), "{}", p.out);
        }
    }

    // Teardown removes the users of one prefix and what the role put around them,
    // nothing else: not /srv, the disk or its mount, zram, oomd, SSH, ufw.
    #[test]
    fn teardown_removes_one_prefix_and_nothing_else() {
        let t = foundry_tasks("teardown.yml");
        assert_eq!(
            task_named(&t, "The users to remove")["ansible.builtin.set_fact"]["foundry_td_users"].as_str().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")),
            Some("{{ ansible_facts['getent_passwd'] | dict2items | selectattr('key', 'in', foundry_owned.users | default({}) | list) | selectattr('value.4', 'match', '^' ~ foundry_root ~ '/home/') | list }}".to_string()),
            "only the users the ownership record lists, with their home under the prefix directory"
        );
        let guard = task_named(&t, "Directories to remove are not mount points");
        assert_eq!(guard["failed_when"].as_str(), Some("foundry_td_mounts.stdout | trim != ''"));
        assert_eq!(cmd_of(guard), "findmnt -rn -o TARGET | awk -v root={{ foundry_root }} '$0 == root || index($0, root \"/\") == 1'");

        let allowed = ["{{ foundry_root }}/", "{{ foundry_shell }}", "/etc/systemd/system/", "{{ item.0.value[4] }}/", "{{ item }}"];
        let mut absent = 0;
        for task in &t {
            let name = task["name"].as_str().unwrap_or_default();
            for module in ["ansible.builtin.file", "ansible.builtin.lineinfile"] {
                let Some(m) = task.get(module) else { continue };
                if m.get("state").and_then(|s| s.as_str()) != Some("absent") {
                    panic!("`{name}` ({module}) does something other than remove");
                }
                absent += 1;
                let path = m.get("path").and_then(|p| p.as_str()).unwrap();
                assert!(allowed.iter().any(|a| path.starts_with(a)) || ["/etc/shells", "{{ item }}"].contains(&path), "`{name}` removes {path}");
                assert_ne!(path, "{{ foundry_mount }}");
                assert!(!path.starts_with("/srv") && !path.starts_with("/etc/ssh") && !path.starts_with("/etc/fstab"), "`{name}` removes {path}");
            }
            let cmd = cmd_of(task);
            for bad in ["mkfs", "umount", "mount ", "swapoff", "zram", "oomd", "ufw", "sshd", "chattr", "rm -rf", "rm -r ", "fstab", "wipefs", "blkid"] {
                assert!(!cmd.contains(bad), "`{name}` runs `{bad}`");
            }
        }
        assert!(absent >= 7, "only {absent} removals");
        for task in &t {
            for module in ["ansible.builtin.copy", "ansible.builtin.template", "ansible.builtin.apt", "ansible.posix.mount", "ansible.builtin.deb822_repository"] {
                assert!(task.get(module).is_none(), "`{}` writes to the host", task["name"].as_str().unwrap_or_default());
            }
        }
        let drop_ins: Vec<&str> = t
            .iter()
            .filter_map(|x| x.get("ansible.builtin.file")?.get("path")?.as_str())
            .filter(|p| p.contains("/etc/systemd/"))
            .collect();
        assert!(!drop_ins.iter().any(|p| p.contains("oomd") || p.contains("zram")), "{drop_ins:?}");
        assert_eq!(drop_ins.len(), 1, "only the per-user drop-in directories are a task of their own: {drop_ins:?}");
        let named = task_named(&t, "Drop-in files of the slices and of the login scopes")["loop"].clone();
        assert_eq!(named.as_sequence().unwrap().len(), 4);
        assert!(named.as_sequence().unwrap().iter().all(|p| p.as_str().unwrap().ends_with("{{ foundry_prefix }}.conf") || p.as_str().unwrap().ends_with("{{ foundry_prefix }}-ops.conf")));
        assert_eq!(
            task_named(&t, "Directories on the data disk")["loop"],
            yaml("[\"{{ foundry_root }}/home\", \"{{ foundry_root }}/tmp\", \"{{ foundry_root }}/shared\"]"),
            "only the three directories of the prefix, never /srv"
        );
        assert_eq!(t.iter().filter(|x| cmd_of(x).contains("rmdir")).count(), 1, "the prefix directory is removed once, last");
        let allow = task_named(&t, "No entry of the users in cron.allow or at.allow");
        assert_eq!(allow["ansible.builtin.lineinfile"], yaml("{path: '{{ item }}', regexp: '^{{ foundry_prefix }}-', state: absent}"), "a broader regexp would erase root and the ops user");
        let managers = task_named(&t, "User managers stopped");
        assert_eq!(managers["ansible.builtin.systemd_service"], yaml("{name: 'user@{{ item.value[1] }}.service', state: stopped}"));
        let rmdir = task_named(&t, "The prefix directory goes only when empty");
        assert_eq!(rmdir["ansible.builtin.command"].as_str(), Some("rmdir {{ foundry_root }}"));
        assert_eq!(rmdir["args"]["removes"].as_str(), Some("{{ foundry_root }}"));
    }

    #[test]
    fn teardown_stops_the_processes_before_it_deletes_and_deletes_the_users_before_their_group_and_shell() {
        let t = foundry_tasks("teardown.yml");
        let at = |n: &str| task_position(&t, n);
        let order = [
            "Directories to remove are not mount points",
            "No linger",
            "User managers stopped",
            "Every process of the users is killed",
            "Rootless Docker state is gone before the home",
            "Crontab and at jobs of the users",
            "Users and their homes",
            "Group",
            "Login shell",
            "Login shell is no longer listed",
            "Drop-ins of each user manager and user slice",
            "Drop-in files of the slices and of the login scopes",
            "Directories on the data disk",
            "The record goes last, after everything it lists",
            "What is left in the prefix directory",
            "Nothing else is in the prefix directory",
            "The prefix directory goes only when empty",
            "systemd reads the units",
        ];
        for pair in order.windows(2) {
            assert!(at(pair[0]) < at(pair[1]), "`{}` must come before `{}`", pair[0], pair[1]);
        }
        let kill = cmd_of(task_named(&t, "Every process of the users is killed"));
        assert!(kill.contains("terminate-user {{ item.key }}") && kill.contains("pkill -KILL -u {{ item.key }}") && kill.contains("exit 1"), "survivors must fail the play:\n{kill}");
        let user = task_named(&t, "Users and their homes");
        assert_eq!(user["ansible.builtin.user"], yaml("{name: '{{ item.key }}', state: absent, remove: true}"));
        assert_eq!(task_named(&t, "Group")["ansible.builtin.group"], yaml("{name: '{{ foundry_group }}', state: absent}"));
        assert_eq!(task_named(&t, "No linger")["args"]["removes"].as_str(), Some("/var/lib/systemd/linger/{{ item.key }}"));
        let docker = task_named(&t, "Rootless Docker state is gone before the home");
        assert_eq!(docker["loop"].as_str(), Some("{{ foundry_td_users | product(['.local/share/docker', '.config/docker', '.config/systemd/user/docker.service']) | list }}"));
    }

    // A second run finds nothing: every task that acts either loops over the
    // users found on the host, or only runs when what it removes exists.

    // The destructive tasks are compared whole, with their `when`, `loop`,
    // `failed_when` and scripts: switching a guard off or changing what a task
    // removes fails here even when the semantic tests above still hold.
    #[test]
    fn the_teardown_tasks_are_pinned_whole() {
        let expected = ansible_tasks(r####"---
# Takes the foundry users, their processes and what the role put on the host
# away, in the opposite order it was built. It never touches /srv itself, the
# data disk and its mount, zram, systemd-oomd (package, service, config), SSH,
# ufw or anything of stage 1. Only the group and the users listed in the
# ownership record (prefix.yml) are removed, each only while its live gid or uid
# is the recorded one; without the record it refuses. Safe to run twice: the second run finds nothing.
- name: Adoption is not part of a teardown
  ansible.builtin.assert:
    that: not (foundry_adopt | default(false) | bool)
    fail_msg: "foundry_adopt=true is only for playbooks/foundry-site.yml; a teardown never writes the ownership record."
    quiet: true

- name: Prefix of every name on the host
  ansible.builtin.import_tasks: prefix.yml

# A second run, after the record went with the rest, finds no group and no
# user of the prefix and has nothing to refuse.
- name: The record is there, or there is nothing of the prefix left to delete
  ansible.builtin.assert:
    that: foundry_record_stat.stat.exists or (foundry_group not in ansible_facts['getent_group'] and ansible_facts['getent_passwd'] | dict2items | selectattr('key', 'match', '^' ~ foundry_prefix ~ '-') | list | length == 0)
    fail_msg: "{{ foundry_root }}/.{{ foundry_prefix }}-owned.json is missing and the group or users of the prefix exist: nothing is deleted without the record of what the role created (for a host built before it, run foundry-site.yml once with -e foundry_adopt=true)."
    quiet: true

- name: The users to remove
  ansible.builtin.set_fact:
    foundry_td_users: >-
      {{ ansible_facts['getent_passwd'] | dict2items
         | selectattr('key', 'in', foundry_owned.users | default({}) | list)
         | selectattr('value.4', 'match', '^' ~ foundry_root ~ '/home/') | list }}

# The session harness (a separate role) lives under <root>/opt and runs as
# <prefix>-apply: this role must not pull it out from under it.
- name: Anything of the harness is gone first
  ansible.builtin.stat: {path: "{{ foundry_root }}/opt"}
  register: foundry_td_harness_dir
  check_mode: false

- name: The harness is not installed
  ansible.builtin.assert:
    that:
      - not foundry_td_harness_dir.stat.exists
      - (foundry_prefix ~ '-apply') not in ansible_facts['getent_passwd']
    fail_msg: "{{ foundry_root }}/opt or the user {{ foundry_prefix }}-apply exists: tear the harness down first with playbooks/foundry-harness-teardown.yml (this role does not remove its pieces)."
    quiet: true

# file: state=absent walks into mounts (it does not stop at a device change):
# nothing at or under the prefix directory may be mounted.
- name: Directories to remove are not mount points
  ansible.builtin.shell:
    cmd: findmnt -rn -o TARGET | awk -v root={{ foundry_root }} '$0 == root || index($0, root "/") == 1'
    executable: /bin/bash
  register: foundry_td_mounts
  changed_when: false
  check_mode: false
  failed_when: foundry_td_mounts.stdout | trim != ''

- name: No linger
  ansible.builtin.command: loginctl disable-linger {{ item.key }}
  args: {removes: "/var/lib/systemd/linger/{{ item.key }}"}
  loop: "{{ foundry_td_users }}"
  loop_control: {label: "{{ item.key }}"}
  when: not ansible_check_mode

- name: User managers stopped
  ansible.builtin.systemd_service:
    name: "user@{{ item.value[1] }}.service"
    state: stopped
  loop: "{{ foundry_td_users }}"
  loop_control: {label: "{{ item.key }}"}
  when: not ansible_check_mode

- name: Every process of the users is killed
  ansible.builtin.shell:
    cmd: |
      loginctl terminate-user {{ item.key }} || true
      pkill -KILL -u {{ item.key }} || true
      for _ in $(seq 20); do pgrep -u {{ item.key }} >/dev/null || exit 0; sleep 0.5; done
      echo "processes of {{ item.key }} survive" >&2; exit 1
    executable: /bin/bash
  loop: "{{ foundry_td_users }}"
  loop_control: {label: "{{ item.key }}"}
  when: not ansible_check_mode

- name: Rootless Docker state is gone before the home
  ansible.builtin.file:
    path: "{{ item.0.value[4] }}/{{ item.1 }}"
    state: absent
  loop: "{{ foundry_td_users | product(['.local/share/docker', '.config/docker', '.config/systemd/user/docker.service']) | list }}"
  loop_control: {label: "{{ item.0.key }}/{{ item.1 }}"}
  when: not ansible_check_mode

- name: Crontab and at jobs of the users
  ansible.builtin.shell:
    cmd: |
      rm -f /var/spool/cron/crontabs/{{ item.key }}
      find /var/spool/cron/atjobs -maxdepth 1 -type f -user {{ item.key }} -delete 2>/dev/null || true
  loop: "{{ foundry_td_users }}"
  loop_control: {label: "{{ item.key }}"}
  when: not ansible_check_mode

- name: Users and their homes
  ansible.builtin.user: {name: "{{ item.key }}", state: absent, remove: true}
  loop: "{{ foundry_td_users }}"
  loop_control: {label: "{{ item.key }}"}
  when: not ansible_check_mode

- name: Group
  ansible.builtin.group: {name: "{{ foundry_group }}", state: absent}
  when: not ansible_check_mode

- name: Login shell
  ansible.builtin.file: {path: "{{ foundry_shell }}", state: absent}

- name: Login shell is no longer listed
  ansible.builtin.lineinfile: {path: /etc/shells, line: "{{ foundry_shell }}", state: absent}

- name: Drop-ins of each user manager and user slice
  ansible.builtin.file:
    path: "/etc/systemd/system/{{ item.1 | replace('UID', item.0.value[1]) }}"
    state: absent
  loop: "{{ foundry_td_users | product(['user@UID.service.d', 'user-UID.slice.d']) | list }}"
  loop_control: {label: "{{ item.0.key }} {{ item.1 }}"}

# The ops login's slice drop-in directory is not ours: only our file goes.
- name: Drop-in files of the slices and of the login scopes
  ansible.builtin.file:
    path: "{{ item }}"
    state: absent
  loop:
    - "/etc/systemd/system/user.slice.d/50-{{ foundry_prefix }}.conf"
    - "/etc/systemd/system/system.slice.d/50-{{ foundry_prefix }}.conf"
    - "/etc/systemd/system/session-.scope.d/50-{{ foundry_prefix }}.conf"
    - "/etc/systemd/system/user-{{ (ansible_facts['getent_passwd'].get(foundry_ops_user) or ['', '0'])[1] }}.slice.d/50-{{ foundry_prefix }}-ops.conf"

- name: No entry of the users in cron.allow or at.allow
  ansible.builtin.lineinfile:
    path: "{{ item }}"
    regexp: "^{{ foundry_prefix }}-"
    state: absent
  loop: [/etc/cron.allow, /etc/at.allow]

- name: Directories on the data disk
  ansible.builtin.file:
    path: "{{ item }}"
    state: absent
  loop:
    - "{{ foundry_root }}/home"
    - "{{ foundry_root }}/tmp"
    - "{{ foundry_root }}/shared"

- name: The record goes last, after everything it lists
  ansible.builtin.file: {path: "{{ foundry_root }}/.{{ foundry_prefix }}-owned.json", state: absent}

- name: What is left in the prefix directory
  ansible.builtin.find: {paths: "{{ foundry_root }}", file_type: any, hidden: true}
  register: foundry_td_left
  check_mode: false

# The directory is never emptied by force: anything else in it is not ours.
- name: Nothing else is in the prefix directory
  ansible.builtin.assert:
    that: foundry_td_left.matched == 0
    fail_msg: "Everything the role created is gone, but {{ foundry_root }} still holds {{ foundry_td_left.files | map(attribute='path') | list }}: it was left in place."
    quiet: true
  when: not ansible_check_mode

- name: The prefix directory goes only when empty
  ansible.builtin.command: rmdir {{ foundry_root }}
  args: {removes: "{{ foundry_root }}"}

- name: systemd reads the units
  ansible.builtin.systemd_service: {daemon_reload: true}
  when: not ansible_check_mode
"####);
        let actual = foundry_tasks("teardown.yml");
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(&expected) {
            assert_eq!(a, e, "teardown task `{}` changed", e["name"].as_str().unwrap_or_default());
        }
        for task in &actual {
            assert!(task.get("ignore_errors").is_none(), "`{}` ignores errors", task["name"].as_str().unwrap_or_default());
            if let Some(f) = task.get("failed_when") {
                let name = task["name"].as_str().unwrap_or_default();
                assert!(name == "Directories to remove are not mount points", "`{name}` has a failed_when ({f:?})");
            }
            let cmd = cmd_of(task);
            for line in cmd.lines().filter(|l| l.trim_start().starts_with("rm ")) {
                assert_eq!(line.trim(), "rm -f /var/spool/cron/crontabs/{{ item.key }}");
            }
        }
    }

    #[test]
    fn teardown_refuses_while_the_harness_is_installed() {
        let t = foundry_tasks("teardown.yml");
        let stat = task_named(&t, "Anything of the harness is gone first");
        assert_eq!(stat["ansible.builtin.stat"]["path"].as_str(), Some("{{ foundry_root }}/opt"));
        let guard = task_named(&t, "The harness is not installed");
        assert_eq!(that_of(guard), ["not foundry_td_harness_dir.stat.exists", "(foundry_prefix ~ '-apply') not in ansible_facts['getent_passwd']"]);
        assert!(guard["ansible.builtin.assert"]["fail_msg"].as_str().unwrap().contains("tear the harness down first with playbooks/foundry-harness-teardown.yml"));
        assert!(task_position(&t, "The harness is not installed") < task_position(&t, "No linger"), "nothing is removed before the guard");
        assert!(task_keys(guard) == ["ansible.builtin.assert", "name"]);
    }

    #[test]
    fn teardown_can_run_twice() {
        let t = foundry_tasks("teardown.yml");
        for task in &t {
            let name = task["name"].as_str().unwrap_or_default();
            if task.get("ansible.builtin.command").is_some() || task.get("ansible.builtin.shell").is_some() {
                let loops_over_found = task["loop"].as_str().is_some_and(|l| l.contains("foundry_td_users"));
                let removes = task.get("args").and_then(|a| a.get("removes")).is_some();
                let reads = task["changed_when"].as_bool() == Some(false);
                assert!(loops_over_found || removes || reads, "`{name}` would run again on a second pass");
            }
            if task.get("ansible.builtin.user").is_some() || task.get("ansible.builtin.systemd_service").is_some() && task["loop"].is_string() {
                assert!(task["loop"].as_str().is_some_and(|l| l.contains("foundry_td_users")), "`{name}` is not driven by the users found");
            }
        }
        let play = yaml(&std::fs::read_to_string(ansible_root().join("playbooks/foundry-teardown.yml")).unwrap());
        assert_eq!(play[0]["become"].as_bool(), Some(true));
        assert_eq!(play[0]["tasks"][0]["ansible.builtin.import_role"], yaml("{name: foundry, tasks_from: teardown.yml}"));
    }

    #[test]
    fn the_teardown_verify_reads_everything_that_teardown_removes() {
        let doc = yaml(&std::fs::read_to_string(ansible_root().join("playbooks/foundry-teardown-verify.yml")).unwrap());
        let tasks = doc[0]["tasks"].as_sequence().unwrap();
        let verdict = tasks.iter().find(|t| t["name"].as_str() == Some("Nothing of the prefix is left and the data disk is mounted")).unwrap();
        let that: Vec<&str> = verdict["ansible.builtin.assert"]["that"].as_sequence().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
        assert_eq!(
            that,
            ["'users=0' in left.stdout_lines", "'group=0' in left.stdout_lines", "'shell=0' in left.stdout_lines", "'shells=0' in left.stdout_lines", "'dropins=0' in left.stdout_lines", "'dirs=0' in left.stdout_lines", "'orphan-slices=0' in left.stdout_lines", "'srv=ext4' in left.stdout_lines"]
        );
        // The read-back script is compared whole, line by line: a `contains`
        // would still pass with a line that always prints `users=0`.
        let pinned = yaml(r####"---
# Reads back that no user, group, shell or drop-in of the prefix is left, and
# that /srv and its mount are still there.
- name: Verify the foundry is gone
  hosts: all
  become: true
  gather_facts: false
  vars_files:
    - ../roles/foundry/defaults/main.yml
  tasks:
    - name: Adoption is not part of a verify
      ansible.builtin.assert:
        that: not (foundry_adopt | default(false) | bool)
        fail_msg: "foundry_adopt=true is only for playbooks/foundry-site.yml; a verify never writes anything."
        quiet: true

    - name: Prefix of every name on the host
      ansible.builtin.import_tasks: ../roles/foundry/tasks/prefix.yml

    - name: What is left
      ansible.builtin.shell:
        cmd: |
          echo "users=$(getent passwd | cut -d: -f1 | grep -c '^{{ foundry_prefix }}-' || true)"
          echo "group=$(getent group {{ foundry_group }} | wc -l)"
          echo "shell=$(test -e {{ foundry_shell }} && echo 1 || echo 0)"
          echo "shells=$(grep -c '^{{ foundry_shell }}$' /etc/shells || true)"
          echo "dropins=$(find /etc/systemd/system \( -name '50-{{ foundry_prefix }}.conf' -o -name '50-{{ foundry_prefix }}-ops.conf' \) | wc -l)"
          echo "dirs=$(ls -d {{ foundry_root }}/home {{ foundry_root }}/tmp {{ foundry_root }}/shared 2>/dev/null | wc -l)"
          echo "orphan-slices=$(for d in /sys/fs/cgroup/user.slice/user-*.slice; do [ -e "$d" ] || continue; u=${d##*/user-}; getent passwd "${u%.slice}" >/dev/null || echo "$d"; done | wc -l)"
          echo "srv=$(findmnt -n -o FSTYPE {{ foundry_mount }})"
        executable: /bin/bash
      register: left
      changed_when: false
      check_mode: false

    - name: Nothing of the prefix is left and the data disk is mounted
      ansible.builtin.assert:
        that:
          - "'users=0' in left.stdout_lines"
          - "'group=0' in left.stdout_lines"
          - "'shell=0' in left.stdout_lines"
          - "'shells=0' in left.stdout_lines"
          - "'dropins=0' in left.stdout_lines"
          - "'dirs=0' in left.stdout_lines"
          - "'orphan-slices=0' in left.stdout_lines"
          - "'srv=ext4' in left.stdout_lines"
        fail_msg: "{{ left.stdout_lines }}"
"####);
        assert_eq!(doc, pinned, "foundry-teardown-verify changed");
        let read = cmd_of(tasks.iter().find(|t| t["name"].as_str() == Some("What is left")).unwrap());
        assert_eq!(read.lines().count(), 8);
    }

    #[test]
    fn the_manifest_offers_teardown_as_the_rollback_of_the_foundry() {
        let m = parse_manifest(&std::fs::read_to_string(ansible_root().join(MANIFEST_FILE)).unwrap()).unwrap();
        let get = |id: &str| m.playbooks.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("no playbook {id}"));
        assert_eq!(get("foundry").rollback.as_deref(), Some("foundry-teardown"));
        assert_eq!(get("foundry").verify.as_deref(), Some("foundry-verify"));
        assert_eq!(get("foundry-teardown").rollback.as_deref(), Some("foundry"));
        assert_eq!(get("foundry-teardown").verify.as_deref(), Some("foundry-teardown-verify"));
        assert_eq!(get("foundry-teardown").file, "playbooks/foundry-teardown.yml");
        assert_eq!(get("foundry-teardown").risk.as_deref(), Some("destructive"), "a change would not ask for the server's name");
        assert_eq!(get("foundry-teardown-verify").risk.as_deref(), Some("read"));
        assert_eq!(get("foundry").risk.as_deref(), Some("change"));
        for id in ["foundry", "foundry-verify", "foundry-teardown", "foundry-teardown-verify"] {
            let prefix = get(id).vars.iter().find(|v| v.name == "foundry_prefix").unwrap_or_else(|| panic!("{id} has no foundry_prefix"));
            assert_eq!(prefix.default.as_ref().and_then(|d| d.as_str()), Some("foundry"));
        }
    }

    // Monthly/on-demand CNPG restore drill must stay read-only against the live
    // postgres cluster, enforce disk headroom before creating temporary storage,
    // recover using backupID + targetName without WAL archiving back to live,
    // and always delete the temporary cluster and PVCs even on failure.
    #[test]
    fn cnpg_restore_drill_is_read_isolated_and_always_cleans_up() {
        let root = ansible_root();
        let m = parse_manifest(&std::fs::read_to_string(root.join(MANIFEST_FILE)).unwrap()).unwrap();
        let drill = m.playbooks.iter().find(|p| p.id == "cnpg-restore-test").expect("missing cnpg-restore-test playbook");
        assert_eq!(drill.risk.as_deref(), Some(RISK_READ), "restore drill must be risk: read");
        assert_eq!(drill.file, "playbooks/cnpg-restore-test.yml");
        assert_eq!(drill.hosts.as_deref(), Some("k8s_control_plane"));
        assert!(drill.become_ && drill.become_password_from.as_deref() == Some("OPS_PASSWORD"));
        let max_disk = drill
            .vars
            .iter()
            .find(|v| v.name == "cnpg_restore_drill_max_disk_percent")
            .and_then(|v| v.default.as_ref())
            .and_then(|v| v.as_u64())
            .expect("missing cnpg_restore_drill_max_disk_percent default");
        assert!(max_disk < 85, "disk limit {max_disk}% would allow starting near kubelet eviction");

        let raw = std::fs::read_to_string(root.join(&drill.file)).unwrap();
        let plays: Vec<serde_yaml::Value> = serde_yaml::from_str(&raw).unwrap();
        assert_eq!(plays.len(), 1);
        let vars = &plays[0]["vars"];
        assert_ne!(vars["cnpg_drill_cluster_name"].as_str(), vars["cnpg_cluster_name"].as_str());

        let top_tasks = plays[0]["tasks"].as_sequence().unwrap();
        let guard = top_tasks[0]
            .get("ansible.builtin.assert")
            .expect("first task must assert drill cluster differs from live cluster");
        assert!(serde_yaml::to_string(&guard["that"]).unwrap().contains("cnpg_drill_cluster_name != cnpg_cluster_name"));

        let drill_block = top_tasks
            .iter()
            .find(|t| t.get("block").is_some())
            .expect("missing block/always around drill execution");
        assert_eq!(drill_block["when"].as_str(), Some("not ansible_check_mode"));
        let always = drill_block["always"].as_sequence().expect("drill block must have an always cleanup section");
        let always_text = serde_yaml::to_string(always).unwrap();
        assert!(always_text.contains("delete cluster {{ cnpg_drill_cluster_name }}"), "always must delete temporary cluster");
        assert!(always_text.contains("delete pvc -l cnpg.io/cluster={{ cnpg_drill_cluster_name }}"), "always must delete temporary PVCs");
        assert!(always_text.contains("CNPG_RESTORE_DRILL_REPORT="), "always must emit structured drill report");

        // Ensure no task ever deletes or archives into the live postgres cluster.
        let all_tasks = ansible_tasks(&raw);
        for task in &all_tasks {
            for mod_name in ["ansible.builtin.command", "ansible.builtin.shell"] {
                if task.get(mod_name).is_some() {
                    assert_eq!(task.get("changed_when").and_then(|v| v.as_bool()), Some(false), "task `{:?}` must set changed_when: false", task["name"]);
                    assert_eq!(task.get("check_mode").and_then(|v| v.as_bool()), Some(false), "task `{:?}` must set check_mode: false", task["name"]);
                }
            }
            let yaml_str = serde_yaml::to_string(task).unwrap();
            assert!(!yaml_str.contains("delete cluster {{ cnpg_cluster_name }}"), "must never delete live cluster");
            assert!(!yaml_str.contains("delete cluster postgres "), "must never delete live postgres cluster");
        }

        assert!(raw.contains("backupID"), "recoveryTarget must pass backupID for barman-cloud plugin");
        assert!(raw.contains("targetName"), "recoveryTarget must pass targetName restore point");
        assert!(raw.contains("barman-cloud.cloudnative-pg.io"), "externalClusters must wire barman-cloud plugin");
        assert!(!raw.contains("isWALArchiver"), "temporary drill cluster must never archive WAL back to live S3 prefix");
        assert!(raw.contains("ContinuousArchiving") && raw.contains("pg_is_in_recovery"), "must verify archiving and recovery promotion");
    }
}
