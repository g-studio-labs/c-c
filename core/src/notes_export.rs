//! Todas las notas a una carpeta de `.md` (`app/src-tauri/src/notes_export.rs`).
//!
//! Es lo que hace verdad «dejé Notion»: lo que sale tiene que leerse sin cac,
//! sin servidor y sin red. Carpetas de verdad, markdown de verdad y las
//! imágenes al lado, no enlaces a una API que dará 404 el día que no esté.
//! Una página con subpáginas es `Nombre.md` **y** una carpeta `Nombre/` al
//! lado: como exporta Notion, y así se abre en Obsidian.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::notes::Notes;

/// Donde caen los adjuntos, desde la raíz de lo exportado.
pub const NOTES_EXPORT_ATTACHMENTS: &str = "_attachments";

/// Tope del nombre de un fichero, con sitio para el `-2` y una ruta honda
/// alrededor: hay sistemas que todavía cortan un componente en 255 bytes.
const MAX_STEM: usize = 80;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportNote {
    pub id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportAttachment {
    pub id: String,
    #[serde(default)]
    pub note_id: String,
    pub url: String,
    #[serde(default)]
    pub file_name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ExportPayload {
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub notes: Vec<ExportNote>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub attachments: Vec<ExportAttachment>,
}

/// Lo que se escribió, para decir algo concreto en vez de «hecho». Los
/// adjuntos que no bajaron se cuentan: una exportación que se calló una
/// imagen es peor que una que lo dice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct NotesExport {
    pub pages: u32,
    pub attachments: u32,
    pub failed_attachments: u32,
    pub dir: String,
}

/// Una página por escribir: su ruta relativa a la raíz y lo que lleva.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFile {
    pub path: PathBuf,
    pub contents: String,
}

/// La carpeta que se crea dentro de la que se elige, con el día.
pub fn notes_export_folder(today: chrono::NaiveDate) -> String {
    format!("cac-notes-{}", today.format("%Y-%m-%d"))
}

/// La carpeta donde cae una exportación: la del día, o `-2`, `-3`… si ya
/// existe. Volver a exportar el mismo día no pisa en silencio lo de antes; el
/// resumen dice la ruta, así que el número se ve.
pub fn fresh_export_dir(parent: &Path, today: chrono::NaiveDate) -> PathBuf {
    let base = notes_export_folder(today);
    std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).map(|name| parent.join(name)).find(|dir| !dir.exists()).unwrap_or_else(|| parent.join(base))
}

/// Legible y seguro en cualquier disco: lo que un separador o un carácter
/// reservado de Windows pudiera parecer se quita, no se escapa.
pub fn export_stem(title: &str) -> String {
    let cleaned: String = title.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') { c } else { ' ' }).collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    // Un punto delante esconde el fichero; uno detrás no vale en Windows.
    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let mut out = String::new();
    for c in trimmed.chars() {
        if out.len() + c.len_utf8() > MAX_STEM {
            break;
        }
        out.push(c);
    }
    let out = out.trim_end().to_string();
    if out.is_empty() {
        "Untitled".into()
    } else {
        out
    }
}

/// Sin mayúsculas: en macOS y Windows `Notas` y `NOTAS` son el mismo fichero.
fn unique_stem(stem: &str, taken: &mut HashSet<String>) -> String {
    if taken.insert(stem.to_lowercase()) {
        return stem.to_string();
    }
    (2..).map(|n| format!("{stem}-{n}")).find(|candidate| taken.insert(candidate.to_lowercase())).unwrap_or_default()
}

/// El nombre local de cada adjunto: el id lo hace único, el nombre original
/// lo hace reconocible.
pub fn attachment_file_name(attachment: &ExportAttachment) -> String {
    // El id también viene del servidor: pasa por el mismo filtro que el
    // nombre, o un `../` en él escribiría fuera de la carpeta.
    format!("{}-{}", export_stem(&attachment.id), export_stem(&attachment.file_name))
}

/// Las páginas, con cada enlace a un adjunto bajado cambiado por su copia
/// relativa. `local` va de la URL del servidor al nombre local; lo que no
/// bajó se queda con su enlace, que al menos dice qué faltaba.
pub fn export_files(notes: &[ExportNote], local: &HashMap<String, String>) -> Vec<ExportFile> {
    let ids: HashSet<&str> = notes.iter().map(|note| note.id.as_str()).collect();
    // Un padre que no vino (borrado, de otro) deja la página arriba en vez
    // de perderla.
    let mut parents: HashMap<&str, Option<&str>> = notes.iter().map(|note| (note.id.as_str(), note.parent_id.as_deref().filter(|parent| ids.contains(parent)))).collect();
    // Unos padres en ciclo no cuelgan de ninguna raíz y no saldrían: la
    // primera de cada ciclo sube arriba, con lo suyo debajo.
    loop {
        let mut reached: HashSet<&str> = HashSet::new();
        let mut frontier: Vec<Option<&str>> = vec![None];
        while let Some(parent) = frontier.pop() {
            for note in notes.iter().filter(|note| parents[note.id.as_str()] == parent) {
                if reached.insert(note.id.as_str()) {
                    frontier.push(Some(note.id.as_str()));
                }
            }
        }
        match notes.iter().find(|note| !reached.contains(note.id.as_str())) {
            Some(stray) => {
                parents.insert(stray.id.as_str(), None);
            }
            None => break,
        }
    }
    let mut children: HashMap<Option<&str>, Vec<&ExportNote>> = HashMap::new();
    for note in notes {
        children.entry(parents[note.id.as_str()]).or_default().push(note);
    }
    let mut out = Vec::new();
    level(&mut out, Path::new(""), None, &children, local, 0);
    out
}

fn level(out: &mut Vec<ExportFile>, dir: &Path, parent: Option<&str>, children: &HashMap<Option<&str>, Vec<&ExportNote>>, local: &HashMap<String, String>, depth: usize) {
    let Some(notes) = children.get(&parent) else { return };
    let mut taken = HashSet::new();
    for note in notes {
        let stem = unique_stem(&export_stem(&note.title), &mut taken);
        let title = note.title.trim();
        let title = if title.is_empty() { "Untitled" } else { title };
        // El título es una columna, no parte del cuerpo: sin esta línea sólo
        // quedaría en el nombre del fichero, recortado.
        let mut body = note.body.clone();
        for (url, file) in local {
            body = body.replace(url.as_str(), &format!("{}{NOTES_EXPORT_ATTACHMENTS}/{file}", "../".repeat(depth)));
        }
        out.push(ExportFile { path: dir.join(format!("{stem}.md")), contents: format!("# {title}\n\n{body}\n") });
        if children.contains_key(&Some(note.id.as_str())) {
            level(out, &dir.join(&stem), Some(note.id.as_str()), children, local, depth + 1);
        }
    }
}

impl Notes {
    /// Baja todo y lo escribe en `dest`, que se crea si no existe.
    pub async fn export_to(&self, dest: &Path) -> Result<NotesExport, ApiError> {
        let payload: ExportPayload = self.core.get("/api/v1/notes/export").await?;
        let storage = |e: std::io::Error| ApiError::Storage(e.to_string());
        std::fs::create_dir_all(dest).map_err(storage)?;
        // Los adjuntos antes: una página escrita con un enlace a algo que luego
        // no bajó sería un enlace a nada.
        let mut local = HashMap::new();
        let mut failed = 0u32;
        if !payload.attachments.is_empty() {
            let dir = dest.join(NOTES_EXPORT_ATTACHMENTS);
            std::fs::create_dir_all(&dir).map_err(storage)?;
            for attachment in &payload.attachments {
                let name = attachment_file_name(attachment);
                match self.core.download_to(&attachment.url, &dir.join(&name)).await {
                    Ok(()) => {
                        local.insert(attachment.url.clone(), name);
                    }
                    Err(_) => failed += 1,
                }
            }
        }
        let files = export_files(&payload.notes, &local);
        for file in &files {
            let path = dest.join(&file.path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(storage)?;
            }
            std::fs::write(&path, &file.contents).map_err(storage)?;
        }
        Ok(NotesExport { pages: files.len() as u32, attachments: local.len() as u32, failed_attachments: failed, dir: dest.display().to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str, parent: Option<&str>, title: &str, body: &str) -> ExportNote {
        ExportNote { id: id.into(), parent_id: parent.map(Into::into), title: title.into(), body: body.into() }
    }

    #[test]
    fn a_title_becomes_a_safe_readable_file_name() {
        assert_eq!(export_stem("Chapter 3: Kubernetes / etcd"), "Chapter 3 Kubernetes etcd");
        assert_eq!(export_stem("  "), "Untitled");
        assert_eq!(export_stem(".hidden"), "hidden");
        assert!(!export_stem("a/b\\c").contains(['/', '\\']));
        assert!(export_stem(&"x".repeat(500)).len() <= MAX_STEM);
        assert!(export_stem(&"ñ".repeat(100)).len() <= MAX_STEM, "corta por bytes sin partir un carácter");
    }

    #[test]
    fn a_page_with_subpages_is_a_file_and_a_folder_and_links_point_at_the_local_copy() {
        let url = "/api/v1/notes/n1/attachments/a1/raw";
        let notes = [
            note("n1", None, "Kubernetes", &format!("![shot]({url})")),
            note("n2", Some("n1"), "etcd: quorum", &format!("again ![shot]({url})")),
            note("n3", None, "", ""),
            note("n4", None, "kubernetes", "same name, other case"),
        ];
        let local = HashMap::from([(url.to_string(), "a1-shot.png".to_string())]);
        let files = export_files(&notes, &local);
        let by_path: HashMap<String, &str> = files.iter().map(|file| (file.path.to_string_lossy().replace('\\', "/"), file.contents.as_str())).collect();
        assert_eq!(by_path.len(), 4);
        assert_eq!(by_path["Kubernetes.md"], "# Kubernetes\n\n![shot](_attachments/a1-shot.png)\n");
        assert_eq!(by_path["Kubernetes/etcd quorum.md"], "# etcd: quorum\n\nagain ![shot](../_attachments/a1-shot.png)\n");
        assert!(by_path["Untitled.md"].starts_with("# Untitled\n"));
        assert!(by_path.contains_key("kubernetes-2.md"), "dos títulos iguales sin mayúsculas no se pisan");
    }

    #[test]
    fn a_page_whose_parent_did_not_come_stays_at_the_top() {
        let files = export_files(&[note("n2", Some("gone"), "Orphan", "")], &HashMap::new());
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, PathBuf::from("Orphan.md"));
    }

    /// Rotura que atrapa: páginas con padres en ciclo que no salen.
    #[test]
    fn pages_whose_parents_form_a_ring_are_still_written() {
        let notes = [note("a", Some("b"), "A", ""), note("b", Some("a"), "B", ""), note("c", None, "C", "")];
        let mut paths: Vec<String> = export_files(&notes, &HashMap::new()).iter().map(|file| file.path.to_string_lossy().replace('\\', "/")).collect();
        paths.sort();
        assert_eq!(paths, ["A.md", "A/B.md", "C.md"]);
    }

    /// Roturas que atrapa: un id de adjunto con `../` que sale de la carpeta;
    /// volver a exportar el mismo día encima de lo anterior.
    #[test]
    fn an_attachment_id_cannot_climb_and_a_second_export_gets_its_own_folder() {
        let name = attachment_file_name(&ExportAttachment { id: "../../x".into(), file_name: "a.png".into(), ..Default::default() });
        assert!(!name.contains('/') && !name.contains('\\'), "{name}");
        let parent = tempfile::tempdir().unwrap();
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let first = fresh_export_dir(parent.path(), today);
        assert_eq!(first, parent.path().join("cac-notes-2026-12-07"));
        std::fs::create_dir(&first).unwrap();
        assert_eq!(fresh_export_dir(parent.path(), today), parent.path().join("cac-notes-2026-12-07-2"));
    }

    #[test]
    fn the_folder_carries_the_day() {
        assert_eq!(notes_export_folder(chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap()), "cac-notes-2026-12-05");
    }
}
