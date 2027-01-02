//! Las notas personales para un teléfono. El árbol, el borrador, las preguntas
//! y el choque entre dispositivos son del core (`notes`); aquí se dicen.

use cac_core::task::Question;
use cac_core::{note_link_target, note_rows, text, text_with, Locale, NoteLink, NoteRow, NotesState};

use crate::CacCore;

#[derive(Debug, Clone, uniffi::Record)]
pub struct NoteEditView {
    /// Cambia con cada borrador, y cada tecla dice de cuál es.
    pub session: u64,
    pub title: String,
    /// Markdown.
    pub body: String,
    pub status: Option<String>,
    pub can_save: bool,
    pub saving: bool,
    pub error: Option<String>,
    pub previewing: bool,
    /// Se empieza por el título: la nota es nueva.
    pub focus_title: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct NoteTrashRow {
    pub id: String,
    pub title: String,
    /// Cuándo se borró; vacío si el servidor no lo dijo.
    pub deleted: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct NotesView {
    /// De qué visita es: la de otra no se pinta.
    pub visit: u64,
    pub rows: Vec<NoteRow>,
    /// Sin esto, «no hay páginas» se diría antes de saberlo.
    pub tree_loaded: bool,
    pub open_id: Option<String>,
    pub title: String,
    pub favorite: bool,
    /// Markdown; nada mientras llega.
    pub body: Option<String>,
    /// Las que cuelgan de ella y su texto no enlaza.
    pub children: Vec<NoteLink>,
    pub backlinks: Vec<NoteLink>,
    pub editable: bool,
    /// La nota abierta no llegó.
    pub failed: bool,
    pub problem: Option<String>,
    /// Otro dispositivo guardó antes: dónde quedó lo escrito.
    pub conflict: Option<String>,
    pub conflict_id: Option<String>,
    pub edit: Option<NoteEditView>,
    pub question: Option<Question>,
    pub search_results: Vec<NoteLink>,
    pub searching: bool,
    pub search_failed: Option<String>,
    pub trash_open: bool,
    pub trash_loading: bool,
    pub trash: Vec<NoteTrashRow>,
}

fn link(id: &str, title: &str, locale: Locale) -> NoteLink {
    NoteLink { id: id.to_string(), title: NotesState::shown_title(title, locale), excerpt: String::new() }
}

fn view_of(state: &NotesState, locale: Locale) -> NotesView {
    let detail = state.detail.as_ref().filter(|detail| Some(&detail.note.id) == state.open_id.as_ref());
    let rows = note_rows(state).into_iter().map(|row| NoteRow { title: NotesState::shown_title(&row.title, locale), ..row }).collect();
    NotesView {
        visit: 0,
        rows,
        tree_loaded: state.tree_loaded,
        open_id: state.open_id.clone(),
        // Si la nota no llega, el árbol ya sabe cómo se llama.
        title: detail
            .map(|detail| detail.note.title.as_str())
            .or_else(|| state.tree.iter().find(|item| Some(&item.id) == state.open_id.as_ref()).map(|item| item.title.as_str()))
            .map(|title| NotesState::shown_title(title, locale))
            .unwrap_or_default(),
        favorite: detail.is_some_and(|detail| detail.note.favorite),
        body: detail.map(|detail| detail.note.body.clone()),
        children: state.unlinked_children().into_iter().map(|item| link(&item.id, &item.title, locale)).collect(),
        backlinks: detail.map(|detail| detail.backlinks.iter().map(|one| link(&one.id, &one.title, locale)).collect()).unwrap_or_default(),
        editable: state.editable(),
        failed: state.detail_failed,
        problem: state.problem.as_ref().map(|problem| problem.phrase(locale)),
        conflict: state.conflict.as_ref().map(|conflict| text_with(locale, "work:notes.conflictBody", &[("name", &NotesState::shown_title(&conflict.title, locale))])),
        conflict_id: state.conflict.as_ref().map(|conflict| conflict.id.clone()),
        edit: state.edit.as_ref().map(|edit| NoteEditView {
            session: edit.session,
            title: edit.title.clone(),
            body: edit.body.clone(),
            status: edit.status(locale),
            can_save: edit.can_save(),
            saving: edit.saving,
            error: edit.error_phrase(locale),
            previewing: edit.previewing,
            focus_title: edit.focus_title,
        }),
        question: state.question(locale),
        search_results: state.search.results.iter().map(|one| NoteLink { title: NotesState::shown_title(&one.title, locale), ..one.clone() }).collect(),
        searching: state.search.searching,
        search_failed: state.search.failed.as_ref().map(|problem| problem.phrase(locale)),
        trash_open: state.trash.open,
        trash_loading: state.trash.loading,
        trash: state.trash.items.iter().map(|item| NoteTrashRow { id: item.id.clone(), title: NotesState::shown_title(&item.title, locale), deleted: item.deleted_on(locale) }).collect(),
    }
}

/// La nota a la que lleva un enlace de un texto, si es a una.
#[uniffi::export]
pub fn note_of_link(href: String) -> Option<String> {
    note_link_target(&href)
}

#[uniffi::export]
impl CacCore {
    pub fn notes_view(&self, locale: Locale) -> NotesView {
        let (visit, view) = self.within(|core| core.at_once(|core| view_of(&core.notes().state(), locale)));
        NotesView { visit, ..view }
    }

    /// Pone las notas delante y trae el árbol.
    pub async fn open_notes(&self) {
        self.run(|core| async move { core.notes().enter().await }).await
    }

    pub async fn open_note(&self, id: String) {
        self.run(move |core| async move { core.notes().open(&id).await }).await
    }

    pub fn close_note(&self) {
        self.within(|core| core.notes().close())
    }

    pub fn toggle_note_fold(&self, id: String) {
        self.within(|core| core.notes().toggle_fold(&id))
    }

    pub fn start_note_edit(&self) -> bool {
        self.within(|core| core.notes().start_edit())
    }

    /// Cada tecla. La de un borrador que ya no está se tira.
    pub fn draft_note_title(&self, session: u64, title: String) {
        self.within(|core| {
            if core.notes().state().edit.is_some_and(|edit| edit.session == session) {
                core.notes().draft_title(&title);
            }
        })
    }

    pub fn draft_note_body(&self, session: u64, body: String) {
        self.within(|core| {
            if core.notes().state().edit.is_some_and(|edit| edit.session == session) {
                core.notes().draft_body(&body);
            }
        })
    }

    pub fn show_note_preview(&self, on: bool) {
        self.within(|core| core.notes().show_preview(on))
    }

    pub fn cancel_note_edit(&self) {
        self.within(|core| core.notes().cancel_edit())
    }

    /// `locale`: el título que se guarda a una nota que se deja sin él.
    pub async fn save_note(&self, locale: Locale) {
        self.run(move |core| async move { core.notes().save(&text(locale, "work:notes.untitled")).await }).await
    }

    pub async fn answer_note_question(&self, yes: bool) {
        self.run(move |core| async move { core.notes().answer(yes).await }).await
    }

    pub async fn create_note(&self, parent_id: Option<String>) {
        self.run(move |core| async move { core.notes().create(parent_id.as_deref(), "").await }).await
    }

    /// Pregunta antes: se contesta con `answer_note_question`.
    pub fn ask_delete_note(&self, id: String) {
        self.within(|core| core.notes().ask_delete(&id))
    }

    pub async fn toggle_note_favorite(&self, id: String) {
        self.run(move |core| async move { core.notes().toggle_favorite(&id).await }).await
    }

    pub fn dismiss_note_problem(&self) {
        self.within(|core| core.notes().dismiss_problem())
    }

    pub fn dismiss_note_conflict(&self) {
        self.within(|core| core.notes().dismiss_conflict())
    }

    pub async fn search_notes(&self, query: String) {
        self.run(move |core| async move { core.notes().search(&query).await }).await
    }

    pub async fn open_note_trash(&self) {
        self.run(|core| async move { core.notes().open_trash().await }).await
    }

    pub fn close_note_trash(&self) {
        self.within(|core| core.notes().close_trash())
    }

    /// Vuelve con lo que colgaba de ella.
    pub async fn restore_note(&self, id: String) {
        self.run(move |core| async move { core.notes().restore(&id).await }).await
    }

    /// Las dos preguntan antes: se contestan con `answer_note_question`.
    pub fn ask_purge_note(&self, id: String) {
        self.within(|core| core.notes().ask_purge(&id))
    }

    pub fn ask_empty_note_trash(&self) {
        self.within(|core| core.notes().ask_empty_trash())
    }
}
