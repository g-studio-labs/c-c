//! Paquetes de aprovisionamiento (`docs/integrations/provisioning.md` §7):
//! empaquetar lo que git tiene de una carpeta, y bajar una versión a una copia
//! privada de usar y tirar para ensayarla y correrla.
//!
//! Nada de aquí habla con cac: recibe y devuelve bytes. Quién pide qué vive en
//! `provision_cli.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::ansible;
use crate::host;

pub const MODE_FILE: &str = "644";
pub const MODE_EXECUTABLE: &str = "755";
pub const MODE_LINK: &str = "link";

const REQUIREMENTS: &str = "requirements.txt";
const COLLECTIONS: &str = "requirements.yml";
pub const VENV: &str = ".venv";
/// Marca de la carpeta de una corrida: dice de qué proceso es.
pub const OWNER_FILE: &str = "cac-package-run";

const MAX_DOWNLOAD: usize = 12 << 20;
const MAX_TOTAL: u64 = 10 << 20;
const MAX_FILE: u64 = 2 << 20;
const MAX_ENTRIES: usize = 2000;

/// Una entrada de una versión, como la lista `files` de cac.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Entry {
    pub path: String,
    pub mode: String,
    #[serde(default)]
    pub sha256: String,
    /// El destino, si es un enlace.
    #[serde(default)]
    pub target: Option<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// El hash de §7.3.
pub fn package_hash(files: &[Entry]) -> String {
    let mut sorted: Vec<&Entry> = files.iter().collect();
    sorted.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    let mut h = Sha256::new();
    for f in sorted {
        h.update(format!("{} {} {}\n", f.mode, f.sha256, f.path).as_bytes());
    }
    hex(&h.finalize())
}

/// Una ruta relativa que se queda dentro, con las reglas del servidor.
fn safe_path(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 400
        && !name.contains('\\')
        && !name.chars().any(char::is_control)
        && name.split('/').all(|s| !s.is_empty() && s != "." && s != ".." && s.len() <= 255)
}

// ─── Empaquetar ───────────────────────────────────────────────────────────────

/// Los patrones de `exclude`: con `/` en medio se comparan desde la raíz; sin
/// ella, contra cada nombre. Una carpeta que casa se lleva lo de dentro.
pub fn excluded(file: &str, patterns: &[String]) -> bool {
    let segs: Vec<&str> = file.split('/').collect();
    patterns.iter().any(|pattern| {
        let dir_only = pattern.ends_with('/');
        let pattern = pattern.strip_suffix('/').unwrap_or(pattern);
        let anchored = pattern.contains('/');
        let last = if dir_only { segs.len() - 1 } else { segs.len() };
        (0..last).any(|i| {
            let candidate = if anchored { segs[..=i].join("/") } else { segs[i].to_string() };
            glob(pattern.as_bytes(), candidate.as_bytes())
        })
    })
}

/// `*` y `?`, sin cruzar `/`.
fn glob(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut back: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == b'*' {
            back = Some((p, t));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == text[t] || (pattern[p] == b'?' && text[t] != b'/')) {
            p += 1;
            t += 1;
        } else if let Some((star, from)) = back.filter(|(_, from)| text[*from] != b'/') {
            p = star + 1;
            t = from + 1;
            back = Some((star, from + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == b'*')
}

/// Lo que nunca se sube, diga lo que diga el manifiesto.
fn never_packed(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let mut segs: Vec<&str> = lower.split('/').collect();
    let base = segs.pop().unwrap_or_default();
    if segs.iter().chain([&base]).any(|s| *s == ".git" || *s == VENV) {
        return true;
    }
    let example = [".env.example", ".env.sample", ".env.template"].contains(&base);
    !example && (base.ends_with(".env") || base.starts_with(".env."))
}

#[derive(Debug)]
pub struct Packed {
    pub files: Vec<(Entry, Vec<u8>)>,
    pub commit: String,
    pub repo: String,
    /// Lo que git tiene y no se sube.
    pub left_out: Vec<String>,
}

impl Packed {
    pub fn entries(&self) -> Vec<Entry> {
        self.files.iter().map(|(e, _)| e.clone()).collect()
    }
    pub fn size(&self) -> usize {
        self.files.iter().map(|(_, c)| c.len()).sum()
    }
}

fn git(folder: &Path, args: &[&str], input: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut cmd = host::command("git");
    cmd.arg("-C").arg(folder).args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = cmd.spawn().map_err(|e| format!("git: {e}"))?;
    let writer = input.map(|bytes| {
        let mut stdin = child.stdin.take().expect("piped");
        std::thread::spawn(move || stdin.write_all(&bytes))
    });
    let out = child.wait_with_output().map_err(|e| format!("git: {e}"))?;
    if let Some(w) = writer {
        let _ = w.join();
    }
    if !out.status.success() {
        return Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

/// `git status` de la carpeta, una línea por cambio.
fn pending_changes(folder: &Path) -> Result<Vec<String>, String> {
    let out = git(folder, &["status", "--porcelain", "-z", "--untracked-files=all", "--", "."], None)?;
    let text = String::from_utf8_lossy(&out);
    let mut records = text.split('\0').filter(|r| r.len() > 3);
    let mut changes = Vec::new();
    while let Some(r) = records.next() {
        changes.push(r.to_string());
        // Un renombrado trae el nombre de antes en el registro siguiente.
        if r.starts_with('R') || r.starts_with('C') {
            records.next();
        }
    }
    Ok(changes)
}

/// El remoto sin usuario ni contraseña: cac no guarda un `repo` con ellos.
pub fn clean_remote(url: &str) -> String {
    let url = url.trim();
    if let Some((scheme, rest)) = url.split_once("://") {
        let (authority, path) = rest.split_once('/').map(|(a, p)| (a, format!("/{p}"))).unwrap_or((rest, String::new()));
        let host = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
        return format!("{scheme}://{host}{path}");
    }
    match url.rsplit_once('@') {
        Some((user, rest)) if user.contains(':') => rest.to_string(),
        _ => url.to_string(),
    }
}

/// Lo que se publicaría de `folder`: **lo que git tiene en `HEAD`**, no lo que
/// haya en el disco. Con cambios sin guardar no se empaqueta.
pub fn collect(folder: &Path) -> Result<Packed, String> {
    let changes = pending_changes(folder)?;
    if !changes.is_empty() {
        let shown = changes.iter().take(30).cloned().collect::<Vec<_>>().join("\n  ");
        let more = changes.len().saturating_sub(30);
        let more = if more > 0 { format!("\n  … and {more} more") } else { String::new() };
        return Err(format!("the folder has changes that are not committed; commit or remove them first:\n  {shown}{more}"));
    }
    let commit = String::from_utf8_lossy(&git(folder, &["rev-parse", "HEAD"], None)?).trim().to_string();
    let repo = git(folder, &["remote", "get-url", "origin"], None)
        .map(|o| clean_remote(&String::from_utf8_lossy(&o)))
        .unwrap_or_default();

    // Dentro de una subcarpeta, `ls-tree` da sólo lo suyo y con rutas relativas.
    let tree = git(folder, &["ls-tree", "-r", "-z", "HEAD"], None)?;
    let mut listed: Vec<(String, String, String)> = Vec::new();
    for record in tree.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let record = std::str::from_utf8(record).map_err(|_| "a file name is not UTF-8".to_string())?;
        let (meta, path) = record.split_once('\t').ok_or("unexpected git ls-tree output")?;
        let mut meta = meta.split(' ');
        let (mode, kind, sha) = (meta.next().unwrap_or(""), meta.next().unwrap_or(""), meta.next().unwrap_or(""));
        if kind != "blob" {
            return Err(format!("`{path}` is a submodule: a package carries only files and links"));
        }
        listed.push((mode.to_string(), sha.to_string(), path.to_string()));
    }
    if !listed.iter().any(|(_, _, p)| p == ansible::MANIFEST_FILE) {
        return Err(format!("{} is not committed in {}", ansible::MANIFEST_FILE, folder.display()));
    }

    let manifest_sha = &listed.iter().find(|(_, _, p)| p == ansible::MANIFEST_FILE).expect("checked above").1;
    let manifest = git(folder, &["cat-file", "blob", manifest_sha], None)?;
    let manifest = String::from_utf8(manifest).map_err(|_| format!("{} is not UTF-8", ansible::MANIFEST_FILE))?;
    ansible::parse_manifest(&manifest)?;
    let patterns = exclude_patterns(&manifest)?;

    let (kept, left): (Vec<_>, Vec<_>) = listed.into_iter().partition(|(_, _, p)| !never_packed(p) && !excluded(p, &patterns));
    let request: String = kept.iter().map(|(_, sha, _)| format!("{sha}\n")).collect();
    let blobs = git(folder, &["cat-file", "--batch"], Some(request.into_bytes()))?;

    let mut rest = blobs.as_slice();
    let mut files = Vec::with_capacity(kept.len());
    for (mode, _, path) in kept {
        let header_end = rest.iter().position(|b| *b == b'\n').ok_or("unexpected git cat-file output")?;
        let size: usize = std::str::from_utf8(&rest[..header_end])
            .ok()
            .and_then(|h| h.rsplit(' ').next())
            .and_then(|s| s.parse().ok())
            .ok_or("unexpected git cat-file output")?;
        let content = rest.get(header_end + 1..header_end + 1 + size).ok_or("unexpected git cat-file output")?.to_vec();
        rest = &rest[header_end + 2 + size..];
        let mode = match mode.as_str() {
            "120000" => MODE_LINK,
            "100755" => MODE_EXECUTABLE,
            _ => MODE_FILE,
        };
        let target = (mode == MODE_LINK).then(|| String::from_utf8_lossy(&content).into_owned());
        files.push((Entry { path, mode: mode.into(), sha256: sha256_hex(&content), target }, content));
    }
    files.sort_by(|a, b| a.0.path.as_bytes().cmp(b.0.path.as_bytes()));
    Ok(Packed { files, commit, repo, left_out: left.into_iter().map(|(_, _, p)| p).collect() })
}

fn exclude_patterns(manifest: &str) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Excludes {
        #[serde(default)]
        exclude: Vec<String>,
    }
    serde_yaml::from_str::<Excludes>(manifest)
        .map(|m| m.exclude)
        .map_err(|e| format!("{}: {e}", ansible::MANIFEST_FILE))
}

/// El `tar.gz` que se sube. cac lo reconstruye: aquí sólo importan el
/// contenido, las rutas, el bit de ejecución y los enlaces.
pub fn archive(packed: &Packed) -> Result<Vec<u8>, String> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut tar = tar::Builder::new(gz);
    for (entry, content) in &packed.files {
        let mut header = tar::Header::new_gnu();
        header.set_mtime(0);
        let written = if entry.mode == MODE_LINK {
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            tar.append_link(&mut header, &entry.path, entry.target.as_deref().unwrap_or_default())
        } else {
            header.set_entry_type(tar::EntryType::Regular);
            header.set_size(content.len() as u64);
            header.set_mode(if entry.mode == MODE_EXECUTABLE { 0o755 } else { 0o644 });
            tar.append_data(&mut header, &entry.path, content.as_slice())
        };
        written.map_err(|e| format!("{}: {e}", entry.path))?;
    }
    tar.into_inner().and_then(|gz| gz.finish()).map_err(|e| e.to_string())
}

// ─── Extraer y comprobar ──────────────────────────────────────────────────────

/// El destino de un enlace, si se queda dentro y no pasa por otro enlace.
fn link_stays_inside(name: &str, target: &str, links: &BTreeSet<&str>, all: &[&str]) -> bool {
    if target.is_empty() || target.starts_with('/') || target.contains('\\') || target.chars().any(char::is_control) {
        return false;
    }
    let mut at: Vec<&str> = name.split('/').collect();
    at.pop();
    for seg in target.trim_end_matches('/').split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if at.pop().is_none() {
                    return false;
                }
            }
            _ => {
                at.push(seg);
                if links.contains(at.join("/").as_str()) {
                    return false;
                }
            }
        }
    }
    let dest = at.join("/");
    let inside = format!("{dest}/");
    !dest.is_empty()
        && !name.starts_with(&inside)
        && all.iter().any(|p| *p == dest || p.starts_with(&inside))
}

/// Extrae un `tar.gz` de cac en `dir`, que tiene que estar vacía. Cualquier
/// cosa fuera de las reglas de §7.3 es un error.
pub fn extract(archive: &[u8], dir: &Path) -> Result<(), String> {
    if archive.len() > MAX_DOWNLOAD {
        return Err("the package is larger than a package can be".into());
    }
    if std::fs::read_dir(dir).map_err(|e| e.to_string())?.next().is_some() {
        return Err("the folder to extract into is not empty".into());
    }
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    let mut files: BTreeMap<String, (bool, Vec<u8>)> = BTreeMap::new();
    let mut links: BTreeMap<String, String> = BTreeMap::new();
    let mut total = 0u64;
    for entry in tar.entries().map_err(|e| format!("not a tar.gz: {e}"))? {
        let mut entry = entry.map_err(|e| format!("not a tar.gz: {e}"))?;
        let name = std::str::from_utf8(&entry.path_bytes()).map_err(|_| "a path is not UTF-8".to_string())?.to_string();
        if !safe_path(&name) || name.split('/').any(|s| s.eq_ignore_ascii_case(".git") || s.eq_ignore_ascii_case(VENV)) {
            return Err(format!("unsafe path in the package: {name:?}"));
        }
        if files.contains_key(&name) || links.contains_key(&name) {
            return Err(format!("`{name}` is twice in the package"));
        }
        if files.len() + links.len() >= MAX_ENTRIES {
            return Err("the package has too many entries".into());
        }
        match entry.header().entry_type() {
            tar::EntryType::Regular => {
                let executable = entry.header().mode().map_err(|e| e.to_string())? & 0o111 != 0;
                let mut content = Vec::new();
                (&mut entry).take(MAX_FILE + 1).read_to_end(&mut content).map_err(|e| e.to_string())?;
                total += content.len() as u64;
                if content.len() as u64 > MAX_FILE || total > MAX_TOTAL {
                    return Err("the package is larger than a package can be".into());
                }
                files.insert(name, (executable, content));
            }
            tar::EntryType::Symlink => {
                let target = entry
                    .link_name_bytes()
                    .and_then(|t| std::str::from_utf8(&t).ok().map(str::to_string))
                    .ok_or_else(|| format!("`{name}` is a link with no readable target"))?;
                links.insert(name, target);
            }
            _ => return Err(format!("`{name}` is neither a file nor a link")),
        }
    }

    // Un fichero no puede colgar de otro fichero ni de un enlace.
    for name in files.keys().chain(links.keys()) {
        let segs: Vec<&str> = name.split('/').collect();
        for i in 1..segs.len() {
            let parent = segs[..i].join("/");
            if files.contains_key(&parent) || links.contains_key(&parent) {
                return Err(format!("`{name}` is inside something that is not a folder"));
            }
        }
    }
    let link_names: BTreeSet<&str> = links.keys().map(String::as_str).collect();
    let all: Vec<&str> = files.keys().chain(links.keys()).map(String::as_str).collect();
    if let Some((name, _)) = links.iter().find(|(n, t)| !link_stays_inside(n, t, &link_names, &all)) {
        return Err(format!("the link `{name}` leaves the package or goes through another link"));
    }

    // Los ficheros primero: nada se escribe a través de un enlace.
    let parent_of = |name: &str| -> Result<PathBuf, String> {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap_or(dir)).map_err(|e| format!("{name}: {e}"))?;
        Ok(path)
    };
    for (name, (executable, content)) in &files {
        let path = parent_of(name)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(if *executable { 0o700 } else { 0o600 });
        }
        options.open(&path).and_then(|mut f| f.write_all(content)).map_err(|e| format!("{name}: {e}"))?;
    }
    #[cfg(unix)]
    for (name, target) in &links {
        std::os::unix::fs::symlink(target, parent_of(name)?).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

/// Cada entrada de la lista sigue siendo lo que era: contenido, modo y destino.
/// Se pregunta justo antes de cada ensayo y ejecución.
pub fn verify(dir: &Path, files: &[Entry]) -> Result<(), String> {
    let changed = |e: &Entry| format!("`{}` is not what the package says: nothing runs", e.path);
    for e in files {
        if !safe_path(&e.path) {
            return Err(changed(e));
        }
        let path = dir.join(&e.path);
        // Ni un enlace puesto en una carpeta intermedia.
        let mut parent = dir.to_path_buf();
        for seg in e.path.split('/').rev().skip(1).collect::<Vec<_>>().into_iter().rev() {
            parent.push(seg);
            if !std::fs::symlink_metadata(&parent).map_err(|_| changed(e))?.is_dir() {
                return Err(changed(e));
            }
        }
        let meta = std::fs::symlink_metadata(&path).map_err(|_| changed(e))?;
        if e.mode == MODE_LINK {
            let target = std::fs::read_link(&path).map_err(|_| changed(e))?;
            let target = target.to_str().ok_or_else(|| changed(e))?;
            if e.target.as_deref().is_some_and(|t| t != target) || sha256_hex(target.as_bytes()) != e.sha256 {
                return Err(changed(e));
            }
            continue;
        }
        if !meta.is_file() {
            return Err(changed(e));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if (meta.permissions().mode() & 0o100 != 0) != (e.mode == MODE_EXECUTABLE) {
                return Err(changed(e));
            }
        }
        if sha256_hex(&std::fs::read(&path).map_err(|_| changed(e))?) != e.sha256 {
            return Err(changed(e));
        }
    }
    Ok(())
}

// ─── La copia de una corrida ──────────────────────────────────────────────────

fn default_root() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .ok_or("no home folder to keep the package in")?;
    Ok(base.join("cac").join("packages"))
}

#[cfg(test)]
thread_local! {
    /// Las pruebas no escriben en la caché de la persona.
    pub(crate) static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

pub fn root() -> Result<PathBuf, String> {
    #[cfg(test)]
    if let Some(p) = TEST_ROOT.with(|p| p.borrow().clone()) {
        return Ok(p);
    }
    default_root()
}

fn private_dir(path: &Path) -> Result<(), String> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn alive(pid: u32) -> bool {
    host::command("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(true)
}

/// Si algún grupo apuntado en la carpeta (`group-<pid>`) sigue vivo, o algún
/// proceso la nombra: un trabajador de Ansible puede sobrevivir a su grupo.
fn in_use(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    let marked = entries.flatten().any(|e| {
        e.file_name()
            .to_str()
            .and_then(|n| n.strip_prefix("group-"))
            .and_then(|p| p.parse().ok())
            .is_some_and(ansible::group_alive)
    });
    marked || named_by_a_process(dir)
}

fn named_by_a_process(dir: &Path) -> bool {
    let needle = dir.to_string_lossy().into_owned();
    host::command("ps")
        .args(["-A", "-ww", "-o", "args="])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).contains(&needle))
        .unwrap_or(true)
}

/// Las carpetas `run-<pid>-<uuid>` de una raíz, con su pid. Lo demás no es
/// nuestro.
fn run_dirs(root: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let pid = name.strip_prefix("run-")?.split('-').next()?.parse().ok()?;
            Some((pid, e.path()))
        })
        .collect()
}

/// Borra lo que dejaron corridas que se cortaron: ni su proceso ni el Ansible
/// que lanzaron siguen vivos.
pub fn remove_leftovers(root: &Path) {
    for (pid, dir) in run_dirs(root) {
        if pid != std::process::id() && !alive(pid) && !in_use(&dir) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Las raíces con carpetas de corridas: las copias de paquetes y lo que escribe
/// cada ejecución de Ansible.
fn run_roots() -> Vec<PathBuf> {
    match root() {
        Ok(packages) => vec![packages.with_file_name("ansible-runs"), packages],
        Err(_) => vec![std::env::temp_dir().join("cac-ansible-runs")],
    }
}

pub(crate) fn sweep() {
    for root in run_roots() {
        remove_leftovers(&root);
    }
}

/// Lo de este proceso, justo antes de salir sin soltar nada.
pub(crate) fn remove_own() {
    for root in run_roots() {
        for (pid, dir) in run_dirs(&root) {
            if pid == std::process::id() && !in_use(&dir) {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

fn run_dir_in(root: &Path) -> Result<PathBuf, String> {
    private_dir(root)?;
    let dir = root.join(format!("run-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
    private_dir(&dir)?;
    Ok(dir)
}

/// La carpeta de lo que escribe una ejecución de Ansible.
pub(crate) fn new_run_dir() -> Result<PathBuf, String> {
    run_dir_in(&run_roots()[0])
}

/// La carpeta de la corrida, si `project` es la copia de un paquete.
pub(crate) fn workspace_of(project: &Path) -> Option<PathBuf> {
    project.parent().filter(|p| p.join(OWNER_FILE).is_file()).map(Path::to_path_buf)
}

/// Una configuración vacía para el paquete que no trae la suya: sin ella
/// Ansible buscaría la de la persona.
const EMPTY_CONFIG: &str = "empty.cfg";

/// La carpeta privada de una corrida. Se borra al soltarla.
#[derive(Debug)]
pub struct Workspace {
    base: PathBuf,
}

impl Workspace {
    pub fn create() -> Result<Self, String> {
        sweep();
        let ws = Workspace { base: run_dir_in(&root()?)? };
        private_dir(&ws.project())?;
        std::fs::write(ws.base.join(OWNER_FILE), std::process::id().to_string()).map_err(|e| e.to_string())?;
        std::fs::write(ws.base.join(EMPTY_CONFIG), "").map_err(|e| e.to_string())?;
        Ok(ws)
    }

    /// Donde se extrae el paquete.
    pub fn project(&self) -> PathBuf {
        self.base.join("copy")
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// Lo que Ansible tiene que ver distinto en la copia de un paquete: su
/// `ansible.cfg` y no el que traiga el entorno de la persona, y las collections
/// instaladas en ella.
pub fn ansible_env(project: &Path) -> Vec<(String, String)> {
    let Some(workspace) = workspace_of(project) else {
        return Vec::new();
    };
    let cfg = project.join("ansible.cfg");
    let text = std::fs::read_to_string(&cfg).unwrap_or_default();
    let used = if cfg.is_file() { cfg } else { workspace.join(EMPTY_CONFIG) };
    let mut env = vec![("ANSIBLE_CONFIG".to_string(), used.to_string_lossy().into_owned())];
    let sets_collections = text.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("collections_path")
    });
    if !sets_collections {
        env.push(("ANSIBLE_COLLECTIONS_PATH".into(), project.join("collections").to_string_lossy().into_owned()));
    }
    env
}

/// Instala en la copia lo que piden sus ficheros de requisitos. Si algo falla
/// no se corre nada: **nunca** con el Ansible del sistema.
pub fn install_dependencies(project: &Path) -> Result<(), String> {
    let python = ansible::find_program("python3").ok_or("python3 is needed to run a package")?;
    let step = |program: &Path, args: &[&str]| -> Result<(), String> {
        let mut cmd = host::command(program);
        cmd.args(args)
            .current_dir(project)
            .envs(ansible_env(project))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Registrado como una ejecución: cortar también para la instalación.
        let marks: Vec<PathBuf> = workspace_of(project).into_iter().collect();
        let (id, child) = ansible::spawn_tracked(&mut cmd, &marks).map_err(|e| format!("{}: {e}", program.display()))?;
        let out = child.wait_with_output();
        if ansible::finish_tracked(&id) {
            return Err("interrupted".into());
        }
        let out = out.map_err(|e| format!("{}: {e}", program.display()))?;
        if out.status.success() {
            return Ok(());
        }
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let lines: Vec<&str> = text.lines().collect();
        Err(format!(
            "installing the package's dependencies failed ({} {}):\n{}",
            program.file_name().and_then(|n| n.to_str()).unwrap_or(""),
            args.join(" "),
            lines[lines.len().saturating_sub(15)..].join("\n")
        ))
    };
    if !project.join(REQUIREMENTS).is_file() {
        return Err(format!("the package has no {REQUIREMENTS}"));
    }
    // `-I`: un `venv.py` en la raíz del paquete no se importa.
    step(Path::new(&python), &["-I", "-m", "venv", VENV])?;
    let bin = project.join(VENV).join("bin");
    // Sólo ruedas: compilar un paquete correría su `setup.py` antes de que
    // nadie haya aprobado nada.
    step(&bin.join("pip"), &["install", "--disable-pip-version-check", "--only-binary=:all:", "-r", REQUIREMENTS])?;
    if let Ok(text) = std::fs::read_to_string(project.join(COLLECTIONS)) {
        let doc: serde_yaml::Value = serde_yaml::from_str(&text).map_err(|e| format!("{COLLECTIONS}: {e}"))?;
        let galaxy = bin.join("ansible-galaxy");
        let roles_only = doc.is_sequence();
        if !roles_only && doc.get("collections").is_some() {
            step(&galaxy, &["collection", "install", "-r", COLLECTIONS, "-p", "./collections"])?;
        }
        if roles_only || doc.get("roles").is_some() {
            step(&galaxy, &["role", "install", "-r", COLLECTIONS, "-p", "./roles"])?;
        }
    }
    if !bin.join("ansible-playbook").is_file() {
        return Err("the package's requirements installed no ansible-playbook: nothing runs".into());
    }
    Ok(())
}

// ─── Desde las apps ───────────────────────────────────────────────────────────

/// La copia comprobada de una versión: la lista tiene que dar el hash fijado, y
/// lo extraído ser la lista y nada más.
pub fn open(files: &[Entry], hash: &str, archive: &[u8]) -> Result<Workspace, String> {
    if hash.is_empty() || package_hash(files) != hash {
        return Err("the package's file list does not match the hash the config pins: nothing runs".into());
    }
    let workspace = Workspace::create()?;
    let dir = workspace.project();
    extract(archive, &dir)?;
    verify(&dir, files)?;
    if count_entries(&dir)? != files.len() {
        return Err("the package carries files its list does not name: nothing runs".into());
    }
    Ok(workspace)
}

fn count_entries(dir: &Path) -> Result<usize, String> {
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

/// Las copias que una app tiene preparadas, por su carpeta. La app corre varios
/// pasos sobre la misma (huecos, ensayo, verificación) y la suelta al acabar.
static PREPARED: std::sync::Mutex<BTreeMap<PathBuf, (Workspace, Vec<Entry>)>> = std::sync::Mutex::new(BTreeMap::new());

fn prepared() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, (Workspace, Vec<Entry>)>> {
    PREPARED.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// El manifiesto de una versión, para saber qué variables pide: comprueba lo
/// bajado, no instala nada y no deja copia.
pub fn read_manifest(files: &[Entry], hash: &str, archive: &[u8]) -> Result<crate::ansible::Manifest, String> {
    let workspace = open(files, hash, archive)?;
    crate::ansible::require_manifest(&workspace.project().to_string_lossy())
}

/// Deja una versión lista para correr y contesta su carpeta.
pub fn prepare(files: &[Entry], hash: &str, archive: &[u8]) -> Result<String, String> {
    if cfg!(windows) {
        return Err("Ansible doesn't run on Windows".into());
    }
    prepare_with(files, hash, archive, install_dependencies)
}

fn prepare_with(files: &[Entry], hash: &str, archive: &[u8], install: impl FnOnce(&Path) -> Result<(), String>) -> Result<String, String> {
    let workspace = open(files, hash, archive)?;
    let dir = workspace.project();
    install(&dir)?;
    prepared().insert(dir.clone(), (workspace, files.to_vec()));
    Ok(dir.to_string_lossy().into_owned())
}

/// Borra la copia.
pub fn release(dir: &str) {
    prepared().remove(Path::new(dir));
}

/// Justo antes de correr: si `dir` es una copia preparada, sigue siendo la
/// versión. `false`: es una carpeta cualquiera.
pub fn check_prepared(dir: &str) -> Result<bool, String> {
    match prepared().get(Path::new(dir)) {
        Some((_, files)) => verify(Path::new(dir), files).map(|()| true),
        None => Ok(false),
    }
}

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
mod tests;
