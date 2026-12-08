//! Cuidar un documento ya escrito: el historial de una página y volver a una
//! versión, la papelera, renombrar, y cambiar quién responde o la línea fijada
//! (`DocHistory.tsx`, `DocPageTrash.tsx`, `DocHeader.tsx`, `PinnedLine.tsx`).
//!
//! Todo va a rutas que el servidor ya tiene; aquí sólo se llaman y se deja el
//! estado al día con lo que contestan. Nada destruye: tirar una página la
//! manda a la papelera y volver a una versión guarda también lo de ahora.

use serde::{Deserialize, Serialize};

use crate::comms::Conversation;
use crate::dates::short_date;
use crate::doc_header::DocInfo;
use crate::doc_pages::DocPageItem;
use crate::docs::{kind_segment, DocTarget, Docs};
use crate::error::ApiError;
use crate::mywork::filter::fold;
use crate::texts::{text, text_with, Locale};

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

/// Una fila del diff ya plegado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FoldedRow {
    Line(PageDiffLine),
    /// Tantas líneas sin cambios (`work:docs.unchangedLines`).
    Skipped(usize),
}

/// Pliega las líneas iguales que quedan a más de `context` de un cambio
/// (`lineDiff` en `app/src/lib/line-diff.ts`, con `context = 3`). Sin ningún
/// cambio no hay qué enseñar y todo es una fila plegada.
pub fn fold_diff(lines: &[PageDiffLine], context: usize) -> Vec<FoldedRow> {
    let mut near = vec![false; lines.len()];
    for (at, line) in lines.iter().enumerate() {
        if line.kind != PageDiffKind::Same {
            let from = at.saturating_sub(context);
            let to = (at + context).min(lines.len() - 1);
            near[from..=to].iter_mut().for_each(|mark| *mark = true);
        }
    }
    let mut out = Vec::new();
    let mut skipped = 0;
    for (line, near) in lines.iter().zip(near) {
        if near {
            if skipped > 0 {
                out.push(FoldedRow::Skipped(skipped));
                skipped = 0;
            }
            out.push(FoldedRow::Line(line.clone()));
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 {
        out.push(FoldedRow::Skipped(skipped));
    }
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

/// Un sitio al que se puede colgar una página. `id: None` es la portada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveTarget {
    pub id: Option<String>,
    pub title: String,
    pub depth: u32,
    /// Una página no cuelga de sí misma ni de lo suyo: se enseña, pero no se
    /// elige.
    pub allowed: bool,
    /// Ya cuelga de aquí.
    pub current: bool,
}

/// Dónde se puede colgar `moving`: la portada y el árbol en su orden. De la
/// propia página sólo se enseña ella, atenuada; lo que cuelga de ella no
/// sale (`MovePageDialog.tsx`). `untitled` es el nombre de una sin título.
pub fn move_targets(pages: &[DocPageItem], moving: &str, home: &str, untitled: &str) -> Vec<MoveTarget> {
    let parent = pages.iter().find(|page| page.id == moving).and_then(|page| page.parent_id.clone());
    let mut out = vec![MoveTarget { id: None, title: home.to_string(), depth: 0, allowed: true, current: parent.is_none() }];
    walk_targets(pages, None, 1, moving, parent.as_deref(), untitled, &mut out);
    out
}

fn walk_targets(pages: &[DocPageItem], under: Option<&str>, depth: u32, moving: &str, parent: Option<&str>, untitled: &str, out: &mut Vec<MoveTarget>) {
    for page in pages.iter().filter(|page| page.parent_id.as_deref() == under) {
        let is_moving = page.id == moving;
        let title = if page.title.trim().is_empty() { untitled.to_string() } else { page.title.clone() };
        out.push(MoveTarget { id: Some(page.id.clone()), title, depth, allowed: !is_moving, current: parent == Some(page.id.as_str()) });
        if !is_moving {
            walk_targets(pages, Some(&page.id), depth + 1, moving, parent, untitled, out);
        }
    }
}

/// El cuerpo de mover `moving` a `parent`: al final de sus hijas, sin contar
/// a ella misma si ya era una. `parentId` nulo es la portada.
fn move_body(pages: &[DocPageItem], moving: &str, parent: Option<&str>) -> serde_json::Value {
    let last = pages.iter().filter(|page| page.parent_id.as_deref() == parent && page.id != moving).last();
    let mut body = serde_json::json!({ "parentId": parent });
    if let Some(last) = last {
        body["afterId"] = serde_json::Value::String(last.id.clone());
    }
    body
}

/// El cuerpo de soltar `dragged` sobre `target`: antes o después, hermana
/// suya; dentro, al final de sus hijas. `None` si el gesto no vale: sobre sí
/// misma, sobre algo de lo que cuelga de ella, o sobre una página que no está.
pub fn drop_page_body(pages: &[DocPageItem], dragged: &str, target: &str, at: crate::tree::DropWhere) -> Option<serde_json::Value> {
    use crate::tree::DropWhere;
    let target_page = pages.iter().find(|page| page.id == target)?;
    pages.iter().find(|page| page.id == dragged)?;
    let mut ancestor = Some(target_page);
    while let Some(page) = ancestor {
        if page.id == dragged {
            return None;
        }
        ancestor = page.parent_id.as_deref().and_then(|parent| pages.iter().find(|candidate| candidate.id == parent));
    }
    Some(match at {
        DropWhere::Inside => move_body(pages, dragged, Some(target)),
        DropWhere::Before => serde_json::json!({ "parentId": target_page.parent_id, "beforeId": target }),
        DropWhere::After => serde_json::json!({ "parentId": target_page.parent_id, "afterId": target }),
    })
}

/// Qué parte de un documento se manda a una conversación.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareWhat {
    Whole,
    Page { id: String, title: String },
    Tab { key: String },
}

/// El mensaje con el que un documento llega a una conversación: su título
/// con el enlace que lo abre en la app y cuándo se revisó por última vez
/// (`ShareDoc.tsx`).
pub fn doc_share_message(locale: Locale, target: &DocTarget, what: &ShareWhat, reviewed_at: Option<&str>) -> String {
    let (title, href) = share_title_and_link(locale, target, what);
    let reviewed = reviewed_at
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .map(|at| text_with(locale, "work:docs.reviewedOn", &[("date", &short_date(locale, at.with_timezone(&chrono::Local).date_naive()))]))
        .unwrap_or_else(|| text(locale, "work:docs.neverReviewed"));
    format!("📄 **[{title}]({href})**\n{reviewed}")
}

/// El título que se enseña y el enlace interno de lo que se manda.
pub fn share_title_and_link(locale: Locale, target: &DocTarget, what: &ShareWhat) -> (String, String) {
    let base = format!("/tasks?doc={}:{}", kind_segment(target.kind), target.id);
    match what {
        ShareWhat::Whole => (target.name.clone(), base),
        ShareWhat::Page { id, title } => {
            let title = if title.trim().is_empty() { text(locale, "work:docs.untitled") } else { title.clone() };
            (format!("{} · {title}", target.name), format!("{base}&page={id}"))
        }
        ShareWhat::Tab { key } => (format!("{} · {}", target.name, text(locale, &format!("work:docs.{key}"))), format!("{base}&tab={key}")),
    }
}

/// A dónde se puede mandar un documento: un canal o un directo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareDestination {
    pub conversation: Conversation,
    pub label: String,
    pub channel: bool,
}

impl Docs {
    /// Los canales y los directos que casan con lo escrito, los canales
    /// primero, sin acentos ni mayúsculas.
    pub fn share_destinations(&self, query: &str) -> Vec<ShareDestination> {
        let comms = self.core.comms().state();
        let term = fold(query.trim());
        let channels = comms.channels.iter().map(|channel| ShareDestination { conversation: Conversation::Channel { space_id: channel.space_id.clone() }, label: channel.name.clone(), channel: true });
        let directs = comms.directs.iter().map(|direct| ShareDestination { conversation: Conversation::Direct { conversation_id: direct.conversation_id.clone() }, label: direct.shown_name().to_string(), channel: false });
        channels.chain(directs).filter(|destination| term.is_empty() || fold(&destination.label).contains(&term)).collect()
    }

    /// Manda el documento (o una parte) a una conversación, como un mensaje
    /// normal: hereda los no leídos, los avisos y el hilo.
    pub async fn share_to(&self, conversation: Conversation, what: &ShareWhat, locale: Locale) -> Result<(), ApiError> {
        let state = self.state();
        let Some(target) = state.target else { return Ok(()) };
        let reviewed = state.info.as_ref().and_then(|info| info.reviewed_at.clone());
        let body = doc_share_message(locale, &target, what, reviewed.as_deref());
        self.core.chat().send(conversation, body, None).await
    }

    /// Las versiones anteriores de la pestaña que se lee (`DocHistory.tsx`),
    /// la más nueva primero. Traen el mismo cuerpo que las de una página; su
    /// título viene vacío.
    pub async fn tab_versions(&self) -> Result<Vec<DocPageVersion>, ApiError> {
        let Some(base) = self.doc_path() else { return Ok(Vec::new()) };
        let tab = self.state().tab;
        self.core.get_list(&format!("{base}/versions?tab={tab}")).await
    }

    /// Vuelve una pestaña a una versión suya. Restaurar también es un
    /// guardado: lo de ahora queda en el historial.
    pub async fn restore_tab_version(&self, version_id: &str) -> Result<(), ApiError> {
        let Some(base) = self.doc_path() else { return Ok(()) };
        self.core.call_ok("POST", &format!("{base}/versions/{version_id}/restore"), Some(serde_json::json!({}))).await?;
        self.refresh().await;
        Ok(())
    }

    /// Cuelga una página de otra, o de la portada, al final de sus hijas.
    pub async fn move_page(&self, page_id: &str, parent: Option<&str>) -> Result<(), ApiError> {
        let Some(base) = self.doc_path() else { return Ok(()) };
        let body = move_body(&self.state().pages, page_id, parent);
        self.core.call_ok("POST", &format!("{base}/pages/{page_id}/move"), Some(body)).await?;
        self.reload_pages().await;
        if self.state().page_id.as_deref() == Some(page_id) {
            self.load_page(page_id).await;
        }
        Ok(())
    }

    /// Suelta una página sobre otra: antes, después o dentro.
    pub async fn drop_page(&self, page_id: &str, target_id: &str, at: crate::tree::DropWhere) -> Result<(), ApiError> {
        let Some(base) = self.doc_path() else { return Ok(()) };
        let Some(body) = drop_page_body(&self.state().pages, page_id, target_id, at) else { return Ok(()) };
        if let Err(error) = self.core.call_ok("POST", &format!("{base}/pages/{page_id}/move"), Some(body)).await {
            self.core.tell_failure("work:docs.errMove", &error);
            return Err(error);
        }
        self.reload_pages().await;
        if self.state().page_id.as_deref() == Some(page_id) {
            self.load_page(page_id).await;
        }
        Ok(())
    }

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
        let Some(page) = self.state().page_id else { return Ok(()) };
        self.trash_page(&page).await
    }

    /// Manda a la papelera una página del árbol, la que se lea o no, con lo
    /// que cuelga de ella.
    pub async fn trash_page(&self, page_id: &str) -> Result<(), ApiError> {
        let Some(base) = self.doc_path() else { return Ok(()) };
        self.core.call_ok("DELETE", &format!("{base}/pages/{page_id}"), None).await?;
        self.reload_pages().await;
        Ok(())
    }

    /// Cuántas páginas se irían a la papelera con la que se lee: ella y todo
    /// lo que cuelga de ella.
    pub fn pages_going_with_current(&self) -> u32 {
        let Some(root) = self.state().page_id else { return 0 };
        self.pages_going_with(&root)
    }

    /// Lo mismo para cualquier página del árbol.
    pub fn pages_going_with(&self, root: &str) -> u32 {
        let state = self.state();
        let mut gone = std::collections::HashSet::from([root.to_string()]);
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
    /// Lo igual lejos de un cambio se pliega, y lo cercano se queda.
    ///
    /// Roturas que atrapa: plegar también lo que está pegado al cambio (se
    /// pierde el contexto); no plegar nada; contar mal las saltadas; romper
    /// con un diff vacío.
    #[test]
    fn unchanged_lines_far_from_a_change_are_folded() {
        let numbered: String = (1..=12).map(|n| format!("l{n}\n")).collect();
        let edited = numbered.replace("l6\n", "six\n");
        let rows = fold_diff(&page_diff(&numbered, &edited), 2);
        assert_eq!(rows.first(), Some(&FoldedRow::Skipped(3)));
        assert_eq!(rows.last(), Some(&FoldedRow::Skipped(4)));
        let shown = rows.iter().filter(|row| matches!(row, FoldedRow::Line(_))).count();
        assert_eq!(shown, 2 + 2 + 2, "dos de contexto a cada lado de un cambio de dos líneas");
        assert_eq!(fold_diff(&page_diff("a\nb\n", "a\nb\n"), 3), [FoldedRow::Skipped(2)]);
        assert!(fold_diff(&[], 3).is_empty());
    }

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

    fn item(id: &str, parent: Option<&str>, title: &str) -> DocPageItem {
        DocPageItem { id: id.into(), parent_id: parent.map(str::to_string), title: title.into(), ..DocPageItem::default() }
    }

    /// Mover enseña la portada y el árbol, con la propia página atenuada y sin
    /// bajar a lo que cuelga de ella, y marca de dónde cuelga ahora.
    ///
    /// Roturas que atrapa: ofrecer colgarla de sí misma o de una hija (un
    /// ciclo); enseñar las hijas de la propia página; no marcar la madre
    /// actual; perder el orden del árbol.
    #[test]
    fn move_targets_never_offer_the_page_or_what_hangs_from_it() {
        let pages = [item("a", None, "A"), item("b", Some("a"), "B"), item("c", Some("b"), "C"), item("d", None, "")];
        let targets = move_targets(&pages, "b", "Inicio", "Sin título");
        let rows: Vec<_> = targets.iter().map(|t| (t.id.as_deref(), t.title.as_str(), t.depth, t.allowed, t.current)).collect();
        assert_eq!(rows, [(None, "Inicio", 0, true, false), (Some("a"), "A", 1, true, true), (Some("b"), "B", 2, false, false), (Some("d"), "Sin título", 1, true, false)]);
        assert!(move_targets(&pages, "a", "Inicio", "x")[0].current);
    }

    /// Al final de las hijas del destino, sin contarse a sí misma; sin hijas
    /// no hay `afterId`; la portada es `parentId` nulo.
    ///
    /// Roturas que atrapa: colocarla tras sí misma al «mover» dentro de su
    /// misma madre; mandar la cadena vacía en vez de nulo para la portada;
    /// mandar `afterId` sin hermanas.
    #[test]
    fn a_move_goes_after_the_last_child_of_the_destination() {
        let pages = [item("a", None, "A"), item("b", Some("a"), "B"), item("c", Some("a"), "C"), item("d", None, "D")];
        assert_eq!(move_body(&pages, "d", Some("a")), serde_json::json!({ "parentId": "a", "afterId": "c" }));
        assert_eq!(move_body(&pages, "c", Some("a")), serde_json::json!({ "parentId": "a", "afterId": "b" }));
        assert_eq!(move_body(&pages, "b", None), serde_json::json!({ "parentId": null, "afterId": "d" }));
        assert_eq!(move_body(&pages, "a", Some("d")), serde_json::json!({ "parentId": "d" }));
    }

    /// Soltar sobre una página la ordena junto a ella o dentro, y no deja
    /// meter una página en lo que cuelga de ella.
    ///
    /// Roturas que atrapa: «dentro» sin colgarla al final; perder la madre de
    /// la destinataria al soltar al lado; aceptar un ciclo.
    #[test]
    fn dropping_a_page_orders_it_beside_or_inside_and_never_into_itself() {
        use crate::tree::DropWhere::*;
        let pages = [item("a", None, "A"), item("b", Some("a"), "B"), item("c", Some("a"), "C"), item("d", None, "D")];
        assert_eq!(drop_page_body(&pages, "d", "c", Before), Some(serde_json::json!({ "parentId": "a", "beforeId": "c" })));
        assert_eq!(drop_page_body(&pages, "d", "b", After), Some(serde_json::json!({ "parentId": "a", "afterId": "b" })));
        assert_eq!(drop_page_body(&pages, "c", "d", Before), Some(serde_json::json!({ "parentId": null, "beforeId": "d" })));
        assert_eq!(drop_page_body(&pages, "d", "a", Inside), Some(serde_json::json!({ "parentId": "a", "afterId": "c" })));
        assert_eq!(drop_page_body(&pages, "a", "c", Inside), None);
        assert_eq!(drop_page_body(&pages, "a", "b", After), None);
        assert_eq!(drop_page_body(&pages, "a", "a", Before), None);
        assert_eq!(drop_page_body(&pages, "a", "nope", Before), None);
    }

    /// El mensaje lleva el título y un enlace por id (la página), por clave
    /// (la pestaña) o sólo el documento, y la frescura.
    ///
    /// Roturas que atrapa: el enlace de una página por título (se rompe al
    /// renombrar); mandar la pestaña de la portada estando en una página;
    /// perder «Sin revisar nunca».
    #[test]
    fn the_share_message_links_what_is_shared() {
        let target = DocTarget { kind: crate::NodeKind::Space, id: "s1".into(), name: "Espacio".into() };
        let whole = doc_share_message(Locale::Es, &target, &ShareWhat::Whole, None);
        assert_eq!(whole, "📄 **[Espacio](/tasks?doc=space:s1)**\nSin revisar nunca");
        let page = doc_share_message(Locale::Es, &target, &ShareWhat::Page { id: "p1".into(), title: "".into() }, None);
        assert!(page.starts_with("📄 **[Espacio · Sin título](/tasks?doc=space:s1&page=p1)**"), "{page}");
        let tab = doc_share_message(Locale::Es, &target, &ShareWhat::Tab { key: "runbook".into() }, None);
        assert!(tab.starts_with("📄 **[Espacio · Runbook](/tasks?doc=space:s1&tab=runbook)**"), "{tab}");
        assert!(doc_share_message(Locale::Es, &target, &ShareWhat::Whole, Some("2026-06-02T12:00:00Z")).contains("Revisado el"));
    }
}
