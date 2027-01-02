//! Lo escrito sin guardar, en disco: que sobreviva a que el sistema cierre la
//! app. Un registro por persona en `Storage` (el mismo cifrado que la sesión).
//!
//! Se escribe agrupado mientras se teclea y al momento cuando algo se quita
//! (guardado, enviado, descartado). Salir a mano lo borra; que la sesión
//! caduque, no. Nada de su contenido va a ningún registro.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::MutexGuard;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::chat_drafts::DraftData;
use crate::comms::Conversation;
use crate::doc_edit::{DocEdit, DocEditWhat};
use crate::docs::{DocTarget, DocsState};
use crate::drafts::CommentDraft;
use crate::nav::NodeKind;
use crate::notes::{NoteEdit, NotesState};
use crate::Core;

/// Un texto mayor que esto no se guarda en disco: sigue en memoria.
const MAX_ITEM_BYTES: usize = 256 * 1024;
/// Y el registro entero; de sobrar, se quedan fuera los comentarios largos.
const MAX_RECORD_BYTES: usize = 1024 * 1024;

fn key(owner: &str) -> String {
    format!("drafts-{owner}")
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub(crate) struct Record {
    #[serde(default, deserialize_with = "readable")]
    doc: Option<SavedDoc>,
    #[serde(default, deserialize_with = "readable")]
    note: Option<SavedNote>,
    /// Por tarea. `CommentDraft` ya lee interno lo que no dice nada.
    #[serde(default, deserialize_with = "each_readable")]
    comments: Vec<(String, CommentDraft)>,
    #[serde(default, deserialize_with = "each_readable")]
    messages: Vec<(Conversation, DraftData)>,
}

// Un borrador que no se entiende (de otra versión, o dañado) se salta: los
// demás no se pierden con él.
fn readable<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).ok())
}

fn each_readable<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Vec<T>, D::Error> {
    let Value::Array(all) = Value::deserialize(from)? else { return Ok(Vec::new()) };
    Ok(all.into_iter().filter_map(|one| serde_json::from_value(one).ok()).collect())
}

/// Hasta deb274fb, `unconfirmed` era un solo texto o nada.
fn doubtful<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    Ok(match Value::deserialize(from)? {
        Value::String(one) => vec![one],
        Value::Array(all) => all.into_iter().filter_map(|one| one.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    })
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct SavedDoc {
    kind: String,
    node_id: String,
    node_name: String,
    tab: String,
    page_id: Option<String>,
    what: SavedWhat,
    base_title: String,
    base_body: String,
    base_hash: Option<String>,
    title: String,
    body: String,
    #[serde(default, deserialize_with = "doubtful")]
    unconfirmed: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
enum SavedWhat {
    Tab { key: String },
    Page { id: String },
    NewPage { parent_id: Option<String> },
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct SavedNote {
    id: String,
    base_title: String,
    base_body: String,
    base_hash: Option<String>,
    title: String,
    body: String,
    #[serde(default, deserialize_with = "doubtful")]
    unconfirmed: Vec<String>,
}

fn kind_name(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Space => "space",
        NodeKind::Folder => "folder",
        NodeKind::List => "list",
    }
}

fn kind_of(name: &str) -> Option<NodeKind> {
    [NodeKind::Space, NodeKind::Folder, NodeKind::List].into_iter().find(|kind| kind_name(*kind) == name)
}

impl SavedDoc {
    fn of(state: &DocsState) -> Option<Self> {
        let edit = state.edit.as_ref().filter(|edit| edit.is_dirty())?;
        let target = state.target.as_ref()?;
        Some(Self {
            kind: kind_name(target.kind).into(),
            node_id: target.id.clone(),
            node_name: target.name.clone(),
            tab: state.tab.clone(),
            page_id: state.page_id.clone(),
            what: match &edit.what {
                DocEditWhat::Tab { key } => SavedWhat::Tab { key: key.clone() },
                DocEditWhat::Page { id } => SavedWhat::Page { id: id.clone() },
                DocEditWhat::NewPage { parent_id } => SavedWhat::NewPage { parent_id: parent_id.clone() },
            },
            base_title: edit.base_title.clone(),
            base_body: edit.base_body.clone(),
            base_hash: edit.base_hash.clone(),
            title: edit.title.clone(),
            body: edit.body.clone(),
            unconfirmed: edit.unconfirmed.clone(),
        })
    }

    fn state(self) -> Option<DocsState> {
        let what = match self.what {
            SavedWhat::Tab { key } => DocEditWhat::Tab { key },
            SavedWhat::Page { id } => DocEditWhat::Page { id },
            SavedWhat::NewPage { parent_id } => DocEditWhat::NewPage { parent_id },
        };
        let mut edit = DocEdit::begin(what, &self.base_title, &self.base_body, self.base_hash);
        edit.title = self.title;
        edit.body = self.body;
        edit.unconfirmed = self.unconfirmed;
        Some(DocsState {
            target: Some(DocTarget { kind: kind_of(&self.kind)?, id: self.node_id, name: self.node_name }),
            tab: self.tab,
            page_id: self.page_id,
            edit: Some(edit),
            ..DocsState::default()
        })
    }

    fn bytes(&self) -> usize {
        self.base_body.len() + self.body.len() + self.title.len() + self.base_title.len()
    }
}

impl SavedNote {
    fn of(state: &NotesState) -> Option<Self> {
        let edit = state.edit.as_ref().filter(|edit| edit.is_dirty())?;
        Some(Self {
            id: edit.id.clone(),
            base_title: edit.base_title.clone(),
            base_body: edit.base_body.clone(),
            base_hash: edit.base_hash.clone(),
            title: edit.title.clone(),
            body: edit.body.clone(),
            unconfirmed: edit.unconfirmed.clone(),
        })
    }

    fn state(self) -> NotesState {
        let mut edit = NoteEdit::restored(self.id.clone(), self.base_title, self.base_body, self.base_hash, self.title, self.body);
        edit.unconfirmed = self.unconfirmed;
        NotesState {
            open_id: Some(self.id),
            edit: Some(edit),
            ..NotesState::default()
        }
    }

    fn bytes(&self) -> usize {
        self.base_body.len() + self.body.len() + self.title.len() + self.base_title.len()
    }
}

/// Los mensajes a medias que caben, los cortos primero.
fn ordered(drafts: &HashMap<Conversation, DraftData>) -> Vec<(Conversation, DraftData)> {
    let mut all: Vec<_> = drafts.iter().filter(|(_, draft)| draft.bytes() <= MAX_ITEM_BYTES).map(|(to, draft)| (to.clone(), draft.clone())).collect();
    all.sort_by(|a, b| a.1.bytes().cmp(&b.1.bytes()).then_with(|| a.0.id().cmp(b.0.id())));
    all
}

impl Core {
    /// Algo escrito cambió. Si es una tecla más, se guarda dentro de un rato
    /// junto con las siguientes; si algo dejó de estar, ya.
    pub(crate) fn drafts_changed(&self) {
        if self.is_gone() {
            return;
        }
        let me = self.seated();
        let Some(owner) = me.person().held().map(|held| held.session.id) else { return };
        // With the disk in hand: a save half done is still writing what there
        // was, and compared with what was written before, clearing the box looks
        // like no change and the text stays there.
        let disk = me.inner.disk.lock().expect("disk lock");
        let (before, now) = (me.stored_record(&owner), me.record_of(&owner));
        if before == now {
            return;
        }
        if now.items() < before.items() {
            me.write_record(&disk, &owner, &now);
            return;
        }
        drop(disk);
        if me.own().saving_drafts.swap(true, Ordering::SeqCst) {
            return;
        }
        let wait = me.inner.config.draft_save_every;
        crate::rt::later(wait, move || {
            me.own().saving_drafts.store(false, Ordering::SeqCst);
            me.save_drafts(&owner);
        });
    }

    /// Guarda ya lo pendiente: al pasar a segundo plano o cerrar, antes de que
    /// el sistema pueda llevarse el proceso.
    pub fn flush_drafts(&self) {
        let me = self.seated();
        if let Some(owner) = me.person().held().map(|held| held.session.id) {
            me.save_drafts(&owner);
        }
    }

    /// Lo de `owner` tal como está ahora, esté dentro o no.
    pub(crate) fn save_drafts(&self, owner: &str) {
        let disk = self.inner.disk.lock().expect("disk lock");
        let record = self.record_of(owner);
        if record != self.stored_record(owner) {
            self.write_record(&disk, owner, &record);
        }
    }

    /// Una respuesta llegó a lo apartado de alguien que está fuera: si ya no
    /// queda, se quita del disco.
    pub(crate) fn settled(&self, owner: &str) {
        let disk = self.inner.disk.lock().expect("disk lock");
        let mut record = self.record_of(owner);
        if self.kept_of(owner).is_none() {
            (record.doc, record.note) = (None, None);
        }
        self.write_record(&disk, owner, &record);
    }

    /// Salió a mano: lo suyo no se queda en este aparato.
    pub(crate) fn forget_saved_drafts(&self, owner: &str) {
        let _disk = self.inner.disk.lock().expect("disk lock");
        self.inner.drafts.lock().expect("drafts lock").retain(|(of, _), _| of != owner);
        self.inner.kept_writing.lock().expect("kept lock").retain(|kept| !kept.is_of(owner));
        self.inner.storage.remove(&key(owner));
    }

    /// Lo que quedó en disco, de vuelta a las manos de quien entra. Lo que ya
    /// esté en memoria es más nuevo y manda.
    pub(crate) fn restore_saved_drafts(&self, owner: &str) {
        let record = self.stored_record(owner);
        {
            let mut drafts = self.inner.drafts.lock().expect("drafts lock");
            for (task_id, draft) in record.comments {
                drafts.entry((owner.to_string(), task_id)).or_insert(draft);
            }
        }
        {
            let person = self.person();
            let mut chat = person.chat.lock().expect("chat lock");
            for (conversation, draft) in record.messages {
                chat.drafts.entry(conversation).or_insert(draft);
            }
        }
        let person = self.person();
        if let Some(state) = record.doc.and_then(SavedDoc::state) {
            let mut docs = person.docs.lock().expect("docs lock");
            if docs.edit.is_none() {
                *docs = state;
            }
        }
        if let Some(note) = record.note {
            let mut notes = person.notes.lock().expect("notes lock");
            if notes.state.edit.is_none() {
                notes.take_up(note.state());
            }
        }
    }

    /// Lo que hay en disco. De quien está dentro se recuerda: descifrarlo en
    /// cada tecla es caro.
    fn stored_record(&self, owner: &str) -> Record {
        let read = || self.inner.storage.get(&key(owner)).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
        let person = self.person();
        if person.held().is_none_or(|held| held.session.id != owner) {
            return read();
        }
        let mut written = person.written.lock().expect("written lock");
        written.get_or_insert_with(read).clone()
    }

    /// Documento y nota salen de donde estén: en mano si es quien está dentro,
    /// apartados si su sesión terminó, y si no, lo que ya había en disco.
    fn record_of(&self, owner: &str) -> Record {
        let person = self.person();
        let inside = person.held().is_some_and(|held| held.session.id == owner);
        let (doc, note, messages) = if inside {
            let doc = SavedDoc::of(&person.docs.lock().expect("docs lock"));
            let note = SavedNote::of(&person.notes.lock().expect("notes lock").state);
            (doc, note, ordered(&person.chat.lock().expect("chat lock").drafts))
        } else if let Some((docs, notes, chat)) = self.kept_of(owner) {
            (docs.as_ref().and_then(SavedDoc::of), notes.as_ref().and_then(SavedNote::of), ordered(&chat))
        } else {
            let stored = self.stored_record(owner);
            (stored.doc, stored.note, stored.messages)
        };
        let mut comments: Vec<(String, CommentDraft)> = self
            .inner
            .drafts
            .lock()
            .expect("drafts lock")
            .iter()
            .filter(|((of, _), draft)| of == owner && (!draft.text.is_empty() || draft.internal) && draft.text.len() <= MAX_ITEM_BYTES)
            .map(|((_, task_id), draft)| (task_id.clone(), {
                // Si la app muere con él en camino, al volver no se sabe si llegó.
                let cut = draft.sending;
                CommentDraft { sending: false, uploading: Vec::new(), failed: draft.failed || cut, unconfirmed: draft.unconfirmed || cut, ..draft.clone() }
            }))
            .collect();
        // Los cortos primero: al faltar sitio se quedan fuera los menos.
        comments.sort_by(|a, b| a.1.text.len().cmp(&b.1.text.len()).then_with(|| a.0.cmp(&b.0)));
        let doc = doc.filter(|doc| doc.bytes() <= MAX_ITEM_BYTES);
        let note = note.filter(|note| note.bytes() <= MAX_ITEM_BYTES);
        let mut used = doc.as_ref().map_or(0, SavedDoc::bytes) + note.as_ref().map_or(0, SavedNote::bytes);
        comments.retain(|(_, draft)| {
            used += draft.text.len();
            used <= MAX_RECORD_BYTES
        });
        let mut messages = messages;
        messages.retain(|(_, draft)| {
            used += draft.bytes();
            used <= MAX_RECORD_BYTES
        });
        Record { doc, note, comments, messages }
    }

    /// The disk is taken before reading what is written: otherwise an older
    /// record could land on top of a newer one.
    fn write_record(&self, _disk: &MutexGuard<()>, owner: &str, record: &Record) {
        // Un guardado que esperaba su turno, de quien ya no está: lo suyo se
        // apartó al irse, y si salió a mano no debe volver al aparato.
        if self.is_gone() {
            return;
        }
        let written = if record.items() == 0 {
            self.inner.storage.remove(&key(owner));
            true
        } else {
            // Si no se puede escribir, se queda en memoria: no hay a quién
            // decírselo mientras teclea, y el motivo no puede llevar el texto.
            serde_json::to_string(record).is_ok_and(|raw| self.inner.storage.set(&key(owner), &raw).is_ok())
        };
        let person = self.person();
        if written && person.held().is_some_and(|held| held.session.id == owner) {
            *person.written.lock().expect("written lock") = Some(record.clone());
        }
    }
}

impl Record {
    fn items(&self) -> usize {
        usize::from(self.doc.is_some()) + usize::from(self.note.is_some()) + self.comments.len() + self.messages.len()
    }
}

#[cfg(test)]
mod older_records {
    use super::*;

    // Escritos tal cual por la versión de deb274fb.
    const DOC: &str = include_str!("../tests/data/drafts_deb274fb_doc.json");
    const NOTE: &str = include_str!("../tests/data/drafts_deb274fb_note.json");

    /// Rotura que atrapa: perder los borradores al actualizar.
    #[test]
    fn what_the_previous_version_wrote_is_read() {
        let doc: Record = serde_json::from_str(DOC).unwrap();
        assert_eq!(doc.doc.as_ref().unwrap().unconfirmed, ["Texto a medias."]);
        assert_eq!(doc.comments[0].1.text, "comentario a medias");
        let note: Record = serde_json::from_str(NOTE).unwrap();
        let note = note.note.unwrap();
        assert_eq!((note.body.as_str(), note.unconfirmed.as_slice()), ("Nota a medias.", &["Nota a medias.".to_string()][..]));
    }

    /// Rotura que atrapa: que un borrador ilegible se lleve a los demás.
    #[test]
    fn one_unreadable_draft_is_skipped_and_the_rest_stay() {
        let damaged = DOC.replace(r#""body":"Texto a medias.","#, "").replace(r#""comments":["#, r#""comments":[["t0",7],"#);
        let record: Record = serde_json::from_str(&damaged).unwrap();
        assert!(record.doc.is_none());
        assert_eq!(record.comments.len(), 1);
        assert_eq!(record.comments[0].0, "t1");
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::Record;
    use crate::{CommentDraft, Config, Conversation, Core, Listener, Session, Storage};

    #[derive(Default)]
    struct Memory(Mutex<HashMap<String, String>>);

    impl Storage for Memory {
        fn get(&self, key: &str) -> Option<String> {
            self.0.lock().unwrap().get(key).cloned()
        }
        fn set(&self, key: &str, value: &str) -> Result<(), String> {
            self.0.lock().unwrap().insert(key.into(), value.into());
            Ok(())
        }
        fn remove(&self, key: &str) {
            self.0.lock().unwrap().remove(key);
        }
    }

    struct Quiet;

    impl Listener for Quiet {
        fn session_changed(&self, _: Option<Session>) {}
    }

    /// El temporizador ya había juntado lo suyo cuando la persona salió.
    ///
    /// Rotura que atrapa: que esa escritura tardía devuelva al aparato lo que
    /// salir acaba de borrar.
    #[test]
    fn a_late_write_for_who_left_does_not_reach_the_disk() {
        let storage = Arc::new(Memory::default());
        let core = Core::new(Config::new("http://127.0.0.1:9"), storage.clone(), Arc::new(Quiet)).unwrap();
        let sign_in = |who: &str| {
            let person = serde_json::from_value(serde_json::json!({ "id": who, "username": who })).unwrap();
            core.sign_in(person, "access".into(), "refresh".into()).unwrap();
        };
        sign_in("ana");
        let then = core.seated();
        sign_in("bob");

        let draft = CommentDraft { text: "late".into(), internal: true, sending: false, uploading: Vec::new(), failed: false, unconfirmed: false };
        let disk = core.inner.disk.lock().unwrap();
        then.write_record(&disk, "ana", &Record { doc: None, note: None, comments: vec![("t1".into(), draft)], messages: Vec::new() });

        assert_eq!(storage.get("drafts-ana"), None);
    }

    /// A disk that stops halfway through its first write, until told to go on.
    #[derive(Default)]
    struct Slow {
        disk: Memory,
        halfway: Mutex<Option<(Sender<()>, Receiver<()>)>>,
    }

    impl Storage for Slow {
        fn get(&self, key: &str) -> Option<String> {
            self.disk.get(key)
        }
        fn set(&self, key: &str, value: &str) -> Result<(), String> {
            let halfway = key.starts_with("drafts-").then(|| self.halfway.lock().unwrap().take()).flatten();
            if let Some((reached, go_on)) = halfway {
                reached.send(()).unwrap();
                go_on.recv().unwrap();
            }
            self.disk.set(key, value)
        }
        fn remove(&self, key: &str) {
            self.disk.remove(key);
        }
    }

    /// Breakage it catches: a box cleared while a save was halfway leaving its
    /// text on disk, to come back the next time the app opens.
    #[test]
    fn a_box_cleared_during_a_save_does_not_stay_on_disk() {
        let ((reached, halfway), (go_on, wait)) = (channel(), channel());
        let storage = Arc::new(Slow { halfway: Mutex::new(Some((reached, wait))), ..Slow::default() });
        let core = Core::new(Config::new("http://127.0.0.1:9"), storage.clone(), Arc::new(Quiet)).unwrap();
        core.sign_in(serde_json::from_value(serde_json::json!({ "id": "ana", "username": "ana" })).unwrap(), "access".into(), "refresh".into()).unwrap();
        let here = Conversation::Direct { conversation_id: "c1".into() };
        core.chat().write_draft(here.clone(), "half written".into());
        let saving = std::thread::spawn({
            let core = core.clone();
            move || core.flush_drafts()
        });
        halfway.recv().unwrap();

        let (cleared, clearing) = channel();
        let clear = std::thread::spawn(move || {
            core.chat().write_draft(here, String::new());
            cleared.send(()).unwrap();
        });
        // Either it does not wait for the save, or it is waiting for it.
        let _ = clearing.recv_timeout(Duration::from_millis(300));
        go_on.send(()).unwrap();
        saving.join().unwrap();
        clear.join().unwrap();

        assert_eq!(storage.get("drafts-ana"), None);
    }
}
