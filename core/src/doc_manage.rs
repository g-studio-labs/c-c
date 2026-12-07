//! Cuidar un documento ya escrito: el historial de una página y volver a una
//! versión, la papelera, renombrar, y cambiar quién responde o la línea fijada
//! (`DocHistory.tsx`, `DocPageTrash.tsx`, `DocHeader.tsx`, `PinnedLine.tsx`).
//!
//! Todo va a rutas que el servidor ya tiene; aquí sólo se llaman y se deja el
//! estado al día con lo que contestan. Nada destruye: tirar una página la
//! manda a la papelera y volver a una versión guarda también lo de ahora.

use serde::{Deserialize, Serialize};

use crate::doc_header::DocInfo;
use crate::doc_pages::DocPageItem;
use crate::docs::{kind_segment, Docs};
use crate::error::ApiError;

/// Una versión anterior de una página. Espejo de `domain.DocPageVersion`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct DocPageVersion {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub author_name: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

/// Una línea de la comparación entre una versión y lo que hay ahora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum PageDiffKind {
    Same,
    /// Está ahora y no estaba en esa versión.
    Added,
    /// Estaba en esa versión y ya no está: lo que se perdería de lo de ahora
    /// es lo `Added`, y lo que volvería es esto.
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct PageDiffLine {
    pub kind: PageDiffKind,
    pub text: String,
}

/// Tope de celdas de la tabla del diff (u32 cada una: unos 16 MB). Pasado,
/// el centro que cambió se enseña entero como quitado y añadido.
const MAX_DIFF_CELLS: usize = 4_000_000;

/// Lo que cambia al volver a `version` desde `current`: las líneas que
/// volverían (`Removed`, por estar en la versión y no en lo de ahora) y las
/// que se irían (`Added`, de lo de ahora). Subsecuencia común más larga por
/// líneas, sólo sobre lo que cambia entre el principio y el final comunes; el
/// core no trae un crate de diff, y dos versiones de 5000 líneas pedían una
/// tabla de unos 100 MB.
pub fn page_diff(version: &str, current: &str) -> Vec<PageDiffLine> {
    let (old, new): (Vec<&str>, Vec<&str>) = (version.lines().collect(), current.lines().collect());
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..].iter().rev().zip(new[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
    let line = |kind, text: &&str| PageDiffLine { kind, text: text.to_string() };
    let mut out: Vec<PageDiffLine> = old[..prefix].iter().map(|text| line(PageDiffKind::Same, text)).collect();
    let (old_mid, new_mid) = (&old[prefix..old.len() - suffix], &new[prefix..new.len() - suffix]);
    if (old_mid.len() + 1).saturating_mul(new_mid.len() + 1) > MAX_DIFF_CELLS {
        out.extend(old_mid.iter().map(|text| line(PageDiffKind::Removed, text)));
        out.extend(new_mid.iter().map(|text| line(PageDiffKind::Added, text)));
    } else {
        lcs_diff(old_mid, new_mid, &mut out);
    }
    out.extend(old[old.len() - suffix..].iter().map(|text| line(PageDiffKind::Same, text)));
    out
}

fn lcs_diff(old: &[&str], new: &[&str], out: &mut Vec<PageDiffLine>) {
    let mut table = vec![vec![0u32; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            table[i][j] = if old[i] == new[j] { table[i + 1][j + 1] + 1 } else { table[i + 1][j].max(table[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            out.push(PageDiffLine { kind: PageDiffKind::Same, text: old[i].to_string() });
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            out.push(PageDiffLine { kind: PageDiffKind::Removed, text: old[i].to_string() });
            i += 1;
        } else {
            out.push(PageDiffLine { kind: PageDiffKind::Added, text: new[j].to_string() });
            j += 1;
        }
    }
    out.extend(old[i..].iter().map(|text| PageDiffLine { kind: PageDiffKind::Removed, text: text.to_string() }));
    out.extend(new[j..].iter().map(|text| PageDiffLine { kind: PageDiffKind::Added, text: text.to_string() }));
}

/// Una línea fijada vacía quita la fijada: el servidor distingue «no mandé
/// nada» de «mandé vacío», y quitarla es lo segundo.
fn pinned_body(line: &str) -> serde_json::Value {
    serde_json::json!({ "pinnedLine": line.trim() })
}

impl Docs {
    fn doc_path(&self) -> Option<String> {
        let target = self.state().target?;
        Some(format!("/api/v1/docs/{}/{}", kind_segment(target.kind), target.id))
    }

    /// Las versiones anteriores de la página que se lee, la más nueva primero
    /// (como las manda el servidor).
    pub async fn page_versions(&self) -> Result<Vec<DocPageVersion>, ApiError> {
        let (Some(base), Some(page)) = (self.doc_path(), self.state().page_id) else { return Ok(Vec::new()) };
        self.core.get_list(&format!("{base}/pages/{page}/versions")).await
    }

    /// Vuelve la página que se lee a una versión suya y la deja leyéndose así.
    pub async fn restore_page_version(&self, version_id: &str) -> Result<(), ApiError> {
        let (Some(base), Some(page)) = (self.doc_path(), self.state().page_id) else { return Ok(()) };
        self.core.call_ok("POST", &format!("{base}/pages/{page}/versions/{version_id}/restore"), Some(serde_json::json!({}))).await?;
        self.load_page(&page).await;
        self.reload_pages().await;
        Ok(())
    }

    /// Las páginas tiradas del documento, con cuántas se fueron con cada una.
    pub async fn trashed_pages(&self) -> Result<Vec<DocPageItem>, ApiError> {
        let Some(base) = self.doc_path() else { return Ok(Vec::new()) };
        self.core.get_list(&format!("{base}/pages?trashed=1")).await
    }

    /// Saca una página de la papelera, con lo que se fue con ella.
    pub async fn restore_trashed_page(&self, page_id: &str) -> Result<(), ApiError> {
        let Some(base) = self.doc_path() else { return Ok(()) };
        self.core.call_ok("POST", &format!("{base}/pages/{page_id}/restore"), Some(serde_json::json!({}))).await?;
        self.reload_pages().await;
        Ok(())
    }

    /// Manda a la papelera la página que se lee; al volver a pedir el árbol,
    /// ya no está y se vuelve a la portada.
    pub async fn trash_current_page(&self) -> Result<(), ApiError> {
        let (Some(base), Some(page)) = (self.doc_path(), self.state().page_id) else { return Ok(()) };
        self.core.call_ok("DELETE", &format!("{base}/pages/{page}"), None).await?;
        self.reload_pages().await;
        Ok(())
    }

    /// Cuántas páginas se irían a la papelera con la que se lee: ella y todo
    /// lo que cuelga de ella.
    pub fn pages_going_with_current(&self) -> u32 {
        let state = self.state();
        let Some(root) = state.page_id else { return 0 };
        let mut gone = std::collections::HashSet::from([root]);
        loop {
            let before = gone.len();
            for page in &state.pages {
                if page.parent_id.as_ref().is_some_and(|parent| gone.contains(parent)) {
                    gone.insert(page.id.clone());
                }
            }
            if gone.len() == before {
                return before as u32;
            }
        }
    }

    pub async fn rename_page(&self, page_id: &str, title: &str) -> Result<(), ApiError> {
        let Some(base) = self.doc_path() else { return Ok(()) };
        self.core.call_ok("PUT", &format!("{base}/pages/{page_id}"), Some(serde_json::json!({ "title": title.trim() }))).await?;
        self.reload_pages().await;
        if self.state().page_id.as_deref() == Some(page_id) {
            self.load_page(page_id).await;
        }
        Ok(())
    }

    /// Cambia quién responde del documento; `None` lo deja sin responsable.
    pub async fn set_maintainer(&self, user_id: Option<&str>) -> Result<(), ApiError> {
        self.patch_doc(serde_json::json!({ "maintainerId": user_id.unwrap_or("") })).await
    }

    pub async fn set_pinned_line(&self, line: &str) -> Result<(), ApiError> {
        self.patch_doc(pinned_body(line)).await
    }

    async fn patch_doc(&self, body: serde_json::Value) -> Result<(), ApiError> {
        let Some(path) = self.doc_path() else { return Ok(()) };
        let node = self.state().target.map(|target| target.id);
        let doc: DocInfo = self.core.call("PATCH", &path, Some(body)).await?;
        self.update(|state| {
            if state.target.as_ref().map(|target| &target.id) == node.as_ref() {
                state.info = Some(doc);
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(lines: &[PageDiffLine]) -> Vec<(PageDiffKind, &str)> {
        lines.iter().map(|line| (line.kind, line.text.as_str())).collect()
    }

    /// Volver a una versión enseña qué vuelve y qué se va, línea a línea y
    /// en orden; dos textos iguales no marcan nada.
    ///
    /// Roturas que atrapa: marcar al revés lo que vuelve y lo que se va;
    /// perder el orden de las líneas; marcar como cambiada una línea que
    /// sigue igual; olvidar la cola de uno de los dos textos.
    #[test]
    fn a_diff_says_what_comes_back_and_what_goes() {
        let diff = page_diff("uno\ndos\ntres", "uno\nDOS\ntres\ncuatro");
        assert_eq!(
            kinds(&diff),
            [(PageDiffKind::Same, "uno"), (PageDiffKind::Removed, "dos"), (PageDiffKind::Added, "DOS"), (PageDiffKind::Same, "tres"), (PageDiffKind::Added, "cuatro")]
        );
        assert!(page_diff("a\nb", "a\nb").iter().all(|line| line.kind == PageDiffKind::Same));
        assert_eq!(kinds(&page_diff("", "a")), [(PageDiffKind::Added, "a")]);
        assert_eq!(kinds(&page_diff("a", "")), [(PageDiffKind::Removed, "a")]);
        assert_eq!(kinds(&page_diff("a\nb\na", "a\nc\na")), [(PageDiffKind::Same, "a"), (PageDiffKind::Removed, "b"), (PageDiffKind::Added, "c"), (PageDiffKind::Same, "a")]);
    }

    /// Roturas que atrapa: el principio y el final comunes metidos en la
    /// tabla (dos versiones largas la hacían de cientos de MB), o un centro
    /// enorme sin tope.
    #[test]
    fn long_versions_only_compare_what_changed_and_a_huge_change_is_capped() {
        let old: Vec<String> = (0..5000).map(|n| format!("line {n}")).collect();
        let mut new = old.clone();
        new[2500] = "changed".into();
        let diff = page_diff(&old.join("\n"), &new.join("\n"));
        assert_eq!(diff.len(), 5001);
        assert_eq!(diff.iter().filter(|line| line.kind != PageDiffKind::Same).count(), 2);
        let other: Vec<String> = (0..3000).map(|n| format!("other {n}")).collect();
        let diff = page_diff(&old[..3000].join("\n"), &other.join("\n"));
        assert_eq!(diff.iter().filter(|line| line.kind == PageDiffKind::Removed).count(), 3000);
        assert_eq!(diff.iter().filter(|line| line.kind == PageDiffKind::Added).count(), 3000);
    }

    /// Quitar la línea fijada manda la cadena vacía, no omite el campo.
    ///
    /// Rotura que atrapa: omitir `pinnedLine` al vaciarla, que el servidor
    /// lee como «no tocar» y la línea vieja sigue ahí.
    #[test]
    fn clearing_the_pinned_line_sends_an_empty_string() {
        assert_eq!(pinned_body("  "), serde_json::json!({ "pinnedLine": "" }));
        assert_eq!(pinned_body(" Backend antes "), serde_json::json!({ "pinnedLine": "Backend antes" }));
    }
}
