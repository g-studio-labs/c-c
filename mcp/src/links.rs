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
use std::path::{Path, PathBuf};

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

/// El sitio de `dir`; `repo` lo pone quien sabe leer el remote.
pub fn place(dir: &str, repo: &str) -> Place {
    let here = real(Path::new(dir));
    let git = |args: &[&str]| {
        crate::host::command("git")
            .arg("-C")
            .arg(&here)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    let root = git(&["rev-parse", "--show-toplevel"]);
    let (root, main) = if root.is_empty() {
        (String::new(), String::new())
    } else {
        let root = real(Path::new(&root));
        let common = git(&["rev-parse", "--git-common-dir"]);
        let common = PathBuf::from(real(&Path::new(&here).join(common)));
        let main = match (common.file_name(), common.parent()) {
            (Some(name), Some(parent)) if name == ".git" => parent.to_string_lossy().into_owned(),
            _ => root.clone(),
        };
        (root, main)
    };
    let remote = !root.is_empty() && !git(&["remote"]).is_empty();
    Place { dir: here, root, main, repo: repo.to_string(), remote }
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
}
