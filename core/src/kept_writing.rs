//! What someone was writing when their session ended under them.
//!
//! Signing out by hand asks first. A session that expires cannot: the text is
//! put aside here, and comes back when that same person does. Nobody else
//! gets it, and it lives as long as the process: it is never stored.

use crate::docs::DocsState;
use crate::notes::NotesState;
use crate::person::Person;
use crate::Core;

pub(crate) struct KeptWriting {
    /// Whose it is: the id of their session.
    person: String,
    docs: Option<DocsState>,
    notes: Option<NotesState>,
}

impl Core {
    /// Puts aside what `left` has not saved.
    pub(crate) fn keep_writing(&self, left: &Person) {
        let Some(held) = left.held() else { return };
        let docs = left.docs.lock().expect("docs lock").unsaved();
        let notes = left.notes.lock().expect("notes lock").unsaved();
        if docs.is_some() || notes.is_some() {
            self.inner.kept_writing.lock().expect("kept lock").push(KeptWriting { person: held.session.id, docs, notes });
        }
    }

    /// Gives whoever has just come in what they left half written.
    pub(crate) fn give_back_writing(&self) {
        let person = self.person();
        let Some(held) = person.held() else { return };
        let kept = {
            let mut all = self.inner.kept_writing.lock().expect("kept lock");
            all.iter().position(|kept| kept.person == held.session.id).map(|at| all.remove(at))
        };
        let Some(kept) = kept else { return };
        if let Some(docs) = kept.docs {
            *person.docs.lock().expect("docs lock") = docs;
        }
        if let Some(notes) = kept.notes {
            person.notes.lock().expect("notes lock").take_up(notes);
        }
    }

    /// Whether closing the app would lose documentation of someone who is out.
    pub(crate) fn keeps_docs(&self) -> bool {
        self.inner.kept_writing.lock().expect("kept lock").iter().any(|kept| kept.docs.is_some())
    }

    pub(crate) fn keeps_notes(&self) -> bool {
        self.inner.kept_writing.lock().expect("kept lock").iter().any(|kept| kept.notes.is_some())
    }
}
