//! Who is in, and everything the core holds because they are.
//!
//! There is one [`Person`] at a time. When someone else comes in, or nobody is
//! left, it is **replaced whole**: nothing has to remember to clear itself.
//! And everything that is asked for keeps hold of the one it was asked for
//! ([`Core::seated`]), so an answer that comes back late writes into a
//! `Person` nobody looks at any more, whatever it is and however it writes.
//!
//! So state of a person goes in [`Person`], never in `Inner`.
//! Guard: `person::tests::nothing_of_a_person_lives_outside_person`.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::session::Held;
use crate::{activity, call_lists, chat, collections, comms, counters, inbox, library, notes, notice, notice_prefs, open_list, org_admin, org_skills, overview, requests, users, voice, wall};
use crate::{ApiError, ConnectionState, Core, DocsState, Listener, MyWorkState, OrgsState, TaskState, TreeState};
#[cfg(feature = "servers")]
use crate::platform;

/// What was known of a place nobody has come in to yet is one of these too:
/// whoever comes in first keeps it.
#[derive(Default)]
pub(crate) struct Person {
    /// How many were in before: see [`Core::at_once`].
    visit: u64,
    pub(crate) held: Mutex<Option<Held>>,
    /// Someone else is in now, or nobody: see [`Core::is_gone`].
    gone: AtomicBool,
    /// Every access token this person has had here, hashed: how to tell whose
    /// a token that failed was.
    tokens: Mutex<HashSet<u64>>,
    /// The pair in hand could not be stored: see `Core::follow_storage`.
    pub(crate) unsaved: AtomicBool,
    /// El turno para renovar la sesión: ver `Core::refresh`.
    pub(crate) refreshing: tokio::sync::Mutex<()>,
    /// El turno para cambiar etiquetas, personas o agentes de una tarea: ver
    /// `Tasks::change_list`.
    pub(crate) listing: tokio::sync::Mutex<()>,
    /// Ver `Tasks::raise`.
    pub(crate) raising: AtomicBool,
    pub(crate) my_work: Mutex<MyWorkState>,
    /// On which local day the brief was last asked for: see
    /// `MyWork::load_brief`.
    pub(crate) brief_asked_on: Mutex<Option<chrono::NaiveDate>>,
    pub(crate) orgs: Mutex<OrgsState>,
    /// Lo último que se sabe que hay en disco de sus borradores.
    pub(crate) written: Mutex<Option<crate::saved_drafts::Record>>,
    /// Ya hay una escritura de borradores esperando su turno.
    pub(crate) saving_drafts: AtomicBool,
    /// Ya hay quien está volviendo a pedir las organizaciones.
    pub(crate) healing_orgs: AtomicBool,
    pub(crate) users: Mutex<users::UsersState>,
    pub(crate) invitations: Mutex<org_admin::InvitationsState>,
    pub(crate) org_skills: Mutex<org_skills::OrgSkillsState>,
    pub(crate) org_skills_turn: AtomicU64,
    pub(crate) org_skills_detail_turn: AtomicU64,
    pub(crate) tree: Mutex<TreeState>,
    /// How many recounts of the tree have been asked for: see
    /// `Tree::recount_soon`.
    pub(crate) tree_recounts: AtomicU64,
    pub(crate) open_list: Mutex<open_list::OpenListState>,
    /// Which reading of the open list is the current one: see
    /// `OpenList::refresh`.
    pub(crate) open_list_turn: AtomicU64,
    pub(crate) collection_saves: Mutex<HashMap<String, Arc<collections::SaveSlot>>>,
    pub(crate) activity: Mutex<Option<activity::ActivityState>>,
    /// Keeps each change of the activity and its notice together.
    pub(crate) activity_order: Mutex<()>,
    pub(crate) docs: Mutex<DocsState>,
    pub(crate) notes: Mutex<notes::NotesData>,
    pub(crate) library: Mutex<library::LibraryData>,
    /// Cuándo se leyó del servidor el documento abierto: ver
    /// `Docs::came_back`.
    pub(crate) doc_read_at: Mutex<Option<crate::rt::Instant>>,
    /// Cuántos guardados de documentación han salido bien: una lectura que
    /// se pidió antes de uno y llega después trae lo de antes, y no cuenta.
    pub(crate) doc_saves: AtomicU64,
    pub(crate) task: Mutex<TaskState>,
    pub(crate) counters: Mutex<counters::CountersData>,
    /// Cuántas veces se ha pedido volver a contar cada cosa: ver
    /// `Counters::reload_soon`.
    pub(crate) counter_reloads: [AtomicU64; counters::SOURCES],
    pub(crate) comms: Mutex<comms::CommsData>,
    /// Cuántas veces se ha pedido volver a traer las últimas líneas de los
    /// canales: ver `Comms::reload_soon`.
    pub(crate) comms_reloads: AtomicU64,
    pub(crate) chat: Mutex<chat::ChatData>,
    pub(crate) comms_page: Mutex<crate::comms_page::PageData>,
    pub(crate) notices: Mutex<notice::NoticeData>,
    pub(crate) prefs: Mutex<notice_prefs::PrefsData>,
    pub(crate) inbox: Mutex<inbox::InboxData>,
    /// Cuántas veces se ha pedido volver a traer la bandeja: ver
    /// `Inbox::reload_soon`.
    pub(crate) inbox_reloads: AtomicU64,
    pub(crate) requests: Mutex<requests::RequestsData>,
    pub(crate) wall: Mutex<wall::WallData>,
    pub(crate) overview: Mutex<overview::OverviewData>,
    /// Cuántas lecturas del resumen se han pedido: la que llega después de
    /// otra más nueva no pisa a ésta.
    pub(crate) overview_reads: AtomicU64,
    /// Cuántas veces se ha pedido releer el resumen: ver
    /// `Overview::server_event`.
    pub(crate) overview_reloads: AtomicU64,
    /// Cuál de las aperturas de una conversación es la vigente: ver
    /// `Chat::open`.
    pub(crate) chat_turn: AtomicU64,
    /// Cuántas veces se ha pedido releer la conversación: ver
    /// `Chat::refresh_soon`.
    pub(crate) chat_reloads: AtomicU64,
    /// Cuántas lecturas de la conversación se han pedido: ver
    /// `Chat::refresh`.
    pub(crate) chat_reads: AtomicU64,
    pub(crate) connection: Mutex<ConnectionState>,
    /// Qué stream de eventos es el vigente: ver `Stream::current`. It can be
    /// waited on, so that stopping one does not wait for its next byte.
    pub(crate) stream_turn: tokio::sync::watch::Sender<u64>,
    /// Cuántas recargas de «Mi trabajo» se han pedido: la que espera su
    /// respiro sólo carga si sigue siendo la última.
    pub(crate) my_work_reloads: AtomicU64,
    pub(crate) my_work_turn: AtomicU64,
    pub(crate) my_work_loading_key: Mutex<Option<(u64, String)>>,
    pub(crate) voice: Mutex<voice::VoiceData>,
    pub(crate) call_lists: Mutex<call_lists::CallListsState>,
    /// Which reading of each call list is the current one.
    pub(crate) call_list_turns: Mutex<std::collections::HashMap<String, u64>>,
    /// Qué entrada a una sala es la vigente: ver `Voice::join_channel`.
    pub(crate) voice_turn: AtomicU64,
    /// Uno a la vez diciéndole al motor de voz cómo va el audio.
    pub(crate) voice_audio: Mutex<()>,
    /// Qué ronda de preguntas por la ocupación es la vigente.
    pub(crate) occupancy_turn: AtomicU64,
    /// Which round of Communication presence polling is the current one.
    pub(crate) presence_turn: AtomicU64,
    /// Qué timbre que sale es el vigente: su reloj sólo lo rinde si lo es.
    pub(crate) ring_turn: AtomicU64,
    /// Qué carga del chat de la llamada es la vigente: una respuesta que
    /// vuelve después de otra más nueva no pisa la lista.
    pub(crate) call_chat_turn: AtomicU64,
    #[cfg(feature = "servers")]
    pub(crate) platform: Mutex<platform::PlatformData>,
    /// Pone en fila los cambios de Plataforma con su aviso: ver
    /// `Platform::change`.
    #[cfg(feature = "servers")]
    pub(crate) platform_order: Mutex<()>,
    /// Los pases para hablar con los agentes, por servidor: ver
    /// `platform::agent`.
    #[cfg(feature = "servers")]
    pub(crate) agent_passes: Mutex<platform::agent::AgentPasses>,
}

fn fingerprint(token: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    token.hash(&mut hasher);
    hasher.finish()
}

impl Person {
    pub(crate) fn held(&self) -> Option<Held> {
        self.held.lock().expect("held lock").clone()
    }

    pub(crate) fn hold(&self, held: Held) {
        self.tokens.lock().expect("tokens lock").insert(fingerprint(&held.access_token));
        *self.held.lock().expect("held lock") = Some(held);
    }

    pub(crate) fn has_had(&self, access_token: &str) -> bool {
        self.tokens.lock().expect("tokens lock").contains(&fingerprint(access_token))
    }
}

impl Core {
    /// Whose this core is: the one it was tied to, or whoever is in now.
    pub(crate) fn person(&self) -> Arc<Person> {
        match &self.tied {
            Some(person) => person.clone(),
            None => self.inner.person.lock().expect("person lock").clone(),
        }
    }

    /// The same core tied to whoever is in **now**, for as long as it takes:
    /// if they leave halfway, the rest does not go on for the next one. One
    /// that is already tied stays as it is.
    ///
    /// Every handle (`my_work()`, `docs()`…) is made with it, and so has to be
    /// anything that takes more than one step.
    pub(crate) fn seated(&self) -> Core {
        Core { inner: self.inner.clone(), tied: Some(self.person()) }
    }

    /// Reads several pieces of state, all of the same person, and says which
    /// visit they are of: a number that changes every time someone leaves.
    /// Asking for them one by one can mix two people.
    pub fn at_once<T>(&self, read: impl Fn(&Core) -> T) -> (u64, T) {
        loop {
            let core = Core { inner: self.inner.clone(), tied: None }.seated();
            let all = read(&core);
            // Left halfway through: part of it may be from after.
            if !core.is_gone() {
                return (core.own().visit, all);
            }
        }
    }

    /// The person of a tied core. Only the handles reach the state, and they
    /// are always tied.
    pub(crate) fn own(&self) -> &Person {
        self.tied.as_deref().expect("made with `seated`")
    }

    /// Whoever this was for is not in any more. Never for a core that is not
    /// tied to anyone.
    pub(crate) fn is_gone(&self) -> bool {
        self.tied.as_ref().is_some_and(|person| person.gone.load(Ordering::SeqCst))
    }

    /// An answer is only good while whoever asked for it is in.
    pub(crate) fn still_here(&self) -> Result<(), ApiError> {
        if self.is_gone() { Err(ApiError::SessionExpired) } else { Ok(()) }
    }

    /// Tells whoever paints, unless it is about someone who left.
    pub(crate) fn tell(&self, say: impl FnOnce(&dyn Listener)) {
        if self.is_gone() {
            return;
        }
        say(&*self.inner.listener);
        // They left while it was being told, and this may have landed on top
        // of the empty screen of the next one: it is said again.
        if self.is_gone() {
            Core { inner: self.inner.clone(), tied: None }.seated().tell_everything();
        }
    }

    /// Puts another person in the place of the one there is. Whoever calls
    /// holds `seat_change`, and then hands the result to [`Core::changed_seat`].
    #[must_use]
    pub(crate) fn replace_person(&self, held: Option<Held>) -> Option<Arc<Person>> {
        let leaving = self.inner.person.lock().expect("person lock").clone();
        self.keep_writing(&leaving);
        let next = Arc::new(Person { visit: leaving.visit + 1, ..Person::default() });
        if let Some(held) = held {
            next.hold(held);
        }
        Core { inner: self.inner.clone(), tied: Some(next.clone()) }.restore();
        let left = std::mem::replace(&mut *self.inner.person.lock().expect("person lock"), next);
        left.gone.store(true, Ordering::SeqCst);
        *left.held.lock().expect("held lock") = None;
        Some(left)
    }

    /// Stores a preference for the next start. Not one of someone who left:
    /// it would be the first thing the next one finds.
    pub(crate) fn remember(&self, key: &str, value: &str) {
        if !self.is_gone() {
            let _ = self.inner.storage.set(key, value);
        }
    }

    /// What this machine remembers, for whoever is in.
    pub(crate) fn restore(&self) {
        self.my_work().restore_preferences();
        self.orgs().restore();
        self.comms().restore();
        self.library().restore();
        self.give_back_writing();
    }

    /// Winds up what the one who left had running, and tells who is in now.
    /// Without `seat_change`: this calls out.
    pub(crate) fn changed_seat(&self, left: Option<Arc<Person>>) {
        let now = Core { inner: self.inner.clone(), tied: None }.seated();
        match left {
            Some(left) => {
                let left = Core { inner: self.inner.clone(), tied: Some(left) };
                left.stream().retire();
                left.platform().retire();
                left.voice().retire();
                now.tell_everything();
            }
            None => {
                // They came in with something half written (`kept_writing`).
                let (docs, notes) = (now.docs().state(), now.notes().state());
                if docs.edit.is_some() {
                    now.tell(|to| to.docs_changed(docs));
                }
                if notes.edit.is_some() {
                    now.tell(|to| to.notes_changed(notes));
                }
                for state in now.library().state() {
                    now.tell(|to| to.library_changed(state));
                }
                now.tell(|to| to.session_changed(now.session()))
            }
        }
    }

    /// Every piece of state there is, for a screen that was painting someone
    /// else's. Guard: `person::tests::every_state_is_told_when_the_person_changes`.
    fn tell_everything(&self) {
        self.tell(|to| to.connection_changed(self.stream().state()));
        self.tell(|to| to.orgs_changed(self.orgs().state()));
        self.tell(|to| to.tree_changed(self.tree().state()));
        self.tell(|to| to.open_list_changed(self.open_list().state()));
        self.tell(|to| to.activity_changed(self.activity().state()));
        self.tell(|to| to.my_work_changed(self.my_work().state()));
        self.tell(|to| to.task_changed(self.tasks().state()));
        self.tell(|to| to.docs_changed(self.docs().state()));
        self.tell(|to| to.notes_changed(self.notes().state()));
        for state in self.library().state() {
            self.tell(|to| to.library_changed(state));
        }
        self.tell(|to| to.counters_changed(self.counters().state()));
        self.tell(|to| to.comms_changed(self.comms().state_to_tell()));
        self.tell(|to| to.thread_changed(self.chat().state_to_tell()));
        self.tell(|to| to.inbox_changed(self.inbox().state()));
        self.tell(|to| to.requests_changed(self.requests().state()));
        self.tell(|to| to.wall_changed(self.wall().state()));
        self.tell(|to| to.overview_changed(self.overview().state()));
        self.tell(|to| to.org_skills_changed(self.org_skills().state()));
        self.tell(|to| to.users_changed(self.users().state()));
        self.tell(|to| to.invitations_changed(self.orgs().invitations()));
        self.tell(|to| to.voice_changed(self.voice().state()));
        self.tell(|to| to.call_lists_changed(self.call_lists().state()));
        #[cfg(feature = "servers")]
        self.tell(|to| to.platform_changed(self.platform().state()));
        // The last one: whoever hears that someone came in finds a clean place.
        self.tell(|to| to.session_changed(self.session()));
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    fn source(name: &str) -> String {
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(name)).unwrap()
    }

    /// The lines of an item, from the one that opens it to its closing brace.
    fn item(source: &str, opening: &str) -> Vec<String> {
        let mut lines = source.lines().skip_while(|line| line.trim() != opening);
        let first = lines.next().unwrap_or_else(|| panic!("no `{opening}`"));
        let close = format!("{}}}", &first[..first.len() - first.trim_start().len()]);
        lines.take_while(|line| *line != close).map(|line| line.trim().to_string()).collect()
    }

    /// Breakage it catches: a new piece of state put in `Inner`, which
    /// outlives whoever it is about. What goes in `Person` is dropped whole
    /// and needs nothing else.
    #[test]
    fn nothing_of_a_person_lives_outside_person() {
        let fields: Vec<String> = item(&source("lib.rs"), "pub(crate) struct Inner {")
            .into_iter()
            .filter(|line| !line.starts_with("//") && !line.starts_with('#'))
            .filter_map(|line| line.split_once(':').map(|(name, _)| name.trim_start_matches("pub(crate) ").to_string()))
            .collect();
        assert_eq!(
            fields,
            ["config", "http", "storage", "listener", "voice_engine", "seat_change", "person", "kept_writing", "drafts", "disk"],
            "is it of whoever is in? Then it goes in `Person`"
        );
    }

    /// Breakage it catches: a handle that is not tied to anyone. Its late
    /// answers would be written into whoever is in by then.
    #[test]
    fn every_handle_is_tied_to_a_person() {
        fn walk(dir: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|ext| ext == "rs") && !path.ends_with("person.rs") {
                    let source = std::fs::read_to_string(&path).unwrap();
                    found.extend(source.lines().filter(|line| line.contains("{ core: ")).map(|line| format!("{}: {}", path.display(), line.trim())));
                }
            }
        }
        let mut made = Vec::new();
        walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut made);
        assert!(made.len() > 15, "the scan found too few: {made:?}");
        made.retain(|line| !line.contains("{ core: self.seated() }"));
        assert!(made.is_empty(), "use `self.seated()`:\n{}", made.join("\n"));
    }

    /// Breakage it catches: a new state whose screen keeps painting the
    /// person who left, because nobody told it that it is empty.
    #[test]
    fn every_state_is_told_when_the_person_changes() {
        let told = item(&source("person.rs"), "fn tell_everything(&self) {").join("\n");
        let events = source("events.rs");
        let states: Vec<&str> = events
            .lines()
            .filter_map(|line| line.trim().strip_prefix("fn ")?.split_once('('))
            .map(|(name, _)| name)
            .filter(|name| name.ends_with("_changed"))
            .collect();
        assert!(states.len() > 15, "the scan found too few: {states:?}");
        for state in states {
            assert!(told.contains(&format!("to.{state}(")), "`tell_everything` does not say `{state}`");
        }
    }
}
