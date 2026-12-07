//! Los `.md` de los repos atados a un espacio, en Documentación (docs as
//! code), de sólo lectura.
//!
//! Vino de `RepoDocsBranch.tsx`, `RepoDocView.tsx`, `repo-tree.ts` y
//! `repo-docs.store.ts`. El repo es la fuente: aquí no hay editor, y
//! quien quiera cambiarlo lo hace en GitHub.

use std::collections::HashSet;

use chrono::Local;
use serde::Deserialize;

use crate::docs::{Docs, DocsState};
use crate::doc_edit::DocLeave;
use crate::texts::{text, text_with, Locale};

/// Un `.md` del listado del panel, sin cuerpo. Espejo de `domain.RepoDocEntry`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct RepoDocEntry {
    pub id: String,
    pub path: String,
    #[serde(default)]
    pub title: String,
}

/// Los `.md` de un repo atado a un espacio. Espejo de `domain.RepoDocsGroup`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct RepoDocsGroup {
    pub repo_id: i64,
    pub full_name: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default, deserialize_with = "crate::doc_pages::or_empty")]
    pub files: Vec<RepoDocEntry>,
}

/// Un `.md` del repo con su cuerpo. Espejo de `domain.RepoDocResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct RepoDoc {
    pub id: String,
    #[serde(default)]
    pub repo_id: i64,
    pub path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub too_large: bool,
    #[serde(default)]
    pub full_name: String,
    #[serde(default)]
    pub branch: String,
    /// El espacio del que cuelga en el árbol.
    #[serde(default)]
    pub space_id: String,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub synced_at: Option<String>,
    /// El último commit que lo tocó, si un push lo contó.
    #[serde(default)]
    pub last_commit_at: Option<String>,
    #[serde(default)]
    pub last_author: Option<String>,
    #[serde(default)]
    pub last_message: Option<String>,
    #[serde(default)]
    pub commit_url: Option<String>,
}

impl RepoDoc {
    /// Las partes de su ruta, para las migas: `docs/deploy/k8s.md`.
    pub fn crumbs(&self) -> Vec<String> {
        self.path.split('/').map(str::to_string).collect()
    }

    /// Quién lo cambió, si un push lo contó; si no, cuándo se copió. Vacío
    /// sin ninguno de los dos.
    pub fn provenance(&self, locale: Locale) -> String {
        let now = Local::now();
        match (self.last_author.as_deref().filter(|who| !who.is_empty()), self.last_commit_at.as_deref()) {
            (Some(who), Some(at)) => text_with(locale, "work:repoDocs.changedBy", &[("who", who), ("when", &crate::time_ago(at, &now, locale))]),
            _ => match self.synced_at.as_deref() {
                Some(at) => text_with(locale, "work:repoDocs.synced", &[("when", &crate::time_ago(at, &now, locale))]),
                None => String::new(),
            },
        }
    }

    /// Qué se enseña en lugar del cuerpo, si no hay cuerpo que enseñar.
    pub fn placeholder(&self, locale: Locale) -> Option<String> {
        if self.too_large {
            Some(text(locale, "work:repoDocs.tooLarge"))
        } else if self.body.as_deref().is_none_or(|body| body.trim().is_empty()) {
            Some(text(locale, "work:repoDocs.empty"))
        } else {
            None
        }
    }
}

/// Las claves de plegado: no chocan con las de los nodos (`node:`) ni las
/// de las páginas (`page:`).
pub fn repo_key(repo_id: i64) -> String {
    format!("repo:{repo_id}")
}
pub fn repo_dir_key(repo_id: i64, dir: &str) -> String {
    format!("repodir:{repo_id}:{dir}")
}

/// Una carpeta de un repo con lo que cuelga de ella.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct RepoDir {
    /// Lo que se pinta: un segmento, o varios si se aplanó (`docs/guias`).
    pub name: String,
    /// La ruta entera desde la raíz del repo; vacía en la raíz.
    pub path: String,
    pub dirs: Vec<RepoDir>,
    pub files: Vec<RepoDocEntry>,
}

fn is_readme(file: &RepoDocEntry) -> bool {
    let name = file.path.rsplit('/').next().unwrap_or("").to_lowercase();
    name == "readme.md" || name == "readme.markdown"
}

/// Los `.md` de un repo como árbol de carpetas. Dos reglas de cualquier
/// explorador de código: en cada carpeta, primero las carpetas y luego los
/// ficheros, con el `README` por delante (es la portada de esa carpeta); y
/// una carpeta que sólo tiene otra carpeta se aplana (`docs/guias`).
pub(crate) fn build_repo_tree(files: &[RepoDocEntry]) -> RepoDir {
    let mut root = RepoDir::default();
    for file in files {
        let parts: Vec<&str> = file.path.split('/').collect();
        let mut here = &mut root;
        for segment in &parts[..parts.len() - 1] {
            let path = if here.path.is_empty() { segment.to_string() } else { format!("{}/{segment}", here.path) };
            let at = match here.dirs.iter().position(|dir| dir.path == path) {
                Some(at) => at,
                None => {
                    here.dirs.push(RepoDir { name: segment.to_string(), path, ..RepoDir::default() });
                    here.dirs.len() - 1
                }
            };
            here = &mut here.dirs[at];
        }
        here.files.push(file.clone());
    }
    fn tidy(mut dir: RepoDir) -> RepoDir {
        // La raíz no se aplana: es el repo, y su nombre ya lo lleva la fila.
        while !dir.path.is_empty() && dir.files.is_empty() && dir.dirs.len() == 1 {
            let only = dir.dirs.remove(0);
            dir = RepoDir { name: format!("{}/{}", dir.name, only.name), ..only };
        }
        let mut dirs: Vec<RepoDir> = dir.dirs.into_iter().map(tidy).collect();
        dirs.sort_by_key(|dir| dir.name.to_lowercase());
        let mut files = dir.files;
        files.sort_by(|a, b| is_readme(b).cmp(&is_readme(a)).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
        RepoDir { dirs, files, ..dir }
    }
    tidy(root)
}

/// Lo que va abierto para que se vea el fichero que se lee: su repo y todas
/// las carpetas por encima, también las que el aplanado se comió.
pub(crate) fn open_path(doc: &RepoDoc) -> Vec<String> {
    let parts: Vec<&str> = doc.path.split('/').collect();
    let dirs = &parts[..parts.len() - 1];
    let mut keys = vec![repo_key(doc.repo_id)];
    keys.extend((0..dirs.len()).map(|at| repo_dir_key(doc.repo_id, &dirs[..=at].join("/"))));
    keys
}

impl DocsState {
    /// Si hay algo de repos que pintar bajo ese espacio.
    pub(crate) fn has_repo_docs(&self, space_id: &str) -> bool {
        self.repo_docs.get(space_id).is_some_and(|groups| groups.iter().any(|group| !group.files.is_empty()))
    }

    /// Si un fichero casa con el filtro, por su título o su ruta.
    fn repo_file_hit(file: &RepoDocEntry, query: &str) -> bool {
        file.title.to_lowercase().contains(query) || file.path.to_lowercase().contains(query)
    }

    /// Si algo de los repos del espacio casa con el filtro (ya en minúsculas).
    pub(crate) fn repo_docs_hit(&self, space_id: &str, query: &str) -> bool {
        self.repo_docs.get(space_id).is_some_and(|groups| groups.iter().any(|group| group.files.iter().any(|file| Self::repo_file_hit(file, query))))
    }

    /// Los repos del espacio como filas. Con filtro, sólo lo que lleva a un
    /// acierto y todo desplegado: lo que se busca no puede quedar tras un
    /// chevrón.
    pub(crate) fn repo_rows(&self, space_id: &str, query: &str) -> Vec<(String, RepoDocsGroup, Vec<(u32, RepoRowKind)>)> {
        let query = query.trim().to_lowercase();
        let filtering = !query.is_empty();
        let on_path: HashSet<String> = self.repo_open.as_ref().map(|doc| open_path(doc).into_iter().collect()).unwrap_or_default();
        let folded = |key: &str| self.repo_folds.get(key).copied().unwrap_or_else(|| on_path.contains(key));
        let mut out = Vec::new();
        for group in self.repo_docs.get(space_id).into_iter().flatten().filter(|group| !group.files.is_empty()) {
            let files: Vec<RepoDocEntry> =
                group.files.iter().filter(|file| !filtering || Self::repo_file_hit(file, &query)).cloned().collect();
            if files.is_empty() {
                continue;
            }
            let key = repo_key(group.repo_id);
            let mut rows = Vec::new();
            if filtering || folded(&key) {
                let tree = build_repo_tree(&files);
                let mut flat: Vec<(u32, RepoRowKind)> = Vec::new();
                fn walk(dir: &RepoDir, depth: u32, repo_id: i64, filtering: bool, folded: &dyn Fn(&str) -> bool, flat: &mut Vec<(u32, RepoRowKind)>) {
                    for sub in &dir.dirs {
                        let key = repo_dir_key(repo_id, &sub.path);
                        let open = filtering || folded(&key);
                        flat.push((depth, RepoRowKind::Dir { key, name: sub.name.clone(), open }));
                        if open {
                            walk(sub, depth + 1, repo_id, filtering, folded, flat);
                        }
                    }
                    for file in &dir.files {
                        flat.push((depth, RepoRowKind::File { id: file.id.clone(), title: file.title.clone(), path: file.path.clone() }));
                    }
                }
                walk(&tree, 0, group.repo_id, filtering, &folded, &mut flat);
                rows = flat;
            }
            out.push((key, RepoDocsGroup { files, ..group.clone() }, rows));
        }
        out
    }
}

/// Una fila bajo un repo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RepoRowKind {
    Dir { key: String, name: String, open: bool },
    File { id: String, title: String, path: String },
}

impl Docs {
    /// Los `.md` de los repos de un espacio, una vez: un espacio sin repo
    /// contesta lista vacía y no se vuelve a pedir. Un fallo deja lo que
    /// hubiera: es un adorno del árbol.
    pub(crate) async fn fetch_repo_docs(&self, space_id: &str, force: bool) {
        if !force && self.state().repo_docs.contains_key(space_id) {
            return;
        }
        let path = format!("/api/v1/repo-docs?spaceId={}", space_id);
        let Ok(groups) = self.core.get_list::<RepoDocsGroup>(&path).await else { return };
        self.update(|state| {
            state.repo_docs.insert(space_id.to_string(), groups);
        });
    }

    /// Pliega o despliega un repo o una carpeta, por su clave.
    pub fn toggle_repo(&self, key: &str) {
        let state = self.state();
        let on_path = state.repo_open.as_ref().is_some_and(|doc| open_path(doc).iter().any(|k| k == key));
        let open = !state.repo_folds.get(key).copied().unwrap_or(on_path);
        self.update(|state| {
            state.repo_folds.insert(key.to_string(), open);
        });
    }

    /// Lee un `.md` del repo. No es el documento de ningún nodo: se cierra el
    /// abierto —preguntando antes si hay texto sin guardar— para que la
    /// pantalla enseñe éste.
    pub async fn open_repo_doc(&self, id: &str) {
        if self.held_back(DocLeave::Close) {
            return;
        }
        self.close_now();
        self.core.platform().leave();
        self.core.requests().leave();
        self.core.overview().leave();
        self.core.notes().leave();
        self.update(|state| {
            state.in_module = true;
            state.repo_target = Some(id.to_string());
            state.repo_failed = false;
            if state.repo_open.as_ref().is_some_and(|doc| doc.id != id) {
                state.repo_open = None;
            }
        });
        let answer = self.core.get::<RepoDoc>(&format!("/api/v1/repo-docs/{}", id)).await;
        // Si mientras tanto se abrió otro o se salió, esta respuesta ya no es
        // de lo que se mira.
        if self.state().repo_target.as_deref() != Some(id) {
            return;
        }
        self.update(|state| match answer {
            Ok(doc) => state.repo_open = Some(doc),
            Err(_) => state.repo_failed = true,
        });
    }

    /// Deja de leer el fichero del repo.
    pub fn close_repo_doc(&self) {
        if self.state().repo_target.is_some() {
            self.update(|state| {
                state.repo_target = None;
                state.repo_open = None;
                state.repo_failed = false;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, path: &str, title: &str) -> RepoDocEntry {
        RepoDocEntry { id: id.into(), path: path.into(), title: title.into() }
    }

    /// Roturas que atrapa: no aplanar `docs/guias`; aplanar también la raíz;
    /// el README que no va primero; carpetas detrás de los ficheros.
    #[test]
    fn a_repo_reads_like_a_code_explorer() {
        let tree = build_repo_tree(&[
            entry("1", "docs/guias/deploy.md", "Deploy"),
            entry("2", "README.md", "Inicio"),
            entry("3", "Zeta.md", "Zeta"),
            entry("4", "arch/a.md", "A"),
            entry("5", "arch/b/c.md", "C"),
        ]);
        assert_eq!(tree.name, "", "la raíz no se aplana");
        let dirs: Vec<(&str, &str)> = tree.dirs.iter().map(|dir| (dir.name.as_str(), dir.path.as_str())).collect();
        assert_eq!(dirs, [("arch", "arch"), ("docs/guias", "docs/guias")]);
        let files: Vec<&str> = tree.files.iter().map(|file| file.id.as_str()).collect();
        assert_eq!(files, ["2", "3"], "README primero");
    }

    /// Roturas que atrapa: abrir sólo el repo y no sus carpetas; perder las
    /// carpetas que el aplanado se comió.
    #[test]
    fn the_open_file_opens_every_prefix_of_its_path() {
        let doc = RepoDoc { repo_id: 7, path: "docs/guias/deploy.md".into(), ..RepoDoc::default() };
        assert_eq!(open_path(&doc), ["repo:7", "repodir:7:docs", "repodir:7:docs/guias"]);
    }

    fn state_with(files: Vec<RepoDocEntry>) -> DocsState {
        let group = RepoDocsGroup { repo_id: 7, full_name: "org/repo".into(), branch: "main".into(), files };
        DocsState { repo_docs: [("s".to_string(), vec![group])].into(), ..DocsState::default() }
    }

    /// Roturas que atrapa: pintar los ficheros de un repo plegado; no abrir
    /// el camino del fichero que se lee; que el filtro deje carpetas sin
    /// acierto o los plegadas.
    #[test]
    fn folds_the_open_file_path_and_the_filter() {
        let files = vec![entry("1", "docs/deploy.md", "Deploy"), entry("2", "README.md", "Inicio")];
        let mut state = state_with(files.clone());
        assert!(state.repo_rows("s", "")[0].2.is_empty(), "plegado de entrada");

        state.repo_open = Some(RepoDoc { id: "1".into(), repo_id: 7, path: "docs/deploy.md".into(), ..RepoDoc::default() });
        let rows = state.repo_rows("s", "");
        let kinds: Vec<&RepoRowKind> = rows[0].2.iter().map(|(_, kind)| kind).collect();
        assert!(matches!(kinds[0], RepoRowKind::Dir { open: true, .. }), "el camino del fichero va abierto");
        assert_eq!(kinds.len(), 3, "carpeta, su fichero y el README");

        state.repo_folds.insert(repo_key(7), false);
        assert!(state.repo_rows("s", "")[0].2.is_empty(), "lo plegado a mano manda");

        let filtered = state_with(files).repo_rows("s", "deploy");
        let ids: Vec<&str> = filtered[0].2.iter().filter_map(|(_, kind)| if let RepoRowKind::File { id, .. } = kind { Some(id.as_str()) } else { None }).collect();
        assert_eq!(ids, ["1"], "sólo el acierto, y desplegado");
        assert!(state_with(vec![entry("2", "README.md", "Inicio")]).repo_rows("s", "nada").is_empty());
    }
}
