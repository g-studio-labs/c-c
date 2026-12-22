//! La documentación de un nodo y el árbol que lleva a ella, para un teléfono.
//! Todo lo decide el core (`docs`, `doc_pages`, `doc_reading`, `docs_panel`);
//! aquí sólo se junta en una lectura, de una misma persona.

use cac_core::{
    brief_moment, doc_index, doc_link, DocIndexRow, DocBacklinkRow, DocHeader, DocHeading, DocLink, DocPageLink, DocPageRow, DocPiece, DocTarget, DocTreeRow, Locale, NodeKind, DOC_TABS,
};

use crate::doc_edit::doc_edit_view;
use crate::{CacCore, CacError, DocEditView};

/// Una pestaña de la portada.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DocTabChip {
    pub key: String,
    /// Clave del catálogo.
    pub label: String,
    /// Sin nada escrito: se pinta apagada.
    pub empty: bool,
    pub selected: bool,
}

/// Una decisión, con todo ya dicho.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DocDecisionCard {
    pub id: String,
    pub title: String,
    /// Markdown.
    pub body: String,
    pub tag: Option<String>,
    pub author: Option<String>,
    pub date: String,
    pub via_agent: bool,
    pub superseded: bool,
    /// «La sustituye X» o «Sustituye a X».
    pub note: Option<String>,
    /// De dónde salió.
    pub origin: String,
    pub origin_link: Option<String>,
    /// A qué se aplica.
    pub applies_to: Vec<String>,
}

/// Lo que pinta la pantalla de un documento.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DocView {
    /// De qué visita es (`Workspace.visit`): la de otra no se pinta.
    pub visit: u64,
    /// `None`: no hay documento abierto.
    pub target: Option<DocTarget>,
    pub header: Option<DocHeader>,
    pub tabs: Vec<DocTabChip>,
    pub on_page: bool,
    pub page_id: Option<String>,
    /// El de la página abierta.
    pub page_title: Option<String>,
    pub trail: Vec<DocPageLink>,
    pub children: Vec<DocPageLink>,
    pub backlinks: Vec<DocBacklinkRow>,
    pub page_rows: Vec<DocPageRow>,
    pub has_pages: bool,
    pub pages_error: Option<String>,
    /// El texto, en trozos; cada uno es markdown.
    pub pieces: Vec<DocPiece>,
    /// «En esta página».
    pub contents: Vec<DocHeading>,
    /// Al que hay que saltar; después, `doc_jump_done`.
    pub jump_piece: Option<u32>,
    pub decisions: Vec<DocDecisionCard>,
    /// Clave del catálogo que dice por qué no hay nada que leer.
    pub empty_reason: Option<String>,
    pub loading: bool,
    /// Falló la petición: se ofrece reintentar.
    pub failed: bool,
    /// Cambia con cada enlace que no se pudo abrir.
    pub link_failed: Option<u64>,
    /// Se ofrece «Editar».
    pub editable: bool,
    pub can_add_pages: bool,
    /// Lo que se está escribiendo; tapa a lo que se lee.
    pub edit: Option<DocEditView>,
}

/// La fecha de una decisión como el teléfono dice los momentos.
fn brief_day(instant: &str, locale: Locale) -> String {
    let here = |at: chrono::DateTime<chrono::FixedOffset>| at.with_timezone(&chrono::Local).naive_local();
    chrono::DateTime::parse_from_rfc3339(instant).map(|at| brief_moment(locale, here(at), chrono::Local::now().naive_local())).unwrap_or_default()
}

/// Lo que es un enlace de un texto de cac.
#[uniffi::export]
pub fn doc_link_of(href: String) -> DocLink {
    doc_link(&href)
}

#[uniffi::export]
impl CacCore {
    /// El árbol de Documentación: espacios, sus nodos y las páginas que se
    /// sepan de cada uno.
    pub fn doc_tree_rows(&self, query: String, locale: Locale) -> Vec<DocTreeRow> {
        let (_, rows) = self.within(|core| core.at_once(|core| core.docs().state().docs_tree_rows(&core.tree().state(), &query, locale)));
        rows
    }

    /// Lo documentado que necesita atención: viejo o sin responsable, lo más
    /// viejo arriba.
    pub fn doc_attention(&self, query: String, locale: Locale) -> Vec<DocIndexRow> {
        let (_, rows) = self.within(|core| {
            core.at_once(|core| {
                let tree = core.tree().state();
                doc_index(&tree.spaces, &tree.doc_marks, &query, true, locale).written
            })
        });
        rows
    }

    pub fn doc_view(&self, locale: Locale) -> DocView {
        let (visit, view) = self.within(|core| {
            core.at_once(|core| {
                let state = core.docs().state();
                let superadmin = core.session().is_some_and(|session| session.superadmin);
                let on_page = state.on_page();
                let tabs = DOC_TABS
                    .iter()
                    .map(|key| DocTabChip {
                        key: (*key).into(),
                        label: format!("work:docs.{key}"),
                        empty: state.tab_is_empty(key),
                        selected: !on_page && state.tab == *key,
                    })
                    .collect();
                let decisions = state
                    .shown_decisions()
                    .iter()
                    .map(|decision| {
                        let origin = decision.origin(locale);
                        DocDecisionCard {
                            id: decision.id.clone(),
                            title: decision.title.clone(),
                            body: decision.body.clone(),
                            tag: decision.tag.clone().filter(|tag| !tag.is_empty()),
                            author: decision.author_name.clone(),
                            date: brief_day(&decision.decided_at, locale),
                            via_agent: decision.via_agent(),
                            superseded: decision.is_superseded(),
                            note: state.decision_note(decision, locale),
                            origin: origin.text,
                            origin_link: origin.link,
                            applies_to: decision.links.iter().flatten().map(|link| link.label(locale)).collect(),
                        }
                    })
                    .collect();
                DocView {
                    visit: 0,
                    target: state.target.clone(),
                    header: state.header(locale, superadmin),
                    tabs,
                    on_page,
                    page_id: state.page_id.clone(),
                    page_title: state.page_title(locale),
                    trail: state.page_trail(locale),
                    children: state.page_children(locale),
                    backlinks: state.page_backlinks(locale),
                    page_rows: state.page_rows(locale),
                    has_pages: !state.pages.is_empty(),
                    pages_error: state.pages_error.clone(),
                    pieces: state.pieces(),
                    contents: state.contents(),
                    jump_piece: state.jump_piece(),
                    decisions,
                    empty_reason: state.empty_reason().map(str::to_string),
                    loading: state.loading || state.page_loading,
                    failed: if on_page { state.page_error.is_some() } else { state.error.is_some() },
                    link_failed: state.link_failed.as_ref().map(|failure| failure.serial),
                    editable: state.editable(),
                    can_add_pages: state.can_add_pages(),
                    edit: doc_edit_view(&state, locale),
                }
            })
        });
        DocView { visit, ..view }
    }

    /// Abre el documento de un nodo por su portada.
    pub async fn open_doc(&self, node_id: String) {
        self.run(move |core| async move { core.docs().open_node(&node_id).await }).await
    }

    /// Una página, del documento abierto o del de otro nodo.
    pub async fn open_doc_page(&self, node_id: String, page_id: String) {
        self.run(move |core| async move { core.docs().open_tree_page(&node_id, &page_id).await }).await
    }

    /// De una página a la portada.
    pub fn close_doc_page(&self) {
        self.within(|core| core.docs().close_page())
    }

    /// Al salir de la pantalla. Con texto sin guardar no cierra: pregunta.
    pub fn close_doc(&self) {
        self.within(|core| core.docs().close())
    }

    pub fn show_doc_tab(&self, key: String) {
        self.within(|core| core.docs().show_tab(&key))
    }

    /// Pliega o despliega un nodo del árbol; desplegar trae sus páginas.
    pub async fn toggle_doc_node(&self, kind: NodeKind, id: String) {
        self.run(move |core| async move { core.docs().toggle_node(kind, &id).await }).await
    }

    pub fn toggle_doc_page(&self, page_id: String) {
        self.within(|core| core.docs().toggle_page(&page_id))
    }

    /// Pestañas, páginas y secciones se abren aquí; lo de fuera (`Web`) lo
    /// abre la plataforma, y una tarea es de quien navegue (`doc_link_of`).
    pub async fn follow_doc_link(&self, href: String) {
        self.run(move |core| async move { core.docs().follow_link(&href).await }).await
    }

    pub fn doc_jump_done(&self) {
        self.within(|core| core.docs().jump_done())
    }

    pub fn dismiss_doc_link_failure(&self) {
        self.within(|core| core.docs().dismiss_link_failure())
    }

    /// Vuelve a pedir lo que se lee sin vaciarlo: al volver a la app, y en
    /// «Reintentar».
    pub async fn refresh_doc(&self) {
        self.run(|core| async move { core.docs().refresh().await }).await
    }

    /// Los bytes de una imagen de un texto, que piden la sesión. Sólo de este
    /// servidor.
    pub async fn doc_image(&self, path: String) -> Result<Vec<u8>, CacError> {
        self.run(move |core| async move { Ok(core.chat().file_bytes(&path).await?) }).await
    }
}
