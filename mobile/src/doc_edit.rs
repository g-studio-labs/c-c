//! Escribir la documentación desde un teléfono. El borrador, el choque y lo que
//! se pregunta antes de perder texto son del core (`doc_edit`); aquí se dice.

use cac_core::task::Question;
use cac_core::{DocsState, Locale};

use crate::CacCore;

/// Lo que se está escribiendo, con todo ya dicho.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DocEditView {
    /// Cambia con cada borrador: la caja se vuelve a llenar cuando cambia, y
    /// cada tecla dice de cuál es.
    pub session: u64,
    /// «Página nueva»; nada al editar lo que ya existe.
    pub heading: Option<String>,
    pub has_title: bool,
    pub title: String,
    /// Markdown.
    pub body: String,
    /// «Guardando» o «sin guardar».
    pub status: Option<String>,
    pub can_save: bool,
    pub saving: bool,
    pub error: Option<String>,
    /// Alguien guardó en medio: el aviso, y lo que hay guardado.
    pub conflict: Option<String>,
    pub theirs: Option<String>,
    pub showing_theirs: bool,
    pub previewing: bool,
    /// Se contesta con `answer_doc_question`.
    pub question: Option<Question>,
}

pub(crate) fn doc_edit_view(state: &DocsState, locale: Locale) -> Option<DocEditView> {
    let edit = state.edit.as_ref()?;
    Some(DocEditView {
        session: edit.session,
        heading: state.edit_heading(locale),
        has_title: edit.has_title(),
        title: edit.title.clone(),
        body: edit.body.clone(),
        status: edit.status(locale),
        can_save: edit.can_save(),
        saving: edit.saving,
        error: edit.error_phrase(locale),
        conflict: edit.conflict_phrase(locale),
        theirs: edit.conflict.as_ref().map(|conflict| conflict.body.clone()),
        showing_theirs: edit.showing_theirs,
        previewing: edit.previewing,
        question: edit.question(locale),
    })
}

#[uniffi::export]
impl CacCore {
    /// Empieza a escribir la pestaña o la página que se lee.
    pub fn start_doc_edit(&self) -> bool {
        self.within(|core| core.docs().start_edit())
    }

    /// Una página nueva: no existe hasta guardarla.
    pub fn new_doc_page(&self, parent_id: Option<String>) {
        self.within(|core| core.docs().new_page(parent_id.as_deref()))
    }

    /// Cada tecla. La de un borrador que ya no está se tira.
    pub fn draft_doc_body(&self, session: u64, body: String) {
        self.within(|core| {
            if core.docs().state().edit.is_some_and(|edit| edit.session == session) {
                core.docs().draft_body(&body);
            }
        })
    }

    pub fn draft_doc_title(&self, session: u64, title: String) {
        self.within(|core| {
            if core.docs().state().edit.is_some_and(|edit| edit.session == session) {
                core.docs().draft_title(&title);
            }
        })
    }

    pub fn show_doc_preview(&self, on: bool) {
        self.within(|core| core.docs().show_preview(on))
    }

    /// Tras un choque: lo que hay guardado, o lo propio.
    pub fn show_doc_theirs(&self, on: bool) {
        self.within(|core| core.docs().show_theirs(on))
    }

    /// «Cancelar»: con texto sin guardar, pregunta.
    pub fn cancel_doc_edit(&self) {
        self.within(|core| core.docs().cancel_edit())
    }

    pub fn ask_doc_load_theirs(&self) {
        self.within(|core| core.docs().ask_load_theirs())
    }

    pub fn ask_doc_overwrite(&self) {
        self.within(|core| core.docs().ask_overwrite())
    }

    pub async fn answer_doc_question(&self, yes: bool) {
        self.run(move |core| async move { core.docs().answer(yes).await }).await
    }

    pub async fn save_doc(&self) {
        self.run(|core| async move { core.docs().save().await }).await
    }
}
