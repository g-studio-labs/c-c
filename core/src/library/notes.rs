//! Personal notes that save by themselves, with or without a network.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{escaped, rows, text_of, with_descendants, Library, LibraryData, LibraryDrop, LibraryError, LibraryNoteConflict, LibraryNotes, Part, PendingWrite};
use crate::notes::{dropped, swapped, titles_matching, NoteTreeItem};
use crate::{ApiError, Core};

fn storage_key(owner: &str) -> String {
    format!("library-{owner}")
}

/// What survives closing the app: the tree and the last note, to read them
/// with no network, and above all what the server does not have yet.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    /// Whose it is. The web app kept it without saying, in a page that was
    /// only ever one person's.
    #[serde(skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    tree: Value,
    active_id: Option<String>,
    detail: Option<Value>,
    pending_writes: Value,
}

impl Record {
    fn pending(&self) -> BTreeMap<String, PendingWrite> {
        let Some(all) = self.pending_writes.as_object() else { return BTreeMap::new() };
        all.iter().filter_map(|(id, write)| Some((id.clone(), serde_json::from_value(write.clone()).ok()?))).collect()
    }
}

/// What it takes to save a note, which the screen does not paint.
#[derive(Default)]
pub(crate) struct NoteDesk {
    /// The last version known of each note. Not taken from the open one: when
    /// leaving a note with something to save, the open one is already another.
    hashes: HashMap<String, String>,
    /// The versions that saves from here left behind.
    past: HashMap<String, HashSet<String>>,
    /// Where the text of a note goes after losing to another device.
    diverted: HashMap<String, Diversion>,
    /// The record is read and written in one go: of two at once, one would
    /// wipe out what the other has just put there.
    record: Arc<Mutex<()>>,
    /// Where the text of this tab waits, for each note, and what it put or saw
    /// there. Another tab may have taken that place since.
    places: HashMap<String, (String, PendingWrite)>,
    /// Texts that may have reached the server without this tab being told: the
    /// answer was lost, or another tab had them to send. The hash of each, and
    /// the version it came out of.
    doubtful: HashMap<String, HashMap<String, String>>,
    /// One save of each note at a time: one sent before the last one came back
    /// would carry the version from before it, and clash with it.
    turns: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    /// The last save asked for of each note.
    asked: HashMap<String, u64>,
    /// How many saves went well: a reading from before one does not count.
    saves: u64,
    draining: bool,
    /// The last time there was no room to store what is pending, so what is
    /// stored does not say all there is.
    unkept: bool,
    tree_turn: u64,
    tree_shown: u64,
}

impl PendingWrite {
    fn now(body: String, base_hash: String) -> Self {
        Self { body, base_hash, queued_at: chrono::Utc::now().timestamp_millis() }
    }
}

/// A text that lost goes on in its copy. Only that one: what is written over
/// what the other device left, once it is on screen, belongs to the note.
struct Diversion {
    copy: String,
    /// The versions the text that lost came out of.
    of: HashSet<String>,
    /// What the note says since.
    left: String,
}

impl Diversion {
    fn takes(&self, from: Option<&String>) -> bool {
        from.is_none_or(|from| *from != self.left && self.of.contains(from))
    }
}

/// What to do with what is stored as pending.
enum Keep<'a> {
    AsItIs,
    Queued(&'a str),
    /// Only if that is still what waits there.
    Sent(&'a str, &'a PendingWrite),
}

/// What waits to be sent goes by note, and by note and number when two tabs
/// wrote the same one: neither wipes out the other, and the server leaves the
/// second as a copy.
fn note_of(place: &str) -> &str {
    place.split('#').next().unwrap_or(place)
}

fn free_place(pending: &BTreeMap<String, PendingWrite>, note: &str) -> String {
    let numbered = (1..).map(|number| format!("{note}#{number}"));
    std::iter::once(note.to_string()).chain(numbered).find(|place| !pending.contains_key(place)).expect("there is always one more")
}

/// The place this tab already has, if what waits there is still its own.
fn place_for(pending: &BTreeMap<String, PendingWrite>, own: Option<&(String, PendingWrite)>, note: &str) -> String {
    match own {
        Some((place, write)) if pending.get(place) == Some(write) => place.clone(),
        _ => free_place(pending, note),
    }
}

fn hash_of(body: &str) -> String {
    Sha256::digest(body.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn note_id(detail: &Option<Value>) -> Option<&str> {
    detail.as_ref()?["note"]["id"].as_str()
}

fn record_of(owner: &str, notes: &LibraryNotes, pending: &BTreeMap<String, PendingWrite>) -> String {
    let record = Record {
        owner: Some(owner.to_string()),
        tree: json!(notes.tree),
        active_id: notes.active_id.clone(),
        detail: notes.detail.clone(),
        pending_writes: json!(pending),
    };
    json!(record).to_string()
}

fn count(data: Option<Value>, field: &str) -> Value {
    data.map(|data| data[field].clone()).filter(Value::is_number).unwrap_or(json!(0))
}

impl Core {
    pub(crate) fn forget_library(&self, owner: &str) {
        self.inner.storage.remove(&storage_key(owner));
    }
}

impl Library {
    fn note_owner(&self) -> Option<String> {
        self.core.person().held().map(|held| held.session.id)
    }

    fn stored(&self) -> Option<Record> {
        let owner = self.note_owner()?;
        let record: Record = serde_json::from_str(&self.core.inner.storage.get(&storage_key(&owner))?).ok()?;
        record.owner.as_ref().is_none_or(|of| *of == owner).then_some(record)
    }

    /// What this machine kept, for whoever has just come in.
    pub(crate) fn restore(&self) {
        let Some(record) = self.stored() else { return };
        self.quietly(|data| take_up(data, &record));
    }

    fn record_lock(&self) -> Arc<Mutex<()>> {
        self.read(|data| data.desk.record.clone())
    }

    fn keep_notes(&self, keep: Keep) {
        let record = self.record_lock();
        let _in_one_go = record.lock().expect("record lock");
        self.write_record(keep);
    }

    fn write_record(&self, keep: Keep) {
        if self.core.is_gone() {
            return;
        }
        let Some(owner) = self.note_owner() else { return };
        // Another tab writes here too: of what is pending, only what changed
        // now is touched.
        let before = self.stored();
        let raw = {
            let data = self.core.own().library.lock().expect("library lock");
            let mut pending = data.waiting(before.as_ref());
            match keep {
                Keep::AsItIs => {}
                Keep::Queued(place) => drop(data.notes.pending_writes.get(place).map(|write| pending.insert(place.to_string(), write.clone()))),
                Keep::Sent(place, write) => {
                    if pending.get(place) == Some(write) {
                        pending.remove(place);
                    }
                }
            }
            record_of(&owner, &data.notes, &pending)
        };
        let stored = self.core.inner.storage.set(&storage_key(&owner), &raw);
        self.quietly(|data| data.desk.unkept = stored.is_err());
    }

    /// Another tab may have queued something, or sent what this one still has.
    fn follow_pending(&self) {
        let record = self.record_lock();
        let _in_one_go = record.lock().expect("record lock");
        self.read_record();
    }

    fn read_record(&self) {
        let Some(record) = self.stored() else { return };
        let pending = record.pending();
        if self.read(|data| !data.desk.unkept && data.notes.pending_writes != pending) {
            self.change(Part::Notes, |data| {
                let taken: Vec<String> = data.desk.places.iter().filter(|(_, (place, write))| pending.get(place) != Some(write)).map(|(note, _)| note.clone()).collect();
                for note in taken {
                    if let Some((_, write)) = data.desk.places.remove(&note) {
                        data.desk.doubt(&note, &write.body, &write.base_hash);
                    }
                }
                data.notes.pending_writes = pending;
            });
        }
    }

    /// What was waiting is always taken, next to what waits here: an earlier
    /// start may have begun a record of its own without it. The tree and the
    /// open note, only if there is nothing yet: what there is is newer. An
    /// error is that it was not, and whoever gave it has to keep it.
    pub(super) fn adopt_notes(&self, record: Value) -> Result<Value, ApiError> {
        let Ok(record) = serde_json::from_value::<Record>(record) else { return Ok(Value::Null) };
        let owner = self.note_owner().filter(|_| !self.core.is_gone()).ok_or(ApiError::SessionExpired)?;
        let in_one_go = self.record_lock();
        let _in_one_go = in_one_go.lock().expect("record lock");
        let before = self.stored();
        let (mut notes, mut pending) = self.read(|data| (data.notes.clone(), data.waiting(before.as_ref())));
        let fill = |notes: &mut LibraryNotes| {
            let empty = notes.tree.is_empty() && notes.active_id.is_none();
            if empty {
                notes.tree = rows(record.tree.clone());
                notes.active_id = record.active_id.clone();
                notes.detail = record.detail.clone().filter(|detail| detail["note"]["id"].is_string());
            }
            empty
        };
        fill(&mut notes);
        for (place, write) in record.pending() {
            let note = note_of(&place);
            let here = |(at, kept): (&String, &PendingWrite)| note_of(at) == note && (&kept.body, &kept.base_hash) == (&write.body, &write.base_hash);
            if !pending.iter().any(here) {
                pending.insert(free_place(&pending, note), write);
            }
        }
        self.core.inner.storage.set(&storage_key(&owner), &record_of(&owner, &notes, &pending)).map_err(ApiError::Storage)?;
        self.change(Part::Notes, |data| {
            // Only what it brings: something else may have come meanwhile.
            let filled = fill(&mut data.notes);
            data.notes.pending_writes = pending;
            data.desk.unkept = false;
            if filled {
                data.show_kept();
            }
        });
        Ok(Value::Null)
    }

    pub(super) async fn load_notes(&self) -> Value {
        let turn = self.change(Part::Notes, |data| {
            data.notes.loading_tree = true;
            data.notes.error = None;
            data.desk.tree_turn += 1;
            data.desk.tree_turn
        });
        let answer = self.list("/api/v1/notes/").await;
        self.change(Part::Notes, |data| {
            data.notes.loading_tree = false;
            match answer {
                // Not over what was moved since it was asked for.
                Ok(list) if turn > data.desk.tree_shown => {
                    data.desk.tree_shown = turn;
                    data.notes.tree = rows(list);
                }
                Ok(_) => {}
                // The tree there was still reads.
                Err(error) => data.notes.error = Some(LibraryError::from(&error)),
            }
        });
        self.keep_notes(Keep::AsItIs);
        Value::Null
    }

    pub(super) async fn open_note(&self, id: &str, turn: u64) -> Value {
        self.follow_pending();
        let fresh = self.change(Part::Notes, |data| {
            if turn < data.notes.turn {
                return false;
            }
            let notes = &mut data.notes;
            notes.turn = turn;
            notes.active_id = Some(id.to_string());
            notes.loading_detail = true;
            notes.saved_at = None;
            notes.detail = notes.detail.take().filter(|detail| detail["note"]["id"] == id);
            data.desk.diverted.remove(id);
            data.take_place(id);
            data.show_waiting();
            true
        });
        if !fresh {
            return Value::Null;
        }
        self.keep_notes(Keep::AsItIs);
        loop {
            let saves = self.read(|data| data.desk.saves);
            let answer = self.fetch(&format!("/api/v1/notes/{id}")).await;
            let settled = self.change(Part::Notes, |data| {
                if data.notes.active_id.as_deref() != Some(id) || data.notes.turn != turn {
                    return true;
                }
                match answer {
                    // A save landed meanwhile: this is the text from before it.
                    Ok(Some(_)) if data.desk.saves != saves => return false,
                    Ok(Some(detail)) => {
                        let hash = text_of(&detail["note"], "bodyHash").to_string();
                        if data.desk.hashes.get(id) != Some(&hash) {
                            data.desk.past.remove(id);
                        }
                        data.desk.hashes.insert(id.to_string(), hash);
                        data.notes.detail = Some(detail);
                        data.show_waiting();
                    }
                    Ok(None) => {}
                    Err(error) if data.notes.detail.is_none() => data.notes.error = Some(LibraryError::from(&error)),
                    Err(_) => {}
                }
                data.notes.loading_detail = false;
                true
            });
            if settled {
                break;
            }
        }
        self.keep_notes(Keep::AsItIs);
        Value::Null
    }

    /// The note stays at hand: it is what is read with no network on the way
    /// back to it.
    pub(super) fn close_note(&self, turn: u64) -> Value {
        self.change(Part::Notes, |data| {
            if turn >= data.notes.turn {
                data.notes.turn = turn;
                data.notes.active_id = None;
            }
        });
        self.keep_notes(Keep::AsItIs);
        Value::Null
    }

    pub(super) async fn create_note(&self, parent_id: Option<String>, title: &str) -> Value {
        match self.send("POST", "/api/v1/notes/", Some(json!({ "title": title, "parentId": parent_id }))).await {
            Ok(note) => {
                self.load_notes().await;
                note.unwrap_or_default()
            }
            Err(error) => {
                self.change(Part::Notes, |data| data.notes.error = Some(LibraryError::from(&error)));
                Value::Null
            }
        }
    }

    pub(super) async fn rename_note(&self, id: &str, title: &str) -> Result<Value, ApiError> {
        let saved = self.send("PATCH", &format!("/api/v1/notes/{id}"), Some(json!({ "title": title }))).await?;
        // Only the title: its text may be half written here.
        self.change(Part::Notes, |data| {
            let title = saved.as_ref().and_then(|saved| saved["note"]["title"].as_str()).unwrap_or(title);
            if let Some(detail) = data.notes.detail.as_mut().filter(|detail| detail["note"]["id"] == id) {
                detail["note"]["title"] = json!(title);
            }
        });
        self.load_notes().await;
        Ok(Value::Null)
    }

    pub(super) async fn toggle_note_favorite(&self, id: &str) -> Value {
        let Some(now) = self.read(|data| data.notes.tree.iter().find(|item| item.id == id).map(|item| item.favorite)) else { return Value::Null };
        let mark = |data: &mut LibraryData, on: bool| {
            shown_by_hand(data);
            for item in data.notes.tree.iter_mut().filter(|item| item.id == id) {
                item.favorite = on;
            }
        };
        self.change(Part::Notes, |data| mark(data, !now));
        if let Err(error) = self.send("PATCH", &format!("/api/v1/notes/{id}"), Some(json!({ "favorite": !now }))).await {
            self.change(Part::Notes, |data| {
                mark(data, now);
                data.notes.error = Some(LibraryError::from(&error));
            });
        }
        self.keep_notes(Keep::AsItIs);
        Value::Null
    }

    /// Saves a text. With no network it waits here, and that is not a failure.
    pub(super) async fn save_note(&self, id: &str, body: String, from: Option<String>, turn: u64) -> Result<Value, ApiError> {
        let owner = self.note_owner();
        let waiting = self.quietly(|data| {
            let asked = data.desk.asked.entry(id.to_string()).or_default();
            *asked = turn.max(*asked);
            data.desk.turns.entry(id.to_string()).or_default().clone()
        });
        let _one_at_a_time = waiting.lock().await;
        // A newer text was asked for meanwhile, and it is whole.
        if self.read(|data| data.desk.asked.get(id).is_some_and(|last| *last > turn)) {
            return Ok(Value::Null);
        }
        let target = self.read(|data| data.desk.diverted.get(id).filter(|lost| lost.takes(from.as_ref())).map(|lost| lost.copy.clone())).unwrap_or_else(|| id.to_string());
        let from = from.filter(|_| target == id);
        let own = self.quietly(|data| {
            let own = data.own(&target).cloned();
            if own.as_ref().is_none_or(|(_, write)| data.goes_on_from(&target, write, from.as_ref())) {
                return own;
            }
            // It came out of another text: what waits goes by itself.
            data.desk.places.remove(&target);
            None
        });
        if own.is_some() || self.read(|data| data.desk.doubtful.contains_key(&target)) {
            if let Err(error) = self.find_out(&target, own.as_ref().map(|(_, write)| write), true).await {
                // With no session the save itself will say so.
                if error.in_doubt() && error != ApiError::SessionExpired {
                    let base = own.map(|(_, write)| write.base_hash).unwrap_or_else(|| self.read(|data| data.base_of(&target, from.clone())));
                    self.queue(&target, body, base);
                    return Ok(Value::Null);
                }
            }
        }
        let base = self.read(|data| data.base_of(&target, from));
        match self.commit(&target, id, &body, &base, own.as_ref(), true).await {
            Err(ApiError::Network(_)) => {
                self.queue(&target, body, base);
                Ok(Value::Null)
            }
            Err(error) => {
                if let (ApiError::SessionExpired, Some(owner)) = (&error, owner) {
                    self.put_aside(&owner, &target, body, base);
                }
                Err(error)
            }
            Ok(()) => Ok(Value::Null),
        }
    }

    /// Their session ran out under them: it waits for when they come back. Not
    /// if they left by hand, which takes the record away.
    fn put_aside(&self, owner: &str, id: &str, body: String, base_hash: String) {
        let storage = &self.core.inner.storage;
        let in_one_go = self.record_lock();
        let _in_one_go = in_one_go.lock().expect("record lock");
        let Some(mut record) = storage.get(&storage_key(owner)).and_then(|raw| serde_json::from_str::<Record>(&raw).ok()) else { return };
        if record.owner.as_deref().is_some_and(|of| of != owner) {
            return;
        }
        let mut pending = record.pending();
        let place = self.read(|data| place_for(&pending, data.desk.places.get(id), id));
        pending.insert(place, PendingWrite::now(body, base_hash));
        record.pending_writes = json!(pending);
        if let Ok(raw) = serde_json::to_string(&record) {
            let _ = storage.set(&storage_key(owner), &raw);
        }
    }

    fn queue(&self, id: &str, body: String, base_hash: String) {
        let record = self.record_lock();
        let _in_one_go = record.lock().expect("record lock");
        self.read_record();
        let place = self.change(Part::Notes, |data| {
            let place = place_for(&data.notes.pending_writes, data.desk.places.get(id), id);
            let write = PendingWrite::now(body, base_hash);
            // The other tab may be sending what is replaced here.
            if let Some(before) = data.notes.pending_writes.insert(place.clone(), write.clone()) {
                data.desk.doubt(id, &before.body, &before.base_hash);
            }
            data.desk.places.insert(id.to_string(), (place.clone(), write));
            data.show_waiting();
            place
        });
        self.write_record(Keep::Queued(&place));
    }

    /// A save with no answer may have arrived. If the note already says what
    /// was sent, that is the version to go on from: sending it again would
    /// clash with itself and leave a copy.
    async fn find_out(&self, id: &str, own: Option<&PendingWrite>, ours: bool) -> Result<bool, ApiError> {
        let detail = self.fetch(&format!("/api/v1/notes/{id}")).await?.unwrap_or_default();
        let (there, hash) = (text_of(&detail["note"], "body"), text_of(&detail["note"], "bodyHash").to_string());
        let arrived = own.is_some_and(|write| write.body == there);
        if !ours {
            return Ok(arrived);
        }
        self.quietly(|data| {
            let doubtful = data.desk.doubtful.get(id).and_then(|sent| sent.get(&hash_of(there))).cloned();
            match (own.filter(|_| arrived).map(|write| write.base_hash.clone()).or(doubtful), own) {
                (Some(base), _) => data.desk.advance(id, &base, hash),
                (None, Some(write)) => drop(data.desk.hashes.insert(id.to_string(), write.base_hash.clone())),
                (None, None) => {}
            }
        });
        Ok(arrived)
    }

    /// `id` is where it goes and `editing` the note it was written in: they
    /// differ after a conflict. `waited` is what was in its place to be sent.
    /// What is not `ours` was written in another tab: what is being written in
    /// this one did not come out of it, and does not go on from it.
    async fn commit(&self, id: &str, editing: &str, body: &str, base: &str, waited: Option<&(String, PendingWrite)>, ours: bool) -> Result<(), ApiError> {
        let sent = self.send("PATCH", &format!("/api/v1/notes/{id}"), Some(json!({ "body": body, "baseHash": base }))).await;
        if sent.as_ref().is_err_and(ApiError::in_doubt) {
            self.quietly(|data| data.desk.doubt(id, body, base));
        }
        let saved = sent?.unwrap_or_default();
        let note = saved["note"].clone();
        let conflict = saved["conflict"]["id"].as_str().map(|conflict| LibraryNoteConflict {
            note_id: editing.to_string(),
            conflict_id: conflict.to_string(),
            conflict_title: text_of(&saved["conflict"], "title").to_string(),
        });
        let record = self.record_lock();
        let in_one_go = record.lock().expect("record lock");
        self.change(Part::Notes, |data| {
            data.desk.saves += 1;
            if let Some((place, write)) = waited {
                data.sent(place, write);
            }
            let left = text_of(&note, "bodyHash").to_string();
            if ours {
                data.desk.doubtful.remove(id);
            }
            match conflict.as_ref().filter(|_| ours) {
                Some(conflict) => {
                    // What goes on from this text goes on in that copy. In the
                    // note it would wipe out what the other device wrote.
                    let mut of = data.desk.past.remove(id).unwrap_or_default();
                    of.insert(base.to_string());
                    data.desk.hashes.insert(conflict.conflict_id.clone(), hash_of(body));
                    data.desk.diverted.insert(editing.to_string(), Diversion { copy: conflict.conflict_id.clone(), of, left });
                }
                None if ours => data.desk.advance(id, base, left),
                None => {}
            }
            if let Some(detail) = data.notes.detail.as_mut().filter(|detail| detail["note"]["id"] == id) {
                detail["note"] = note;
            }
            // Another text may still be waiting: it is the one being written.
            data.show_waiting();
            if ours && data.notes.active_id.as_deref() == Some(editing) {
                data.notes.saved_at = Some(chrono::Utc::now().timestamp_millis());
            }
        });
        self.write_record(waited.map_or(Keep::AsItIs, |(place, write)| Keep::Sent(place, write)));
        drop(in_one_go);
        // It may have just got its first text, or a copy under it.
        self.load_notes().await;
        if let Some(conflict) = conflict {
            self.change(Part::Notes, |data| data.notes.conflict_notice = Some(conflict));
        }
        Ok(())
    }

    /// It does not wait any more.
    fn sent(&self, place: &str, write: &PendingWrite) {
        let record = self.record_lock();
        let _in_one_go = record.lock().expect("record lock");
        self.change(Part::Notes, |data| data.sent(place, write));
        self.write_record(Keep::Sent(place, write));
    }

    pub(super) async fn drain_notes(&self) -> Value {
        self.follow_pending();
        let mut waiting: Vec<(i64, String)> = self.read(|data| data.notes.pending_writes.iter().map(|(id, write)| (write.queued_at, id.clone())).collect());
        if waiting.is_empty() || self.quietly(|data| std::mem::replace(&mut data.desk.draining, true)) {
            return Value::Null;
        }
        waiting.sort();
        for (_, id) in waiting {
            // With no network there is no point in trying the rest; one the
            // server refuses does not hold them back.
            if let Err(ApiError::Network(_) | ApiError::SessionExpired) = self.drain_one(&id).await {
                break;
            }
        }
        self.quietly(|data| data.desk.draining = false);
        Value::Null
    }

    async fn drain_one(&self, place: &str) -> Result<(), ApiError> {
        let id = note_of(place);
        let waiting = self.quietly(|data| data.desk.turns.entry(id.to_string()).or_default().clone());
        let _one_at_a_time = waiting.lock().await;
        self.follow_pending();
        let Some(write) = self.read(|data| data.notes.pending_writes.get(place).cloned()) else { return Ok(()) };
        let ours = self.read(|data| data.own(id).is_some_and(|(at, _)| at == place));
        if self.find_out(id, Some(&write), ours).await? {
            self.quietly(|data| data.desk.saves += 1);
            self.sent(place, &write);
            self.load_notes().await;
            return Ok(());
        }
        let base = if ours { self.read(|data| data.base_of(id, Some(write.base_hash.clone()))) } else { write.base_hash.clone() };
        self.commit(id, id, &write.body, &base, Some(&(place.to_string(), write.clone())), ours).await
    }

    pub(super) fn dismiss_note_conflict(&self) -> Value {
        self.change(Part::Notes, |data| data.notes.conflict_notice = None);
        Value::Null
    }

    pub(super) async fn delete_note(&self, id: &str) -> Result<Value, ApiError> {
        let gone = self.send("DELETE", &format!("/api/v1/notes/{id}"), None).await?;
        self.change(Part::Notes, |data| {
            let doomed = with_descendants(data.notes.tree.iter().map(|item| (item.id.as_str(), item.parent_id.as_deref())), id);
            if data.notes.active_id.as_ref().is_some_and(|open| doomed.contains(open)) {
                data.notes.active_id = None;
                data.notes.detail = None;
            }
        });
        self.load_notes().await;
        Ok(count(gone, "deleted"))
    }

    pub(super) async fn load_note_trash(&self) -> Value {
        self.change(Part::Notes, |data| data.notes.loading_trash = true);
        let answer = self.list("/api/v1/notes/trash").await;
        self.change(Part::Notes, |data| {
            data.notes.loading_trash = false;
            match answer {
                Ok(list) => data.notes.trash = rows(list),
                Err(error) => data.notes.error = Some(LibraryError::from(&error)),
            }
        });
        Value::Null
    }

    pub(super) async fn restore_note(&self, id: &str) -> Result<Value, ApiError> {
        let back = self.send("POST", &format!("/api/v1/notes/trash/{id}/restore"), Some(json!({}))).await?;
        self.load_notes().await;
        self.load_note_trash().await;
        Ok(count(back, "restored"))
    }

    /// For good: one of them, with what went with it, or all.
    pub(super) async fn purge_notes(&self, path: &str) -> Result<Value, ApiError> {
        let gone = self.send("DELETE", path, None).await?;
        self.load_note_trash().await;
        Ok(count(gone, "deleted"))
    }

    pub(super) async fn drop_note(&self, id: &str, target: &str, at: LibraryDrop) -> Value {
        match self.read(|data| dropped(&data.notes.tree, id, target, at.into())) {
            Some(moves) => self.place_notes(moves).await,
            None => Value::Null,
        }
    }

    pub(super) async fn step_note(&self, id: &str, up: bool) -> Value {
        match self.read(|data| swapped(&data.notes.tree, id, up)) {
            Some(moves) => self.place_notes(moves).await,
            None => Value::Null,
        }
    }

    /// Seen at once, and undone if the server says no.
    async fn place_notes(&self, moves: Vec<(String, Option<String>, i64)>) -> Value {
        let before = self.change(Part::Notes, |data| {
            shown_by_hand(data);
            let before = data.notes.tree.clone();
            for (id, parent, position) in &moves {
                if let Some(item) = data.notes.tree.iter_mut().find(|item| item.id == *id) {
                    item.parent_id = parent.clone();
                    item.position = *position;
                }
            }
            before
        });
        let body: Vec<Value> = moves.iter().map(|(id, parent, position)| json!({ "id": id, "parentId": parent, "position": position })).collect();
        if let Err(error) = self.send("PUT", "/api/v1/notes/tree", Some(json!(body))).await {
            self.change(Part::Notes, |data| {
                data.notes.tree = before;
                data.notes.error = Some(LibraryError::from(&error));
            });
        }
        self.keep_notes(Keep::AsItIs);
        Value::Null
    }

    /// By title and text; with no answer, by title among the ones at hand.
    pub(super) async fn find_notes(&self, query: &str) -> Value {
        if query.trim().is_empty() {
            return json!([]);
        }
        match self.list(&format!("/api/v1/notes/search?q={}", escaped(query))).await {
            Ok(found) => found,
            Err(_) => json!(self
                .read(|data| titles_matching(&data.notes.tree, query))
                .into_iter()
                .map(|found| json!({ "id": found.id, "title": found.title, "excerpt": found.excerpt }))
                .collect::<Vec<_>>()),
        }
    }
}

/// The tree was changed here: a reading asked for before does not undo it.
fn shown_by_hand(data: &mut LibraryData) {
    data.desk.tree_turn += 1;
    data.desk.tree_shown = data.desk.tree_turn;
}

fn take_up(data: &mut LibraryData, record: &Record) {
    data.notes = LibraryNotes {
        revision: data.notes.revision,
        tree: rows::<NoteTreeItem>(record.tree.clone()),
        active_id: record.active_id.clone(),
        detail: record.detail.clone().filter(|detail| detail["note"]["id"].is_string()),
        pending_writes: record.pending(),
        ..LibraryNotes::default()
    };
    data.show_kept();
}

impl LibraryData {
    fn waiting(&self, stored: Option<&Record>) -> BTreeMap<String, PendingWrite> {
        match stored {
            Some(record) if !self.desk.unkept => record.pending(),
            _ => self.notes.pending_writes.clone(),
        }
    }

    /// What this tab has waiting for a note, if nobody took its place.
    fn own(&self, note: &str) -> Option<&(String, PendingWrite)> {
        self.desk.places.get(note).filter(|(place, write)| self.notes.pending_writes.get(place) == Some(write))
    }

    fn sent(&mut self, place: &str, write: &PendingWrite) {
        if self.notes.pending_writes.get(place) == Some(write) {
            self.notes.pending_writes.remove(place);
        }
        self.desk.places.retain(|_, own| (own.0.as_str(), &own.1) != (place, write));
    }

    /// Whether what is saved now came out of what waits, and replaces it.
    fn goes_on_from(&self, note: &str, write: &PendingWrite, from: Option<&String>) -> bool {
        from.is_none_or(|from| *from == write.base_hash || self.desk.past.get(note).is_some_and(|past| past.contains(from)))
    }

    /// The note is opened: what waits for it is shown, so from here on it is
    /// what is being written here. Of several, the last one.
    fn take_place(&mut self, note: &str) {
        if self.own(note).is_some() {
            return;
        }
        let waits = self.notes.pending_writes.iter().filter(|(place, _)| note_of(place) == note).max_by_key(|(_, write)| write.queued_at);
        match waits.map(|(place, write)| (place.clone(), write.clone())) {
            Some(own) => drop(self.desk.places.insert(note.to_string(), own)),
            None => drop(self.desk.places.remove(note)),
        }
    }

    /// The open note has to say what was written in it, and the version it
    /// came out of, or saving it on top would wipe out what another device
    /// wrote since.
    fn show_waiting(&mut self) {
        let Some(write) = note_id(&self.notes.detail).and_then(|note| self.own(note)).map(|(_, write)| write.clone()) else { return };
        if let Some(detail) = self.notes.detail.as_mut() {
            detail["note"]["body"] = json!(write.body);
            detail["note"]["bodyHash"] = json!(write.base_hash);
        }
    }

    fn show_kept(&mut self) {
        if let Some(note) = note_id(&self.notes.detail).map(str::to_string) {
            self.take_place(&note);
        }
        self.show_waiting();
    }

    /// Which version a save comes out of: the one its text was taken from, or
    /// the latest one if what came between was saved from here.
    fn base_of(&self, id: &str, from: Option<String>) -> String {
        let latest = self.desk.hashes.get(id).cloned().or_else(|| {
            let detail = self.notes.detail.as_ref().filter(|_| note_id(&self.notes.detail) == Some(id))?;
            Some(text_of(&detail["note"], "bodyHash").to_string())
        });
        match (from, latest) {
            (Some(from), Some(latest)) => {
                let ours = self.desk.past.get(id).is_some_and(|past| past.contains(&from));
                if from == latest || ours { latest } else { from }
            }
            (from, latest) => latest.or(from).unwrap_or_default(),
        }
    }
}

impl NoteDesk {
    fn doubt(&mut self, note: &str, body: &str, base: &str) {
        self.doubtful.entry(note.to_string()).or_default().insert(hash_of(body), base.to_string());
    }

    fn advance(&mut self, id: &str, base: &str, hash: String) {
        self.past.entry(id.to_string()).or_default().insert(base.to_string());
        self.hashes.insert(id.to_string(), hash);
    }
}
