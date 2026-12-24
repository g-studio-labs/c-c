//! La liga local de una carpeta o un repo con un espacio de cac
//! (command-and-control-760).
//!
//! El repo de un cliente no puede atarse en cac (la App no está instalada en
//! su organización) y la carpeta desde la que se trabaja puede no ser un repo.
//! La liga vive en un fichero de la persona, nunca dentro del repo del cliente,
//! y sólo lleva rutas, `owner/name` e ids de espacio: ningún token. Un repo
//! atado en cac sigue mandando.
//!
//! Los hooks (`cac_hooks.py`) leen el mismo fichero con las mismas reglas; los
//! casos que las dos partes corren están en `.claude/hooks/link_cases.json`.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

pub const ENV_FILE: &str = "CAC_LINKS_FILE";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    pub space_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_name: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    links: Vec<Link>,
}

/// Dónde se trabaja: la carpeta, la raíz de su checkout, la del checkout
/// principal (otra si es un worktree) y el repo de GitHub. Vacío = no hay.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Place {
    pub dir: String,
    #[serde(default)]
    pub root: String,
    #[serde(default)]
    pub main: String,
    #[serde(default)]
    pub repo: String,
    /// El checkout tiene algún remoto: es un proyecto aparte de la carpeta que
    /// lo contiene.
    #[serde(default)]
    pub remote: bool,
    /// Hay señales de un repo y git no pudo decir cuál es ni si tiene remoto.
    #[serde(default)]
    pub unclear: bool,
}

/// La liga que vale y, si no vale ninguna, la de arriba que queda por confirmar.
#[derive(Debug, Default)]
pub struct Found {
    pub link: Option<Link>,
    pub above: Option<Link>,
}

fn links_path_in(os: &str, env: &dyn Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    if let Some(file) = env(ENV_FILE) {
        return Some(file);
    }
    let base = if os == "windows" {
        env("APPDATA")?
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|home| home.join(".config")))?
    };
    Some(base.join("cac").join("links.json"))
}

#[cfg(not(test))]
pub fn links_path() -> Option<PathBuf> {
    links_path_in(std::env::consts::OS, &|name| {
        std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
    })
}

// Las pruebas no leen nunca el fichero de la máquina donde corren: cada una
// pone el suyo, en su hilo.
#[cfg(test)]
thread_local! {
    pub static TEST_FILE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub fn links_path() -> Option<PathBuf> {
    TEST_FILE.with(|f| f.borrow().clone())
}

/// Sin fichero no hay ligas; uno que no se entiende se dice, y no se pisa.
pub fn load(path: &Path) -> Result<Vec<Link>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("Could not read {}: {e}", path.display())),
    };
    serde_json::from_str::<File>(&text)
        .map(|file| file.links)
        .map_err(|e| format!("{} is not a links file ({e}); fix or delete it", path.display()))
}

pub fn save(path: &Path, links: &[Link]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Could not write {}: {e}", path.display());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    let file = File { version: 1, links: links.to_vec() };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())? + "\n";
    let tmp = path.with_extension("cac-tmp");
    std::fs::write(&tmp, text).map_err(fail)?;
    std::fs::rename(&tmp, path).map_err(fail)
}

/// La ruta de verdad, sin el `\\?\` que `canonicalize` pone en Windows.
pub fn real(path: &Path) -> String {
    let found = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = found.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

fn norm(path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path).trim_end_matches('/');
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_string()
    }
}

fn inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// (las ligas propias del sitio, la de una carpeta por encima).
fn split<'a>(links: &'a [Link], at: &Place) -> (Option<&'a Link>, Option<&'a Link>) {
    let (here, root, main) = (norm(&at.dir), norm(&at.root), norm(&at.main));
    let mirrored = match here.strip_prefix(&root) {
        Some(rest) if !root.is_empty() && !main.is_empty() && main != root && inside(&here, &root) => {
            format!("{main}{rest}")
        }
        _ => String::new(),
    };
    let mut folders: Vec<(String, &Link)> =
        links.iter().filter_map(|l| l.folder.as_deref().map(|f| (norm(f), l))).collect();
    folders.sort_by_key(|(folder, _)| std::cmp::Reverse(folder.len()));
    let deepest = |path: &str, wanted: &dyn Fn(&str) -> bool| {
        folders
            .iter()
            .find(|(folder, _)| !path.is_empty() && inside(path, folder) && wanted(folder))
            .map(|(_, link)| *link)
    };
    let by_repo = links
        .iter()
        .find(|l| !at.repo.is_empty() && l.repo.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(&at.repo)));
    if root.is_empty() {
        return (deepest(&here, &|_| true).or(by_repo), None);
    }
    let own = deepest(&here, &|f| inside(f, &root))
        .or_else(|| deepest(&mirrored, &|f| inside(f, &main)))
        .or(by_repo);
    (own, deepest(&here, &|_| true).or_else(|| deepest(&mirrored, &|_| true)))
}

/// La liga que vale en `at`, la más específica: la de una carpeta dentro del
/// checkout, o dentro del principal si se está en un worktree; si no, la del
/// repo; y si no, la de una carpeta por encima, que un checkout con remoto
/// propio no toma: puede ser de otro cliente.
pub fn pick<'a>(links: &'a [Link], at: &Place) -> Option<&'a Link> {
    let (own, over) = split(links, at);
    own.or(over.filter(|_| !at.remote))
}

/// La liga de arriba que este repo tiene sin confirmar.
pub fn above<'a>(links: &'a [Link], at: &Place) -> Option<&'a Link> {
    let (own, over) = split(links, at);
    over.filter(|_| at.remote && own.is_none())
}

const GIT_PATIENCE: Duration = Duration::from_secs(5);

/// Lo que escribe la orden, o `None` si no contestó: no está, tardó o falló.
fn answer_within(mut command: std::process::Command, patience: Duration) -> Option<String> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let deadline = Instant::now() + patience;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    // Ya terminó, y lo que se le pregunta a git cabe en la tubería.
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    Some(out.trim().to_string())
}

/// Si está. Lo que no se puede mirar cuenta como que sí.
fn exists(path: &Path) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    !matches!(path.symlink_metadata(), Err(e) if matches!(e.kind(), NotFound | NotADirectory))
}

/// La carpeta más cercana, de `here` hacia arriba, con señales de ser un repo
/// (`.git`, `.bare` o un repo desnudo). Se mira en disco: que git calle no
/// quiere decir que no lo haya.
fn repo_signal(here: &Path) -> Option<PathBuf> {
    let found = here.ancestors().find(|folder| {
        exists(&folder.join(".git")) || exists(&folder.join(".bare")) || ["HEAD", "objects", "refs"].iter().all(|part| exists(&folder.join(part)))
    })?;
    // Dentro de `.git` o de `.bare`, el repo es la carpeta que lo tiene.
    let inner = found.file_name().is_some_and(|name| name == ".git" || name == ".bare");
    Some(if inner { found.parent()? } else { found }.to_path_buf())
}

/// El sitio de `dir`; `repo` lo pone quien sabe leer el remote.
pub fn place(dir: &str, repo: &str) -> Place {
    place_with(dir, repo, &|here, args| {
        let mut command = crate::host::command("git");
        command.arg("-C").arg(here).args(args);
        answer_within(command, GIT_PATIENCE)
    })
}

/// Sólo se puede heredar la liga de arriba si no hay señal de repo o git
/// contesta con claridad que no tiene remoto. Si hay señal y git no contesta
/// (o habla de otro checkout), `unclear`: se trata como uno con remoto.
fn place_with(dir: &str, repo: &str, git: &dyn Fn(&str, &[&str]) -> Option<String>) -> Place {
    let here = real(Path::new(dir));
    let seen = repo_signal(Path::new(&here)).map(|p| p.to_string_lossy().into_owned());
    let root = git(&here, &["rev-parse", "--show-toplevel"]).filter(|top| !top.is_empty()).map(|top| real(Path::new(&top)));
    let remotes = root.as_ref().filter(|root| seen.as_ref().map_or(true, |seen| *root == seen)).and_then(|root| git(root, &["remote"]));
    let repo = repo.to_string();
    if let (Some(seen), None) = (&seen, &remotes) {
        return Place { dir: here, root: seen.clone(), main: seen.clone(), repo, remote: true, unclear: true };
    }
    let Some(root) = root else {
        return Place { dir: here, repo, ..Place::default() };
    };
    let common = git(&here, &["rev-parse", "--git-common-dir"]).unwrap_or_default();
    let common = PathBuf::from(real(&Path::new(&here).join(common)));
    let main = match (common.file_name(), common.parent()) {
        (Some(name), Some(parent)) if name == ".git" => parent.to_string_lossy().into_owned(),
        _ => root.clone(),
    };
    Place { dir: here, root, main, repo, remote: remotes.is_some_and(|r| !r.is_empty()), unclear: false }
}

/// La liga de este sitio en el fichero de la persona, con las carpetas ya
/// resueltas (un enlace que apunta a la carpeta ligada cuenta).
pub fn find(at: &Place) -> Result<Found, String> {
    let Some(path) = links_path() else { return Ok(Found::default()) };
    let mut links = load(&path)?;
    for link in &mut links {
        if let Some(folder) = &mut link.folder {
            *folder = real(Path::new(folder));
        }
    }
    Ok(Found { link: pick(&links, at).cloned(), above: above(&links, at).cloned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Roturas que detecta: cualquier regla de cuál liga gana que cambie aquí y
    /// no en `cac_hooks.py`, o al revés.
    #[test]
    fn the_shared_cases_of_which_link_wins() {
        #[derive(Deserialize)]
        struct Case {
            name: String,
            want: String,
            #[serde(default)]
            above: String,
            #[serde(flatten)]
            at: Place,
        }
        #[derive(Deserialize)]
        struct Table {
            links: Vec<Link>,
            cases: Vec<Case>,
        }
        let table: Table = serde_json::from_str(include_str!("../../.claude/hooks/link_cases.json")).unwrap();
        for case in table.cases {
            let got = pick(&table.links, &case.at).map(|l| l.space_id.clone()).unwrap_or_default();
            assert_eq!(got, case.want, "{}", case.name);
            let over = above(&table.links, &case.at).map(|l| l.space_id.clone()).unwrap_or_default();
            assert_eq!(over, case.above, "{}", case.name);
        }
    }

    /// Roturas que detecta: otro sitio para el fichero que el de los hooks,
    /// perder lo guardado, meter en él algo que no sea la liga, o tomar un
    /// fichero roto por uno vacío (y pisarlo al ligar).
    #[test]
    fn the_file_lives_in_the_user_config_and_a_broken_one_is_not_empty() {
        let env = |name: &str| (name == "HOME").then(|| PathBuf::from("/h"));
        assert_eq!(links_path_in("linux", &env).unwrap(), Path::new("/h/.config/cac/links.json"));
        assert_eq!(links_path_in("macos", &env).unwrap(), Path::new("/h/.config/cac/links.json"));

        let dir = std::env::temp_dir().join(format!("cac-links-{}", std::process::id()));
        let path = dir.join("links.json");
        assert_eq!(load(&path).unwrap(), Vec::new());
        let link = Link { folder: Some("/x".into()), space_id: "s1".into(), ..Link::default() };
        save(&path, std::slice::from_ref(&link)).unwrap();
        assert_eq!(load(&path).unwrap(), vec![link]);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"spaceId\": \"s1\"") && !text.contains("repo"), "{text}");
        std::fs::write(&path, "{ no").unwrap();
        assert!(load(&path).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Roturas que detecta: heredar la liga de arriba donde hay señales de un
    /// repo y git no contesta con claridad, aquí o en `cac_hooks.py`.
    #[test]
    fn the_shared_cases_of_when_a_folder_inherits() {
        #[derive(Deserialize)]
        struct Said {
            toplevel: String,
            remotes: Option<String>,
        }
        #[derive(Deserialize)]
        struct Case {
            name: String,
            make: Vec<String>,
            dir: String,
            git: Option<Said>,
            link: String,
            want: String,
        }
        #[derive(Deserialize)]
        struct Table {
            places: Vec<Case>,
        }
        let table: Table = serde_json::from_str(include_str!("../../.claude/hooks/link_cases.json")).unwrap();
        for (n, case) in table.places.iter().enumerate() {
            let top = std::env::temp_dir().join(format!("cac-places-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&top);
            std::fs::create_dir_all(&top).unwrap();
            let top = PathBuf::from(real(&top));
            for entry in &case.make {
                let path = top.join(entry);
                if entry.ends_with('/') {
                    std::fs::create_dir_all(path).unwrap();
                } else {
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(path, "x").unwrap();
                }
            }
            let text = |p: PathBuf| p.to_string_lossy().into_owned();
            let at = place_with(&text(top.join(&case.dir)), "", &|_, args| {
                let said = case.git.as_ref()?;
                let root = top.join(&said.toplevel);
                match args {
                    ["rev-parse", "--show-toplevel"] => Some(text(root)),
                    ["rev-parse", "--git-common-dir"] => Some(text(root.join(".git"))),
                    ["remote"] => said.remotes.clone(),
                    _ => None,
                }
            });
            let folder = if case.link.is_empty() { top.clone() } else { top.join(&case.link) };
            let links = [Link { folder: Some(text(folder)), space_id: "s".into(), ..Link::default() }];
            let got = match (pick(&links, &at), above(&links, &at)) {
                (Some(_), _) if case.link.is_empty() => "inherit",
                (Some(_), _) => "own",
                (None, Some(_)) => "confirm",
                (None, None) => "",
            };
            assert_eq!(got, case.want, "{}", case.name);
            let _ = std::fs::remove_dir_all(top);
        }
    }

    /// Roturas que detecta: esperar a git sin límite, o tomar por contestado lo
    /// que falló.
    #[cfg(unix)]
    #[test]
    fn a_command_that_takes_too_long_or_fails_gives_no_answer() {
        let sh = |script: &str| {
            let mut command = std::process::Command::new("sh");
            command.args(["-c", script]);
            command
        };
        let started = Instant::now();
        assert_eq!(answer_within(sh("exec sleep 5"), Duration::from_millis(100)), None);
        assert!(started.elapsed() < Duration::from_secs(4));
        assert_eq!(answer_within(sh("echo no; exit 1"), GIT_PATIENCE), None);
        assert_eq!(answer_within(sh("echo ' si '"), GIT_PATIENCE).as_deref(), Some("si"));
    }
}
