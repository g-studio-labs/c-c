//! What someone was writing when their session ended under them.
//!
//! Signing out by hand asks first. A session that expires cannot: the text is
//! put aside here, and comes back when that same person does. Nobody else
//! gets it, and it lives as long as the process: it is never stored.

use std::collections::HashMap;
use std::sync::Arc;

use crate::chat_drafts::DraftData;
use crate::comms::Conversation;

use crate::docs::DocsState;
use crate::notes::NotesState;
use crate::person::Person;
use crate::Core;

pub(crate) struct KeptWriting {
    /// Whose it is: the id of their session.
    person: String,
    docs: Option<DocsState>,
    notes: Option<NotesState>,
    chat: HashMap<Conversation, DraftData>,
}

impl KeptWriting {
    pub(crate) fn is_of(&self, owner: &str) -> bool {
        self.person == owner
    }
}

impl Core {
    /// Puts aside what `left` has not saved.
    pub(crate) fn keep_writing(&self, left: &Person) {
        let Some(held) = left.held() else { return };
        let docs = left.docs.lock().expect("docs lock").unsaved();
        let notes = left.notes.lock().expect("notes lock").unsaved();
        let chat = left.chat.lock().expect("chat lock").drafts.clone();
        if docs.is_some() || notes.is_some() || !chat.is_empty() {
            self.inner.kept_writing.lock().expect("kept lock").push(KeptWriting { person: held.session.id.clone(), docs, notes, chat });
        }
        // Lo último tecleado puede no estar aún en disco. Ya apartado, que es
        // de donde sale.
        Core { inner: self.inner.clone(), tied: None }.save_drafts(&held.session.id);
    }

    /// Gives whoever has just come in what they left half written.
    pub(crate) fn give_back_writing(&self) {
        let person = self.person();
        let Some(held) = person.held() else { return };
        let kept = {
            let mut all = self.inner.kept_writing.lock().expect("kept lock");
            all.iter().position(|kept| kept.person == held.session.id).map(|at| all.remove(at))
        };
        let Some(kept) = kept else {
            self.restore_saved_drafts(&held.session.id);
            return;
        };
        person.chat.lock().expect("chat lock").drafts = kept.chat;
        if let Some(docs) = kept.docs {
            *person.docs.lock().expect("docs lock") = docs;
        }
        if let Some(notes) = kept.notes {
            person.notes.lock().expect("notes lock").take_up(notes);
        }
        // Lo que no estaba apartado (comentarios) sale del disco.
        self.restore_saved_drafts(&held.session.id);
    }

    /// Lo apartado de `owner`, si su sesión terminó con algo a medias.
    pub(crate) fn kept_of(&self, owner: &str) -> Option<(Option<DocsState>, Option<NotesState>, HashMap<Conversation, DraftData>)> {
        let all = self.inner.kept_writing.lock().expect("kept lock");
        all.iter().find(|kept| kept.person == owner).map(|kept| (kept.docs.clone(), kept.notes.clone(), kept.chat.clone()))
    }

    /// Lleva la respuesta de un guardado al borrador que lo mandó, esté donde
    /// esté: en manos de quien escribe o apartado porque su sesión terminó con
    /// el guardado en camino. Con `seat_change`, para que no esté entre los dos
    /// sitios. Dice si ese borrador seguía existiendo.
    pub(crate) fn settle_docs(&self, session: u64, settle: impl FnOnce(&mut DocsState)) -> bool {
        let change = self.inner.seat_change.lock().expect("seat lock");
        {
            let mut all = self.inner.kept_writing.lock().expect("kept lock");
            let ours = |docs: &DocsState| docs.edit.as_ref().is_some_and(|edit| edit.session == session);
            if let Some(kept) = all.iter_mut().find(|kept| kept.docs.as_ref().is_some_and(ours)) {
                if let Some(docs) = kept.docs.as_mut() {
                    settle(docs);
                    if docs.edit.is_none() {
                        kept.docs = None;
                    }
                }
                let owner = kept.person.clone();
                all.retain(|kept| kept.docs.is_some() || kept.notes.is_some() || !kept.chat.is_empty());
                drop(all);
                // Guardado mientras estaba fuera: el disco no lo devuelve.
                Core { inner: self.inner.clone(), tied: None }.settled(&owner);
                return true;
            }
        }
        let now = Core { inner: self.inner.clone(), tied: None }.seated();
        let state = {
            let mut docs = now.own().docs.lock().expect("docs lock");
            if docs.edit.as_ref().map(|edit| edit.session) != Some(session) {
                return false;
            }
            settle(&mut docs);
            docs.clone()
        };
        drop(change);
        now.drafts_changed();
        now.tell(|to| to.docs_changed(state));
        true
    }

    /// Lo mismo para una nota.
    pub(crate) fn settle_notes(&self, session: u64, settle: impl FnOnce(&mut NotesState)) {
        let change = self.inner.seat_change.lock().expect("seat lock");
        {
            let mut all = self.inner.kept_writing.lock().expect("kept lock");
            let ours = |notes: &NotesState| notes.edit.as_ref().is_some_and(|edit| edit.session == session);
            if let Some(kept) = all.iter_mut().find(|kept| kept.notes.as_ref().is_some_and(ours)) {
                if let Some(notes) = kept.notes.as_mut() {
                    settle(notes);
                    // El aviso de la copia por conflicto se enseña al volver.
                    if notes.edit.is_none() && notes.conflict.is_none() {
                        kept.notes = None;
                    }
                }
                let owner = kept.person.clone();
                all.retain(|kept| kept.docs.is_some() || kept.notes.is_some() || !kept.chat.is_empty());
                drop(all);
                Core { inner: self.inner.clone(), tied: None }.settled(&owner);
                return;
            }
        }
        let now = Core { inner: self.inner.clone(), tied: None }.seated();
        let state = {
            let mut notes = now.own().notes.lock().expect("notes lock");
            // A otra persona no le llega nada: sólo a quien lo mandó, o al
            // borrador devuelto.
            if !Arc::ptr_eq(&now.person(), &self.person()) && !notes.state.edit.as_ref().is_some_and(|edit| edit.session == session) {
                return;
            }
            settle(&mut notes.state);
            notes.state.clone()
        };
        drop(change);
        now.drafts_changed();
        now.tell(|to| to.notes_changed(state));
    }

    /// Whether closing the app would lose documentation of someone who is out.
    pub(crate) fn keeps_docs(&self) -> bool {
        self.inner.kept_writing.lock().expect("kept lock").iter().any(|kept| kept.docs.is_some())
    }

    pub(crate) fn keeps_notes(&self) -> bool {
        self.inner.kept_writing.lock().expect("kept lock").iter().any(|kept| kept.notes.as_ref().is_some_and(|notes| notes.edit.is_some()))
    }
}
