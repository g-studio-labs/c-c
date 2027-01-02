//! Documents and notes that save by themselves, against a made up server that
//! keeps them as the real one does: every text has its version (`bodyHash`),
//! a note saved over another one leaves a copy, a document refuses. Each test
//! says the breakage it catches, checked by breaking the code (`/mutar`).

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use cac_core::{Config, Core, LibraryAnswer, LibraryAsk, LibraryChange, LibraryDrop, LibraryOwner, LibraryOwnerKind, Listener, ServerEvent, Session, Storage};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::watch;

#[derive(Default)]
/// What it holds, whether it is full, and whether reading it takes a while.
struct MemoryStorage(Mutex<HashMap<String, String>>, AtomicBool, AtomicBool);

impl Storage for MemoryStorage {
    fn get(&self, key: &str) -> Option<String> {
        let found = self.0.lock().unwrap().get(key).cloned();
        if self.2.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        found
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        if self.1.load(Ordering::SeqCst) {
            return Err("full".into());
        }
        self.0.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }
    fn remove(&self, key: &str) {
        self.0.lock().unwrap().remove(key);
    }
}

fn hash(body: &str) -> String {
    Sha256::digest(body.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// An answer worked out when the request came in and delivered when the test
/// says so.
#[derive(Clone)]
struct Gate(Arc<watch::Sender<bool>>, Arc<watch::Sender<usize>>);

impl Gate {
    fn new() -> Self {
        Self(Arc::new(watch::channel(false).0), Arc::new(watch::channel(0).0))
    }
    fn open(&self) {
        self.0.send_replace(true);
    }
    /// Until that many requests are waiting behind it.
    async fn holds(&self, many: usize) {
        self.1.subscribe().wait_for(|held| *held >= many).await.unwrap();
    }
    async fn wait(&self) {
        self.1.send_modify(|held| *held += 1);
        self.0.subscribe().wait_for(|open| *open).await.unwrap();
    }
}

#[derive(Clone)]
enum Trouble {
    Hold(Gate),
    /// It is done, and the answer never arrives.
    Lost,
    /// It is done, and whoever is in between says it took too long.
    TimedOut,
    Refused(u16, &'static str),
}

#[derive(Default)]
struct World {
    offline: bool,
    /// Once each: the verb, how the path starts, and what happens.
    troubles: Vec<(&'static str, String, Trouble)>,
    seen: Vec<(String, String, Value)>,
    /// `(id, parent, position, title, body, favorite)`
    notes: Vec<(String, Option<String>, i64, String, String, bool)>,
    tabs: BTreeMap<String, String>,
    /// `(id, parent, title, body)`, of the document `list:l1`.
    pages: Vec<(String, Option<String>, String, String)>,
    repo_body: String,
    next: u32,
}

type Reply = (u16, Value);

fn ok(data: Value) -> Reply {
    (200, envelope::envelope(&data))
}

fn refused(status: u16, code: &str) -> Reply {
    (status, json!({ "success": false, "error": code, "message": format!("told: {code}") }))
}

impl World {
    fn note(&self, id: &str) -> Value {
        let (id, parent, position, title, body, favorite) = self.notes.iter().find(|note| note.0 == id).unwrap();
        json!({ "id": id, "parentId": parent, "position": position, "title": title, "body": body, "bodyHash": hash(body), "favorite": favorite })
    }

    fn page(&self, id: &str) -> Value {
        let (id, parent, title, body) = self.pages.iter().find(|page| page.0 == id).unwrap();
        json!({ "id": id, "parentId": parent, "title": title, "body": body, "bodyHash": hash(body) })
    }

    fn page_tree(&self, owner: &str) -> Value {
        if owner != "l1" {
            return json!([{ "id": format!("of-{owner}"), "title": owner }]);
        }
        json!(self.pages.iter().map(|(id, parent, title, _)| json!({ "id": id, "parentId": parent, "title": title })).collect::<Vec<_>>())
    }

    fn doc(&self, owner: &str) -> Value {
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .filter_map(|(key, body)| key.strip_prefix(&format!("{owner}/")).map(|tab| json!({ "key": tab, "body": body, "bodyHash": hash(body) })))
            .collect();
        json!({ "doc": { "id": format!("doc-{owner}"), "orgId": "o1" }, "orgId": "o1", "tabs": tabs, "decisions": [] })
    }

    fn answer(&mut self, verb: &str, path: &str, query: &str, sent: &Value) -> Reply {
        let parts: Vec<&str> = path.trim_start_matches("/api/v1/").split('/').filter(|part| !part.is_empty()).collect();
        let text = |field: &str| sent[field].as_str().map(str::to_string);
        match (verb, parts.as_slice()) {
            ("GET", ["notes"]) => ok(json!(self.notes.iter().map(|(id, parent, position, title, body, favorite)| json!({ "id": id, "parentId": parent, "position": position, "title": title, "hasBody": !body.is_empty(), "favorite": favorite })).collect::<Vec<_>>())),
            ("GET", ["notes", id]) => ok(json!({ "note": self.note(id), "backlinks": [] })),
            ("PATCH", ["notes", id]) => {
                let at = self.notes.iter().position(|note| note.0 == *id).unwrap();
                if let Some(body) = text("body") {
                    if sent["baseHash"] != json!(hash(&self.notes[at].4)) {
                        self.next += 1;
                        let copy = format!("copy{}", self.next);
                        self.notes.push((copy.clone(), Some(id.to_string()), 9, "Copy".into(), body, false));
                        return ok(json!({ "note": self.note(id), "conflict": { "id": copy, "title": "Copy" } }));
                    }
                    self.notes[at].4 = body;
                }
                if let Some(title) = text("title") {
                    self.notes[at].3 = title;
                }
                if let Some(favorite) = sent["favorite"].as_bool() {
                    self.notes[at].5 = favorite;
                }
                ok(json!({ "note": self.note(id) }))
            }
            ("PUT", ["notes", "tree"]) => ok(json!({})),
            ("DELETE", ["notes", id]) => {
                self.notes.retain(|note| note.0 != *id && note.1.as_deref() != Some(id));
                ok(json!({ "deleted": 2 }))
            }
            ("GET", ["docs"]) => ok(if self.tabs.contains_key("l1/overview") { json!({ "list:l1": { "hasDoc": true } }) } else { json!({}) }),
            ("GET", ["docs", _, owner]) => ok(self.doc(owner)),
            ("PATCH", ["docs", _, owner]) => ok(json!({ "id": format!("doc-{owner}"), "orgId": "o1", "pinned": sent["pinned"] })),
            ("PUT", ["docs", _, owner, "tabs", tab]) => {
                let key = format!("{owner}/{tab}");
                let there = self.tabs.get(&key).cloned().unwrap_or_default();
                if !there.is_empty() && sent["baseHash"] != json!(hash(&there)) {
                    return refused(409, "doc-conflict");
                }
                self.tabs.insert(key, text("body").unwrap());
                ok(self.doc(owner))
            }
            ("POST", ["docs", _, owner, "tabs", tab, "append"]) => {
                self.tabs.entry(format!("{owner}/{tab}")).or_default().push_str(&text("body").unwrap());
                ok(self.doc(owner))
            }
            ("GET", ["docs", _, owner, "pages"]) => ok(self.page_tree(owner)),
            ("POST", ["docs", _, "l1", "pages"]) => {
                self.pages.push(("new".into(), text("parentId"), text("title").unwrap(), String::new()));
                ok(self.page("new"))
            }
            ("GET", ["docs", _, _, "pages", id]) => ok(json!({ "page": self.page(id), "crumbs": [] })),
            ("PUT", ["docs", _, _, "pages", id]) => {
                let at = self.pages.iter().position(|page| page.0 == *id).unwrap();
                if let Some(body) = text("body") {
                    if sent["baseHash"] != json!(hash(&self.pages[at].3)) {
                        return refused(409, "doc-page-conflict");
                    }
                    self.pages[at].3 = body;
                }
                if let Some(title) = text("title") {
                    self.pages[at].2 = title;
                }
                ok(self.page(id))
            }
            ("POST", ["docs", _, _, "pages", id, "move"]) => {
                let at = self.pages.iter().position(|page| page.0 == *id).unwrap();
                self.pages[at].1 = text("parentId");
                ok(self.page_tree("l1"))
            }
            ("DELETE", ["docs", _, _, "pages", id]) => ok(json!({ "pages": if *id == "p1" { 2 } else { 1 } })),
            ("GET", ["repo-docs"]) => ok(json!([{ "repoId": 7, "fullName": "acme/web", "files": [{ "id": "r1", "path": "README.md", "title": self.repo_body }] }])),
            ("GET", ["repo-docs", "lookup"]) if query.contains("README.md") => ok(json!({ "id": "r1", "repoId": 7, "body": self.repo_body })),
            ("GET", ["repo-docs", "r1"]) => ok(json!({ "id": "r1", "repoId": 7, "body": self.repo_body })),
            _ => refused(404, "not-found"),
        }
    }
}

/// On a thread of its own, so that nothing of how a test runs holds it back.
fn serve(world: Arc<Mutex<World>>) -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            while let Ok((stream, _)) = listener.accept().await {
                let world = world.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |request| handle(world.clone(), request));
                    let _ = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
                });
            }
        });
    });
    address
}

async fn handle(world: Arc<Mutex<World>>, request: hyper::Request<Incoming>) -> Result<hyper::Response<Full<Bytes>>, std::io::Error> {
    let (parts, body) = request.into_parts();
    let body = body.collect().await.map(|body| body.to_bytes()).unwrap_or_default();
    let (verb, path) = (parts.method.as_str(), parts.uri.path());
    let (reply, trouble) = {
        let mut world = world.lock().unwrap();
        if world.offline {
            return Err(std::io::Error::other("cut"));
        }
        let sent = serde_json::from_slice(&body).unwrap_or(Value::Null);
        world.seen.push((verb.into(), path.into(), sent.clone()));
        let at = world.troubles.iter().position(|(of, start, _)| *of == verb && path == start);
        let trouble = at.map(|at| world.troubles.remove(at).2);
        let reply = match trouble {
            Some(Trouble::Refused(status, code)) => refused(status, code),
            _ => world.answer(verb, path, parts.uri.query().unwrap_or_default(), &sent),
        };
        let reply = if matches!(trouble, Some(Trouble::TimedOut)) { refused(504, "timed-out") } else { reply };
        (reply, trouble)
    };
    match trouble {
        Some(Trouble::Hold(gate)) => gate.wait().await,
        Some(Trouble::Lost) => return Err(std::io::Error::other("lost")),
        _ => {}
    }
    Ok(hyper::Response::builder().status(reply.0).body(Full::new(Bytes::from(reply.1.to_string()))).unwrap())
}

#[derive(Default)]
struct Heard(Mutex<Vec<LibraryChange>>);

impl Listener for Heard {
    fn session_changed(&self, _: Option<Session>) {}
    fn library_changed(&self, state: LibraryChange) {
        self.0.lock().unwrap().push(state);
    }
}

struct Rig {
    world: Arc<Mutex<World>>,
    address: SocketAddr,
    storage: Arc<MemoryStorage>,
    heard: Arc<Heard>,
    core: Core,
}

fn person(id: &str) -> Session {
    serde_json::from_value(json!({ "id": id, "username": id })).unwrap()
}

fn core_on(address: SocketAddr, storage: Arc<MemoryStorage>, heard: Arc<Heard>) -> Core {
    Core::new(Config::new(format!("http://{address}")), storage, heard).unwrap()
}

/// Ana is in. `a` holds `b`; the document `list:l1` has `p1` with `p2` inside
/// and `p3`.
fn rig() -> Rig {
    let note = |id: &str, parent: Option<&str>, position, title: &str, body: &str| (id.to_string(), parent.map(str::to_string), position, title.to_string(), body.to_string(), false);
    let page = |id: &str, parent: Option<&str>, title: &str| (id.to_string(), parent.map(str::to_string), title.to_string(), format!("text of {id}"));
    let world = Arc::new(Mutex::new(World {
        notes: vec![note("a", None, 0, "Alpha", "one"), note("b", Some("a"), 0, "Beta", "two"), note("c", None, 1, "Gamma", "three")],
        tabs: BTreeMap::from([("l1/overview".to_string(), "first".to_string()), ("l2/overview".to_string(), "other".to_string())]),
        pages: vec![page("p1", None, "One"), page("p2", Some("p1"), "Two"), page("p3", None, "Three")],
        repo_body: "before".into(),
        ..World::default()
    }));
    let address = serve(world.clone());
    let (storage, heard) = (Arc::new(MemoryStorage::default()), Arc::new(Heard::default()));
    let core = core_on(address, storage.clone(), heard.clone());
    core.sign_in(person("ana"), "access".into(), "refresh".into()).unwrap();
    Rig { world, address, storage, heard, core }
}

fn list(id: &str) -> LibraryOwner {
    LibraryOwner { kind: LibraryOwnerKind::List, id: id.into() }
}

impl Rig {
    fn world(&self) -> std::sync::MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }
    fn trouble(&self, verb: &'static str, path: &str, trouble: Trouble) {
        self.world().troubles.push((verb, path.into(), trouble));
    }
    fn hold(&self, verb: &'static str, path: &str) -> Gate {
        let gate = Gate::new();
        self.trouble(verb, path, Trouble::Hold(gate.clone()));
        gate
    }
    fn body_of(&self, id: &str) -> String {
        self.world().notes.iter().find(|note| note.0 == id).unwrap().4.clone()
    }
    fn copies(&self) -> Vec<String> {
        self.world().notes.iter().filter(|note| note.0.starts_with("copy")).map(|note| note.4.clone()).collect()
    }
    fn asked(&self, verb: &str, path: &str) -> usize {
        self.world().seen.iter().filter(|(of, at, _)| of == verb && at == path).count()
    }
    /// The same person on another machine, or in another tab.
    fn someone_writes(&self, id: &str, body: &str) {
        self.world().notes.iter_mut().find(|note| note.0 == id).unwrap().4 = body.into();
    }
    fn other_tab(&self) -> Core {
        core_on(self.address, self.storage.clone(), self.heard.clone())
    }
    async fn ask(&self, ask: LibraryAsk) -> LibraryAnswer {
        self.core.library().ask(ask).await
    }
    /// Asks without waiting for the answer.
    fn start(&self, ask: LibraryAsk) -> tokio::task::JoinHandle<LibraryAnswer> {
        let library = self.core.library();
        tokio::spawn(async move { library.ask(ask).await })
    }
}

fn piece(core: &Core, name: &str) -> Value {
    core.library().state().iter().map(|state| json!(state)).find(|state| state["part"] == name).unwrap()["state"].clone()
}

fn open_note(id: &str, turn: u64) -> LibraryAsk {
    LibraryAsk::OpenNote { id: id.into(), turn }
}

fn save_note(id: &str, body: &str, from: Option<&str>, turn: u64) -> LibraryAsk {
    LibraryAsk::SaveNote { id: id.into(), body: body.into(), from: from.map(hash), turn }
}

fn save_tab(body: &str, base: &str) -> LibraryAsk {
    LibraryAsk::SaveDocTab { owner: list("l1"), tab: "overview".into(), body: body.into(), base_hash: Some(hash(base)) }
}

fn save_page(id: &str, body: &str, base: &str) -> LibraryAsk {
    LibraryAsk::SavePage { owner: list("l1"), page_id: id.into(), title: None, body: Some(body.into()), base_hash: Some(hash(base)) }
}

fn open_page(owner: &str, id: &str, turn: u64) -> LibraryAsk {
    LibraryAsk::OpenPage { owner: list(owner), page_id: id.into(), turn }
}

fn failed(answer: &LibraryAnswer) -> Option<&str> {
    answer.error.as_ref().map(|error| error.code.as_str())
}

fn ids(tree: &Value) -> Vec<&str> {
    tree.as_array().unwrap().iter().map(|item| item["id"].as_str().unwrap()).collect()
}

// ─── Notes ───────────────────────────────────────────────────────────────────

/// Breakage it catches: what was written with no network lost with the app
/// closed, read back without it, handed to somebody else, or sent twice.
#[tokio::test]
async fn what_is_written_offline_waits_on_this_machine_for_whoever_wrote_it() {
    let rig = rig();
    rig.ask(LibraryAsk::LoadNotes).await;
    rig.ask(open_note("a", 1)).await;
    rig.world().offline = true;
    let answer = rig.ask(save_note("a", "offline", Some("one"), 1)).await;
    assert_eq!((failed(&answer), answer.reached), (None, Some(0)), "it waits: that is not a failure");

    let again = core_on(rig.address, rig.storage.clone(), rig.heard.clone());
    again.library().ask(open_note("a", 1)).await;
    let notes = piece(&again, "notes");
    assert_eq!((&notes["detail"]["note"]["body"], notes["tree"].as_array().unwrap().len()), (&json!("offline"), 3));
    assert_eq!(notes["error"], Value::Null, "it reads with no network: there is nothing to say");

    rig.world().offline = false;
    again.sign_in(person("eva"), "access2".into(), "refresh2".into()).unwrap();
    again.library().ask(LibraryAsk::DrainNotes).await;
    assert_eq!(piece(&again, "notes")["pendingWrites"], json!({}));
    assert_eq!(rig.body_of("a"), "one", "another person does not send it");

    again.sign_in(person("ana"), "access3".into(), "refresh3".into()).unwrap();
    again.library().ask(LibraryAsk::DrainNotes).await;
    again.library().ask(LibraryAsk::DrainNotes).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies().len(), rig.asked("PATCH", "/api/v1/notes/a")), ("offline", 0, 1));
    assert_eq!(piece(&again, "notes")["pendingWrites"], json!({}));
    let third = core_on(rig.address, rig.storage.clone(), rig.heard.clone());
    assert_eq!(piece(&third, "notes")["pendingWrites"], json!({}), "nor is it kept as waiting once sent");
}

/// Breakage it catches: a browser keeps one record for whoever is in, and the
/// next person reading the notes of the one before.
#[tokio::test]
async fn a_record_of_somebody_else_is_not_read() {
    let rig = rig();
    rig.ask(LibraryAsk::LoadNotes).await;
    rig.ask(open_note("a", 1)).await;
    let record = rig.storage.get("library-ana").unwrap();
    rig.storage.set("library-eva", &record).unwrap();
    rig.core.sign_in(person("eva"), "access2".into(), "refresh2".into()).unwrap();
    let notes = piece(&rig.core, "notes");
    assert_eq!((&notes["tree"], &notes["detail"]), (&json!([]), &Value::Null));
}

/// Breakage it catches: a save that arrived and whose answer did not, sent
/// again from the version before it: it clashes with itself and leaves a copy.
#[tokio::test]
async fn a_save_whose_answer_was_lost_does_not_clash_with_itself() {
    let rig = rig();
    rig.ask(open_note("a", 1)).await;
    rig.trouble("PATCH", "/api/v1/notes/a", Trouble::Lost);
    rig.ask(save_note("a", "one more", Some("one"), 1)).await;
    assert!(piece(&rig.core, "notes")["pendingWrites"]["a"].is_object());
    rig.ask(LibraryAsk::DrainNotes).await;
    assert_eq!(piece(&rig.core, "notes")["pendingWrites"], json!({}));

    rig.trouble("PATCH", "/api/v1/notes/a", Trouble::Lost);
    rig.ask(save_note("a", "two more", Some("one"), 2)).await;
    rig.ask(save_note("a", "three more", Some("one"), 3)).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies().len()), ("three more", 0));
    assert_eq!(piece(&rig.core, "notes")["pendingWrites"], json!({}));
}

/// Breakage it catches: what is written after losing to another device saved
/// over what that device wrote, or one copy more with every pause.
#[tokio::test]
async fn after_a_conflict_the_writing_goes_on_in_its_copy() {
    let rig = rig();
    rig.ask(open_note("a", 1)).await;
    rig.someone_writes("a", "from the phone");
    rig.ask(save_note("a", "mine", Some("one"), 1)).await;
    let notes = piece(&rig.core, "notes");
    assert_eq!(notes["conflictNotice"], json!({ "noteId": "a", "conflictId": "copy1", "conflictTitle": "Copy" }));
    assert!(ids(&notes["tree"]).contains(&"copy1"));

    rig.ask(save_note("a", "mine and more", Some("one"), 2)).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies()), ("from the phone", vec!["mine and more".to_string()]));

    // Opened again it is what it says, and is written there.
    rig.ask(open_note("a", 2)).await;
    rig.ask(save_note("a", "agreed", Some("from the phone"), 3)).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies().len()), ("agreed", 1));
}

/// Breakage it catches: a note read from what this machine kept, written on,
/// and saved over what changed since as if it had been seen.
#[tokio::test]
async fn a_text_taken_from_the_old_copy_does_not_wipe_out_the_new_one() {
    let rig = rig();
    rig.ask(open_note("a", 1)).await;
    rig.ask(LibraryAsk::CloseNote { turn: 2 }).await;
    rig.someone_writes("a", "from the phone");
    rig.ask(open_note("a", 3)).await;
    rig.ask(save_note("a", "one, longer", Some("one"), 1)).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies()), ("from the phone", vec!["one, longer".to_string()]));

    // The same with one that was still waiting when it was opened.
    rig.world().offline = true;
    rig.ask(save_note("c", "offline", None, 2)).await;
    rig.world().offline = false;
    rig.someone_writes("c", "also the phone");
    rig.ask(open_note("c", 4)).await;
    let base = piece(&rig.core, "notes")["detail"]["note"]["bodyHash"].as_str().unwrap().to_string();
    rig.ask(LibraryAsk::SaveNote { id: "c".into(), body: "offline, longer".into(), from: Some(base), turn: 3 }).await;
    assert_eq!(rig.body_of("c"), "also the phone");
    assert!(rig.copies().contains(&"offline, longer".to_string()));
}

/// Breakage it catches: two saves of one note at once, the second from the
/// version before the first; a middle one sent for nothing; or the last one,
/// which leaves when another note is already open, sent with no version.
#[tokio::test]
async fn the_saves_of_a_note_go_one_at_a_time() {
    let rig = rig();
    rig.ask(open_note("a", 1)).await;
    let gate = rig.hold("PATCH", "/api/v1/notes/a");
    let first = rig.start(save_note("a", "x", Some("one"), 1));
    gate.holds(1).await;
    let rest: Vec<_> = ["xy", "xyz"].iter().zip(2..).map(|(body, turn)| rig.start(save_note("a", body, Some("one"), turn))).collect();
    tokio::task::yield_now().await;
    rig.ask(open_note("c", 2)).await;
    gate.open();
    first.await.unwrap();
    for save in rest {
        save.await.unwrap();
    }
    assert_eq!((rig.body_of("a").as_str(), rig.copies().len(), rig.asked("PATCH", "/api/v1/notes/a")), ("xyz", 0, 2));
    let notes = piece(&rig.core, "notes");
    assert_eq!((&notes["detail"]["note"]["id"], &notes["savedAt"]), (&json!("c"), &Value::Null), "the one open now was not saved");
}

/// Breakage it catches: a reading from before a save, or of a note already
/// left, painted when it arrives.
#[tokio::test]
async fn a_late_reading_does_not_bring_back_an_old_text_nor_another_note() {
    let rig = rig();
    let gate = rig.hold("GET", "/api/v1/notes/a");
    let reading = rig.start(open_note("a", 1));
    gate.holds(1).await;
    rig.ask(save_note("a", "newer", Some("one"), 1)).await;
    gate.open();
    reading.await.unwrap();
    let notes = piece(&rig.core, "notes");
    assert_eq!((&notes["detail"]["note"]["body"], &notes["loadingDetail"]), (&json!("newer"), &json!(false)));

    let gate = rig.hold("GET", "/api/v1/notes/c");
    let late = rig.start(open_note("c", 2));
    gate.holds(1).await;
    rig.ask(open_note("b", 3)).await;
    gate.open();
    late.await.unwrap();
    assert_eq!(piece(&rig.core, "notes")["detail"]["note"]["id"], "b");
    rig.ask(open_note("c", 2)).await;
    assert_eq!(piece(&rig.core, "notes")["activeId"], "b", "asked for before the one open now");
}

/// Breakage it catches: a star or a move the server refused left as if it had
/// been done, or refused in silence; and a tree asked for before the move
/// putting it back.
#[tokio::test]
async fn what_the_server_refuses_goes_back_to_how_it_was() {
    let rig = rig();
    rig.ask(LibraryAsk::LoadNotes).await;
    let before = piece(&rig.core, "notes")["tree"].clone();
    rig.trouble("PATCH", "/api/v1/notes/a", Trouble::Refused(500, "internal"));
    rig.ask(LibraryAsk::ToggleNoteFavorite { id: "a".into() }).await;
    let notes = piece(&rig.core, "notes");
    assert_eq!((&notes["tree"], &notes["error"]["status"]), (&before, &json!(500)));

    let drop = || LibraryAsk::DropNote { id: "c".into(), target: "a".into(), at: LibraryDrop::Inside };
    let gate = rig.hold("PUT", "/api/v1/notes/tree");
    rig.trouble("PUT", "/api/v1/notes/tree", Trouble::Refused(409, "cycle"));
    let old = rig.hold("GET", "/api/v1/notes/");
    let reading = rig.start(LibraryAsk::LoadNotes);
    old.holds(1).await;
    let moving = rig.start(drop());
    gate.holds(1).await;
    old.open();
    reading.await.unwrap();
    let parent = |notes: &Value| notes["tree"].as_array().unwrap().iter().find(|item| item["id"] == "c").unwrap()["parentId"].clone();
    assert_eq!(parent(&piece(&rig.core, "notes")), "a", "seen at once, and not undone by what was asked for before");
    gate.open();
    moving.await.unwrap();

    rig.ask(LibraryAsk::DropNote { id: "c".into(), target: "a".into(), at: LibraryDrop::Before }).await;
    let notes = piece(&rig.core, "notes");
    assert_eq!((parent(&notes), &notes["error"]["code"]), (json!("a"), &json!("cycle")));
}

/// Breakage it catches: the open note left on screen after deleting the one
/// it was in; and searching with no network finding nothing.
#[tokio::test]
async fn deleting_closes_what_was_inside_and_titles_are_found_offline() {
    let rig = rig();
    rig.ask(LibraryAsk::LoadNotes).await;
    rig.ask(open_note("b", 1)).await;
    let answer = rig.ask(LibraryAsk::DeleteNote { id: "a".into() }).await;
    let notes = piece(&rig.core, "notes");
    assert_eq!((answer.value, &notes["activeId"], ids(&notes["tree"])), (json!(2), &Value::Null, vec!["c"]));
    rig.world().offline = true;
    assert_eq!(ids(&rig.ask(LibraryAsk::FindNotes { query: "gam".into() }).await.value), ["c"]);
}

/// Breakage it catches: a tab that keeps its notes wiping out what another
/// one has waiting, or not sending it; and signing out by hand leaving it all
/// on the machine.
#[tokio::test]
async fn two_tabs_share_what_is_waiting_and_signing_out_forgets_it() {
    let rig = rig();
    let other = core_on(rig.address, rig.storage.clone(), rig.heard.clone());
    rig.world().offline = true;
    rig.ask(save_note("a", "tab one", Some("one"), 1)).await;
    other.library().ask(save_note("c", "tab two", Some("three"), 1)).await;
    rig.world().offline = false;
    rig.ask(LibraryAsk::DrainNotes).await;
    assert_eq!((rig.body_of("a").as_str(), rig.body_of("c").as_str()), ("tab one", "tab two"));
    other.library().ask(LibraryAsk::DrainNotes).await;
    assert_eq!((rig.copies().len(), rig.asked("PATCH", "/api/v1/notes/a")), (0, 1), "sent by one of the two");

    // While this one sends the first, the other sends the second, and newer.
    rig.world().offline = true;
    rig.ask(save_note("a", "tab one again", None, 2)).await;
    rig.ask(save_note("c", "old", Some("tab two"), 2)).await;
    rig.world().offline = false;
    let gate = rig.hold("GET", "/api/v1/notes/a");
    let draining = rig.start(LibraryAsk::DrainNotes);
    gate.holds(1).await;
    other.library().ask(open_note("c", 2)).await;
    other.library().ask(save_note("c", "newer", Some("tab two"), 3)).await;
    gate.open();
    draining.await.unwrap();
    assert_eq!((rig.body_of("a"), rig.body_of("c"), rig.copies().len()), ("tab one again".into(), "newer".into(), 0));

    assert!(rig.storage.0.lock().unwrap().keys().any(|key| key.starts_with("library-")));
    rig.core.logout().await;
    assert!(!rig.storage.0.lock().unwrap().keys().any(|key| key.starts_with("library-")));
}

/// Breakage it catches: what this tab had waiting, sent by the other one,
/// taken for something written by somebody else when the writing goes on.
#[tokio::test]
async fn what_the_other_tab_sent_does_not_clash_with_who_goes_on_writing() {
    let rig = rig();
    let other = rig.other_tab();
    rig.ask(open_note("a", 1)).await;
    rig.world().offline = true;
    rig.ask(save_note("a", "one, two", Some("one"), 1)).await;
    rig.world().offline = false;
    other.library().ask(LibraryAsk::DrainNotes).await;
    rig.ask(LibraryAsk::DrainNotes).await;
    rig.ask(save_note("a", "one, two, three", Some("one"), 2)).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies().len()), ("one, two, three", 0));
    rig.ask(save_note("a", "one, two, three, four", Some("one"), 3)).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies().len()), ("one, two, three, four", 0));

    // What is gone on with here was only written there.
    rig.world().offline = true;
    other.library().ask(save_note("c", "x", Some("three"), 4)).await;
    rig.ask(open_note("c", 2)).await;
    rig.world().offline = false;
    other.library().ask(LibraryAsk::DrainNotes).await;
    rig.ask(LibraryAsk::DrainNotes).await;
    rig.ask(save_note("c", "xy", Some("three"), 5)).await;
    assert_eq!((rig.body_of("c").as_str(), rig.copies().len()), ("xy", 0));

    // The other tab sent what is being replaced here, and was not told.
    rig.ask(open_note("c", 3)).await;
    rig.world().offline = true;
    rig.ask(save_note("c", "xyz", Some("xy"), 6)).await;
    rig.ask(save_note("c", "xyz1", Some("xy"), 7)).await;
    rig.world().offline = false;
    rig.trouble("PATCH", "/api/v1/notes/c", Trouble::Lost);
    other.library().ask(LibraryAsk::DrainNotes).await;
    assert_eq!(rig.body_of("c"), "xyz1");
    rig.world().offline = true;
    rig.ask(save_note("c", "xyz12", Some("xy"), 8)).await;
    rig.world().offline = false;
    rig.ask(LibraryAsk::DrainNotes).await;
    assert_eq!((rig.body_of("c").as_str(), rig.copies().len()), ("xyz12", 0));
}

/// Breakage it catches: two tabs that write the same note with no network
/// sharing one place for it, so that the last one wipes out the other; the
/// copy of one taking in what goes on being written in the other; and a text
/// of the other tab saved over without having been seen.
#[tokio::test]
async fn two_tabs_writing_one_note_offline_lose_neither() {
    let rig = rig();
    let other = rig.other_tab();
    rig.ask(open_note("a", 1)).await;
    other.library().ask(open_note("a", 1)).await;
    rig.world().offline = true;
    rig.ask(save_note("a", "mine", Some("one"), 1)).await;
    other.library().ask(save_note("a", "theirs", Some("one"), 1)).await;
    rig.ask(save_note("a", "mine, longer", Some("one"), 2)).await;
    other.library().ask(save_note("a", "theirs, longer", Some("one"), 2)).await;
    rig.world().offline = false;
    rig.ask(LibraryAsk::DrainNotes).await;
    other.library().ask(LibraryAsk::DrainNotes).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies()), ("mine, longer", vec!["theirs, longer".to_string()]));
    rig.ask(save_note("a", "mine, and on", Some("one"), 3)).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies()), ("mine, and on", vec!["theirs, longer".to_string()]));
    assert_eq!(piece(&rig.core, "notes")["pendingWrites"], json!({}));

    rig.ask(open_note("c", 2)).await;
    other.library().ask(open_note("c", 2)).await;
    rig.world().offline = true;
    other.library().ask(save_note("c", "theirs", Some("three"), 3)).await;
    rig.world().offline = false;
    rig.ask(LibraryAsk::DrainNotes).await;
    rig.ask(save_note("c", "mine", Some("three"), 4)).await;
    assert_eq!(rig.body_of("c"), "theirs", "it was never seen here");
    assert!(rig.copies().contains(&"mine".to_string()));
}

/// Breakage it catches: what is written over what another device left, already
/// on screen, sent to the copy that keeps what lost, and wiping it out.
#[tokio::test]
async fn what_is_written_over_what_won_goes_to_the_note() {
    let rig = rig();
    rig.ask(open_note("a", 1)).await;
    rig.world().offline = true;
    rig.ask(save_note("a", "mine offline", Some("one"), 1)).await;
    let again = rig.other_tab();
    again.library().ask(open_note("a", 2)).await;
    rig.world().offline = false;
    rig.someone_writes("a", "remote");
    again.library().ask(LibraryAsk::DrainNotes).await;
    assert_eq!(piece(&again, "notes")["detail"]["note"]["body"], "remote");
    for (body, turn) in [("remote and more", 5), ("remote and much more", 6)] {
        again.library().ask(save_note("a", body, Some("remote"), turn)).await;
        assert_eq!((rig.body_of("a").as_str(), rig.copies()), (body, vec!["mine offline".to_string()]));
    }

    // What is on screen may be what another tab has just left there.
    again.library().ask(open_note("b", 3)).await;
    rig.someone_writes("b", "remote");
    again.library().ask(save_note("b", "lost", Some("two"), 7)).await;
    rig.ask(open_note("b", 2)).await;
    rig.world().offline = true;
    rig.ask(save_note("b", "remote, longer", Some("remote"), 7)).await;
    rig.world().offline = false;
    again.library().ask(LibraryAsk::DrainNotes).await;
    assert_eq!(piece(&again, "notes")["detail"]["note"]["body"], "remote, longer");
    again.library().ask(save_note("b", "remote, longer still", Some("remote, longer"), 8)).await;
    assert_eq!((rig.body_of("b").as_str(), rig.copies()), ("remote, longer still", vec!["mine offline".to_string(), "lost".to_string()]));

    // Whoever had gone on writing what lost goes on in the copy, also from
    // the version before the last one it saved.
    rig.ask(open_note("c", 3)).await;
    rig.ask(save_note("c", "x", Some("three"), 7)).await;
    rig.someone_writes("c", "remote");
    rig.ask(save_note("c", "xy", Some("three"), 8)).await;
    rig.ask(save_note("c", "xyz", Some("three"), 9)).await;
    assert_eq!((rig.body_of("c").as_str(), rig.copies()), ("remote", vec!["mine offline".to_string(), "lost".to_string(), "xyz".to_string()]));

    // The other device went back to what this one started from: it is on
    // screen all the same.
    rig.ask(open_note("a", 4)).await;
    rig.ask(save_note("a", "x", Some("remote and much more"), 10)).await;
    rig.someone_writes("a", "remote and much more");
    rig.ask(save_note("a", "xy", Some("x"), 11)).await;
    rig.ask(save_note("a", "back, again", Some("remote and much more"), 12)).await;
    assert_eq!(rig.body_of("a"), "back, again");
    assert!(rig.copies().contains(&"xy".to_string()));
}

/// Breakage it catches: of two texts waiting for one note, the one on screen
/// given up when the other lands, and lost with the next save.
#[tokio::test]
async fn of_two_texts_waiting_neither_is_lost_by_going_on() {
    for (fails, offline_after) in [(false, false), (true, false), (true, true)] {
        let rig = rig();
        let other = rig.other_tab();
        rig.ask(open_note("a", 1)).await;
        other.library().ask(open_note("a", 1)).await;
        rig.world().offline = true;
        rig.ask(save_note("a", "mine", Some("one"), 1)).await;
        other.library().ask(save_note("a", "theirs", Some("one"), 1)).await;
        rig.world().offline = false;

        let again = rig.other_tab();
        again.library().ask(open_note("a", 2)).await;
        assert_eq!(piece(&again, "notes")["detail"]["note"]["body"], "theirs", "the last one written");
        let gate = rig.hold("PATCH", "/api/v1/notes/a");
        let library = again.library();
        let draining = tokio::spawn(async move { library.ask(LibraryAsk::DrainNotes).await });
        gate.holds(1).await;
        if fails {
            rig.trouble("GET", "/api/v1/notes/a", Trouble::Refused(503, "down"));
        }
        gate.open();
        draining.await.unwrap();
        let shown = if fails { "theirs" } else { "mine" };
        assert_eq!(piece(&again, "notes")["detail"]["note"]["body"], shown);

        // Whatever is saved next, it came out of the one that landed.
        rig.world().offline = offline_after;
        again.library().ask(save_note("a", "mine and more", Some("mine"), 5)).await;
        rig.world().offline = false;
        again.library().ask(LibraryAsk::DrainNotes).await;
        let mut texts = [rig.copies(), vec![rig.body_of("a")]].concat();
        texts.sort();
        assert_eq!(texts, ["mine and more", "theirs"]);
    }
}

/// Breakage it catches: several saves at once reading and writing what this
/// machine keeps, and one wiping out what another has just left waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_queued_at_once_is_all_kept() {
    let rig = rig();
    rig.ask(LibraryAsk::LoadNotes).await;
    rig.world().offline = true;
    rig.storage.2.store(true, Ordering::SeqCst);
    let saves: Vec<_> = (1..=20).map(|turn| rig.start(save_note(&format!("n{turn}"), "text", None, turn))).collect();
    for save in saves {
        save.await.unwrap();
    }
    assert_eq!(piece(&rig.core, "notes")["pendingWrites"].as_object().unwrap().len(), 20);
    assert_eq!(piece(&rig.other_tab(), "notes")["pendingWrites"].as_object().unwrap().len(), 20);
}

/// Breakage it catches: a tab that goes on from what the other one has waiting
/// leaving both texts to be sent, or the first tab wiping out the longer one.
#[tokio::test]
async fn what_is_waiting_can_be_gone_on_with_in_another_tab() {
    let rig = rig();
    let other = rig.other_tab();
    rig.ask(open_note("a", 1)).await;
    other.library().ask(open_note("a", 1)).await;
    rig.world().offline = true;
    rig.ask(save_note("a", "x", Some("one"), 1)).await;
    other.library().ask(open_note("a", 2)).await;
    assert_eq!(piece(&other, "notes")["detail"]["note"]["body"], "x");
    other.library().ask(save_note("a", "xy", Some("one"), 1)).await;
    assert_eq!(piece(&other, "notes")["pendingWrites"].as_object().unwrap().len(), 1, "it goes on from it");
    rig.ask(save_note("a", "xz", Some("one"), 2)).await;
    rig.world().offline = false;
    other.library().ask(LibraryAsk::DrainNotes).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies()), ("xy", vec!["xz".to_string()]));

    // It goes on while the first tab is sending what it goes on from.
    rig.world().offline = true;
    rig.ask(save_note("c", "x", Some("three"), 3)).await;
    other.library().ask(open_note("c", 3)).await;
    rig.world().offline = false;
    let gate = rig.hold("PATCH", "/api/v1/notes/c");
    let draining = rig.start(LibraryAsk::DrainNotes);
    gate.holds(1).await;
    rig.world().offline = true;
    other.library().ask(save_note("c", "xy", Some("three"), 4)).await;
    rig.world().offline = false;
    gate.open();
    draining.await.unwrap();
    other.library().ask(LibraryAsk::DrainNotes).await;
    assert_eq!((rig.body_of("c").as_str(), rig.copies().len()), ("xy", 1));
}

/// Breakage it catches: what was sent with no answer forgotten when more is
/// written on top of it, or when the reading that would tell fails too.
#[tokio::test]
async fn a_lost_answer_is_remembered_until_the_server_tells() {
    let rig = rig();
    rig.ask(open_note("a", 1)).await;
    rig.trouble("PATCH", "/api/v1/notes/a", Trouble::Lost);
    rig.ask(save_note("a", "x", Some("one"), 1)).await;
    rig.world().offline = true;
    rig.ask(save_note("a", "xy", Some("one"), 2)).await;
    rig.world().offline = false;
    rig.ask(LibraryAsk::DrainNotes).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies().len()), ("xy", 0));

    rig.trouble("PATCH", "/api/v1/notes/a", Trouble::Lost);
    rig.ask(save_note("a", "xyz", Some("one"), 3)).await;
    rig.trouble("GET", "/api/v1/notes/a", Trouble::Refused(500, "internal"));
    assert_eq!(failed(&rig.ask(save_note("a", "xyz and", Some("one"), 4)).await), None);
    rig.ask(LibraryAsk::DrainNotes).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies().len()), ("xyz and", 0));
    assert_eq!(piece(&rig.core, "notes")["pendingWrites"], json!({}));

    rig.trouble("PATCH", "/api/v1/notes/a", Trouble::TimedOut);
    assert_eq!(failed(&rig.ask(save_note("a", "x and y", Some("one"), 5)).await), Some("timed-out"));
    rig.ask(save_note("a", "x, y and z", Some("one"), 6)).await;
    assert_eq!((rig.body_of("a").as_str(), rig.copies().len()), ("x, y and z", 0));
}

/// Breakage it catches: what an earlier version had waiting ignored because
/// the core already keeps something, put over what it has since, taken twice,
/// or told as taken when there was nobody in or no room for it.
#[tokio::test]
async fn what_an_earlier_version_kept_is_taken_up_once() {
    let rig = rig();
    let record = |body: &str| json!({ "tree": [], "activeId": null, "detail": null, "pendingWrites": { "a": { "body": body, "baseHash": hash("one"), "queuedAt": 5 } } });
    let adopt = |body: &str| LibraryAsk::AdoptNotes { record: record(body) };
    rig.ask(LibraryAsk::LoadNotes).await;
    rig.world().offline = true;
    rig.ask(save_note("a", "since", Some("one"), 1)).await;
    rig.world().offline = false;
    rig.storage.1.store(true, Ordering::SeqCst);
    assert_eq!(failed(&rig.ask(adopt("from before")).await), Some("storage"));
    assert_eq!(piece(&rig.core, "notes")["pendingWrites"].as_object().unwrap().len(), 1, "it will be given again");
    rig.storage.1.store(false, Ordering::SeqCst);
    for _ in 0..2 {
        assert_eq!(failed(&rig.ask(adopt("from before")).await), None);
    }
    let notes = piece(&rig.core, "notes");
    assert_eq!((notes["pendingWrites"].as_object().unwrap().len(), notes["tree"].as_array().unwrap().len()), (2, 3));
    // The tree and the note that are there stay, either of them alone too.
    let old = || LibraryAsk::AdoptNotes { record: json!({ "tree": [{ "id": "a", "title": "Old" }], "activeId": "a", "detail": { "note": { "id": "a", "body": "old" } }, "pendingWrites": {} }) };
    rig.ask(old()).await;
    let notes = piece(&rig.core, "notes");
    assert_eq!((notes["tree"].as_array().unwrap().len(), &notes["activeId"]), (3, &Value::Null));
    let opened = self::rig();
    opened.ask(open_note("c", 1)).await;
    opened.ask(old()).await;
    assert_eq!(piece(&opened.core, "notes")["activeId"], "c");

    let again = rig.other_tab();
    again.library().ask(LibraryAsk::DrainNotes).await;
    let mut texts = rig.copies();
    texts.push(rig.body_of("a"));
    texts.sort();
    assert_eq!(texts, ["from before", "since"]);

    rig.core.logout().await;
    assert_eq!(failed(&rig.ask(adopt("of nobody")).await), Some("session-expired"));
    rig.core.sign_in(person("ana"), "access2".into(), "refresh2".into()).unwrap();
    rig.ask(LibraryAsk::AdoptNotes { record: json!({ "tree": [{ "id": "a", "title": "Alpha" }], "activeId": "a", "detail": { "note": { "id": "a", "body": "kept" } }, "pendingWrites": { "a": { "body": "waiting", "baseHash": "h", "queuedAt": 5 } } }) }).await;
    let notes = piece(&rig.core, "notes");
    assert_eq!((ids(&notes["tree"]), &notes["activeId"], &notes["detail"]["note"]["body"]), (vec!["a"], &json!("a"), &json!("waiting")), "with nothing of its own it takes it all");
    let next = piece(&rig.other_tab(), "notes");
    assert_eq!((ids(&next["tree"]), &next["detail"]["note"]["body"]), (vec!["a"], &json!("waiting")), "and it is kept");
}

/// Breakage it catches: an answer for somebody who left painted to the next
/// one, or what they had open still there.
#[tokio::test]
async fn nothing_of_who_left_reaches_the_next_one() {
    let rig = rig();
    rig.ask(open_page("l1", "p1", 1)).await;
    let (note, doc) = (rig.hold("GET", "/api/v1/notes/a"), rig.hold("GET", "/api/v1/docs/list/l1"));
    let late = [rig.start(open_note("a", 1)), rig.start(LibraryAsk::OpenDoc { owner: list("l1"), turn: 1 })];
    note.holds(1).await;
    doc.holds(1).await;
    rig.core.sign_in(person("eva"), "access2".into(), "refresh2".into()).unwrap();
    rig.heard.0.lock().unwrap().clear();
    note.open();
    doc.open();
    for answer in late {
        assert_eq!(answer.await.unwrap().state, [], "there is nothing to paint");
    }
    assert!(rig.heard.0.lock().unwrap().is_empty());
    let (notes, doc, pages) = (piece(&rig.core, "notes"), piece(&rig.core, "document"), piece(&rig.core, "pages"));
    assert_eq!((&notes["activeId"], &doc["owner"], &pages["owner"], &pages["pagesByOwner"]), (&Value::Null, &Value::Null, &Value::Null, &json!({})));
}

/// Breakage it catches: what was being written when the session ran out lost
/// with it, instead of waiting for whoever wrote it to come back.
#[tokio::test]
async fn what_was_being_written_when_the_session_ran_out_waits_too() {
    let rig = rig();
    rig.ask(open_note("a", 1)).await;
    rig.trouble("PATCH", "/api/v1/notes/a", Trouble::Refused(401, "expired-token"));
    rig.trouble("POST", "/api/v1/auth/refresh", Trouble::Refused(401, "invalid-token"));
    assert_eq!(failed(&rig.ask(save_note("a", "in the middle", Some("one"), 1)).await), Some("session-expired"));
    assert!(rig.core.session().is_none());
    rig.core.sign_in(person("ana"), "access2".into(), "refresh2".into()).unwrap();
    rig.ask(LibraryAsk::DrainNotes).await;
    assert_eq!(rig.body_of("a"), "in the middle");
}

// ─── The document ────────────────────────────────────────────────────────────

/// Breakage it catches: the second save clashing with the first; a reading
/// from before the save put over it; and a real conflict hidden, or won.
#[tokio::test]
async fn a_tab_is_saved_from_the_version_it_came_out_of() {
    let rig = rig();
    rig.ask(LibraryAsk::LoadDocMarks { org_id: "o1".into() }).await;
    let gate = rig.hold("GET", "/api/v1/docs/list/l1");
    let reading = rig.start(LibraryAsk::OpenDoc { owner: list("l1"), turn: 1 });
    gate.holds(1).await;
    let saved = rig.ask(save_tab("second", "first")).await;
    assert_eq!(saved.value, hash("second"));
    gate.open();
    reading.await.unwrap();
    assert_eq!(piece(&rig.core, "document")["doc"]["tabs"][0]["body"], "second");
    assert_eq!(rig.asked("GET", "/api/v1/docs/"), 2, "the node may have just got its mark");

    rig.world().tabs.insert("l1/overview".into(), "by an agent".into());
    let refused = rig.ask(save_tab("third", "second")).await;
    assert_eq!((failed(&refused), refused.reached), (Some("doc-conflict"), Some(409)));
    assert_eq!(rig.world().tabs["l1/overview"], "by an agent");
}

/// Breakage it catches: whoever writes told that somebody else changed what
/// only they did, because the answer to their own save was lost; and the
/// other way round, a lost answer as an excuse to win over somebody.
#[tokio::test]
async fn a_lost_answer_is_not_a_conflict_with_oneself() {
    let rig = rig();
    rig.trouble("PUT", "/api/v1/docs/list/l1/tabs/overview", Trouble::Lost);
    assert_eq!(failed(&rig.ask(save_tab("second", "first")).await), Some("network-error"));
    assert_eq!(rig.ask(save_tab("third", "first")).await.value, hash("third"));

    rig.trouble("PUT", "/api/v1/docs/list/l1/pages/p1", Trouble::Lost);
    rig.ask(save_page("p1", "x", "text of p1")).await;
    assert_eq!(rig.ask(save_page("p1", "xy", "text of p1")).await.value, hash("xy"));

    rig.trouble("PUT", "/api/v1/docs/list/l1/tabs/overview", Trouble::Lost);
    rig.ask(save_tab("fourth", "third")).await;
    rig.world().tabs.insert("l1/overview".into(), "by an agent".into());
    assert_eq!(failed(&rig.ask(save_tab("fifth", "third")).await), Some("doc-conflict"));
    assert_eq!(rig.world().tabs["l1/overview"], "by an agent");

    // It was somebody else's: what was lost says nothing from then on.
    rig.world().tabs.insert("l1/overview".into(), "fourth".into());
    assert_eq!(failed(&rig.ask(save_tab("fifth", "third")).await), Some("doc-conflict"));
}

/// Breakage it catches: the reading that would tell whether a save arrived
/// fails as well, and from there every save is a conflict with oneself.
#[tokio::test]
async fn a_lost_answer_is_not_a_conflict_either_when_the_reading_fails_too() {
    let rig = rig();
    let tab = ("/api/v1/docs/list/l1/tabs/overview", "/api/v1/docs/list/l1", save_tab("second", "first"), save_tab("third", "first"));
    let page = ("/api/v1/docs/list/l1/pages/p1", "/api/v1/docs/list/l1/pages/p1", save_page("p1", "second", "text of p1"), save_page("p1", "third", "text of p1"));
    for (path, source, first, next) in [tab, page] {
        rig.trouble("PUT", path, Trouble::Lost);
        rig.ask(first).await;
        rig.trouble("GET", source, Trouble::Lost);
        // The core asks again once by itself when a connection was cut.
        rig.trouble("GET", source, Trouble::Lost);
        assert_eq!(failed(&rig.ask(next.clone()).await), Some("network-error"));
        rig.world().troubles.clear();
        rig.trouble("GET", source, Trouble::Refused(503, "down"));
        assert_eq!(failed(&rig.ask(next.clone()).await), Some("down"));
        assert_eq!(rig.ask(next).await.value, hash("third"));
    }

    rig.trouble("PUT", "/api/v1/docs/list/l1/tabs/overview", Trouble::TimedOut);
    assert_eq!(failed(&rig.ask(save_tab("fourth", "third")).await), Some("timed-out"));
    assert_eq!(rig.ask(save_tab("fifth", "third")).await.value, hash("fifth"));
}

/// Breakage it catches: a node shown with a document it does not have any more,
/// because an earlier reading arrived last.
#[tokio::test]
async fn the_marks_are_the_last_ones_asked_for() {
    let rig = rig();
    let gate = rig.hold("GET", "/api/v1/docs/");
    let late = rig.start(LibraryAsk::LoadDocMarks { org_id: "o1".into() });
    gate.holds(1).await;
    rig.world().tabs.clear();
    rig.ask(LibraryAsk::LoadDocMarks { org_id: "o1".into() }).await;
    gate.open();
    late.await.unwrap();
    assert_eq!(piece(&rig.core, "marks")["marks"], json!({}));
}

/// Breakage it catches: the document of a node already left painted in the
/// one of now, and its change; and what changes a part taking the rest away.
#[tokio::test]
async fn the_document_on_screen_is_the_last_one_asked_for() {
    let rig = rig();
    let gate = rig.hold("GET", "/api/v1/docs/list/l1");
    let late = rig.start(LibraryAsk::OpenDoc { owner: list("l1"), turn: 1 });
    gate.holds(1).await;
    rig.ask(LibraryAsk::OpenDoc { owner: list("l2"), turn: 2 }).await;
    gate.open();
    late.await.unwrap();
    rig.ask(save_tab("second", "first")).await;
    let document = piece(&rig.core, "document");
    assert_eq!((&document["owner"]["id"], &document["doc"]["tabs"][0]["body"], &document["loading"]), (&json!("l2"), &json!("other"), &json!(false)));

    rig.ask(LibraryAsk::PatchDoc { owner: list("l2"), fields: json!({ "pinned": "here" }) }).await;
    let document = piece(&rig.core, "document");
    assert_eq!((&document["doc"]["doc"]["pinned"], &document["doc"]["tabs"][0]["body"]), (&json!("here"), &json!("other")));

    rig.ask(LibraryAsk::AppendToDocTab { owner: list("l2"), tab: "overview".into(), text: " and more".into() }).await;
    assert_eq!(piece(&rig.core, "document")["doc"]["tabs"][0]["body"], "other and more");

    rig.ask(LibraryAsk::CloseDoc { turn: 3 }).await;
    assert_eq!(piece(&rig.core, "document")["owner"], Value::Null);
}

// ─── Its pages ───────────────────────────────────────────────────────────────

/// Breakage it catches: the tree of a document that was left painted in the
/// one of now, its branch emptied, or the page a link asked for closed when
/// its document arrives.
#[tokio::test]
async fn the_pages_are_those_of_the_open_document() {
    let rig = rig();
    rig.ask(LibraryAsk::EnterPages { owner: list("l1"), turn: 1 }).await;
    let gate = rig.hold("GET", "/api/v1/docs/list/l1/pages");
    let late = rig.start(LibraryAsk::LoadPages { owner: list("l1") });
    gate.holds(1).await;
    rig.ask(open_page("l2", "p3", 2)).await;
    gate.open();
    late.await.unwrap();
    let pages = piece(&rig.core, "pages");
    assert_eq!((&pages["tree"], ids(&pages["pagesByOwner"]["list:l1"])), (&json!([]), vec!["p1", "p2", "p3"]));

    // A link opens the page, and its document is entered while it comes.
    let gate = rig.hold("GET", "/api/v1/docs/list/l2/pages/p3");
    let opening = rig.start(open_page("l2", "p3", 3));
    gate.holds(1).await;
    rig.ask(LibraryAsk::EnterPages { owner: list("l2"), turn: 4 }).await;
    gate.open();
    opening.await.unwrap();
    let pages = piece(&rig.core, "pages");
    assert_eq!((&pages["activePageId"], &pages["view"]["page"]["id"], ids(&pages["tree"])), (&json!("p3"), &json!("p3"), vec!["of-l2"]));
    assert_eq!(pages["loadingPage"], false, "it does not stay loading");

    rig.ask(LibraryAsk::EnterPages { owner: list("l1"), turn: 5 }).await;
    assert_eq!(piece(&rig.core, "pages")["activePageId"], Value::Null, "another document, another page");

    rig.ask(LibraryAsk::PeekPages { owner: list("l3") }).await;
    let pages = piece(&rig.core, "pages");
    assert_eq!((ids(&pages["tree"]), ids(&pages["pagesByOwner"]["list:l3"])), (vec!["p1", "p2", "p3"], vec!["of-l3"]));

    rig.ask(LibraryAsk::LoadPages { owner: list("l2") }).await;
    assert_eq!(ids(&piece(&rig.core, "pages")["tree"]), ["p1", "p2", "p3"], "asked for now, but of another document");

    let gate = rig.hold("GET", "/api/v1/docs/list/l1/pages");
    let late = rig.start(LibraryAsk::LoadPages { owner: list("l1") });
    gate.holds(1).await;
    rig.world().pages.pop();
    rig.ask(LibraryAsk::LoadPages { owner: list("l1") }).await;
    gate.open();
    late.await.unwrap();
    assert_eq!(ids(&piece(&rig.core, "pages")["tree"]), ["p1", "p2"], "an earlier reading does not bring it back");
}

/// Breakage it catches: a page that comes late painted in the one opened
/// after it, in the front page, or over a newer reading of itself.
#[tokio::test]
async fn a_late_page_is_not_painted_over_what_was_opened_after_it() {
    let rig = rig();
    let late = |turn| {
        let gate = rig.hold("GET", "/api/v1/docs/list/l1/pages/p1");
        (rig.start(open_page("l1", "p1", turn)), gate)
    };
    let view = || piece(&rig.core, "pages")["view"].clone();

    let (reading, gate) = late(1);
    gate.holds(1).await;
    rig.ask(open_page("l1", "p3", 2)).await;
    gate.open();
    reading.await.unwrap();
    assert_eq!(view()["page"]["id"], "p3");

    let (reading, gate) = late(3);
    gate.holds(1).await;
    rig.ask(LibraryAsk::ClosePage { turn: 4 }).await;
    gate.open();
    reading.await.unwrap();
    assert_eq!(view(), Value::Null);

    let (reading, gate) = late(5);
    gate.holds(1).await;
    rig.world().pages[0].3 = "by an agent".into();
    rig.ask(open_page("l1", "p1", 6)).await;
    gate.open();
    reading.await.unwrap();
    assert_eq!(view()["page"]["body"], "by an agent");
}

/// Breakage it catches: a move that waits for the server to be seen, or is
/// left done when it was refused; and one that cannot be sent at all.
#[tokio::test]
async fn a_moved_page_is_seen_at_once_and_goes_back_if_refused() {
    let rig = rig();
    rig.ask(LibraryAsk::EnterPages { owner: list("l1"), turn: 1 }).await;
    let drop = |id: &str, target: &str, at| LibraryAsk::DropPage { owner: list("l1"), page_id: id.into(), target: target.into(), at };
    let gate = rig.hold("POST", "/api/v1/docs/list/l1/pages/p3/move");
    let moving = rig.start(drop("p3", "p1", LibraryDrop::Before));
    gate.holds(1).await;
    assert_eq!(ids(&piece(&rig.core, "pages")["tree"]), ["p3", "p1", "p2"]);
    gate.open();
    moving.await.unwrap();
    assert_eq!(ids(&piece(&rig.core, "pages")["tree"]), ["p1", "p2", "p3"], "the order is the server's");

    rig.trouble("POST", "/api/v1/docs/list/l1/pages/p3/move", Trouble::Refused(403, "forbidden"));
    let answer = rig.ask(drop("p3", "p1", LibraryDrop::Inside)).await;
    assert_eq!((failed(&answer), &piece(&rig.core, "pages")["tree"][2]["parentId"]), (Some("forbidden"), &Value::Null));

    let gate = rig.hold("POST", "/api/v1/docs/list/l1/pages/p1/move");
    let moving = rig.start(drop("p1", "p3", LibraryDrop::After));
    gate.holds(1).await;
    assert_eq!(ids(&piece(&rig.core, "pages")["tree"]), ["p2", "p3", "p1"]);
    gate.open();
    moving.await.unwrap();

    rig.ask(drop("p1", "p2", LibraryDrop::Inside)).await;
    assert_eq!(rig.asked("POST", "/api/v1/docs/list/l1/pages/p1/move"), 1, "not inside itself");
}

/// Breakage it catches: a deleted page leaving its subpages in the tree or on
/// screen; a new title only in the page and not in the tree; a reading from
/// before a save put over it.
#[tokio::test]
async fn saving_and_deleting_a_page_reach_the_tree() {
    let rig = rig();
    rig.ask(LibraryAsk::EnterPages { owner: list("l1"), turn: 1 }).await;
    let gate = rig.hold("GET", "/api/v1/docs/list/l1/pages/p2");
    let reading = rig.start(open_page("l1", "p2", 2));
    gate.holds(1).await;
    rig.ask(save_page("p2", "newer", "text of p2")).await;
    gate.open();
    reading.await.unwrap();
    assert_eq!(piece(&rig.core, "pages")["view"]["page"]["body"], "newer");
    let title = LibraryAsk::SavePage { owner: list("l1"), page_id: "p2".into(), title: Some("Renamed".into()), body: None, base_hash: None };
    rig.ask(title).await;
    let pages = piece(&rig.core, "pages");
    assert_eq!((&pages["view"]["page"]["body"], &pages["view"]["page"]["title"], &pages["tree"][1]["title"]), (&json!("newer"), &json!("Renamed"), &json!("Renamed")));
    assert!(pages["view"]["crumbs"].is_array(), "the rest of what came stays");

    let answer = rig.ask(LibraryAsk::TrashPage { owner: list("l1"), page_id: "p1".into() }).await;
    let pages = piece(&rig.core, "pages");
    assert_eq!((answer.value, ids(&pages["tree"]), &pages["activePageId"], &pages["view"]), (json!(2), vec!["p3"], &Value::Null, &Value::Null));
}

/// Breakage it catches: a page not opened after creating it, or whoever went
/// to another one meanwhile brought back.
#[tokio::test]
async fn a_new_page_is_opened_unless_they_went_elsewhere() {
    let rig = rig();
    rig.ask(LibraryAsk::EnterPages { owner: list("l1"), turn: 1 }).await;
    let create = || LibraryAsk::CreatePage { owner: list("l1"), parent_id: Some("p1".into()), title: "New".into() };
    rig.ask(create()).await;
    let pages = piece(&rig.core, "pages");
    assert_eq!((&pages["activePageId"], &pages["view"]["page"]["parentId"]), (&json!("new"), &json!("p1")));

    let gate = rig.hold("POST", "/api/v1/docs/list/l1/pages");
    let creating = rig.start(create());
    gate.holds(1).await;
    rig.ask(open_page("l1", "p3", 2)).await;
    gate.open();
    creating.await.unwrap();
    assert_eq!(piece(&rig.core, "pages")["activePageId"], "p3");
}

// ─── What the repos hold ─────────────────────────────────────────────────────

/// Breakage it catches: the same list asked for by every branch that is
/// painted; a push that is not seen in the list, the open file or whoever
/// cites it; or one of another repo that asks for it all again.
#[tokio::test]
async fn repo_files_are_asked_for_once_and_again_when_their_repo_changes() {
    let rig = rig();
    const README: &str = "https://github.com/acme/web/blob/main/README.md";
    let find = |url: &str| LibraryAsk::FindRepoDoc { org_id: Some("o1".into()), url: url.into() };
    let load = || LibraryAsk::LoadRepoDocs { space_id: "s1".into(), force: false };
    let (one, two) = (rig.start(load()), rig.start(load()));
    one.await.unwrap();
    two.await.unwrap();
    assert_eq!(rig.ask(LibraryAsk::OpenRepoDoc { id: "r1".into(), turn: 1 }).await.value["body"], "before");
    rig.ask(find(README)).await;
    rig.ask(find(README)).await;
    assert_eq!(rig.ask(find("https://github.com/acme/web/blob/main/gone.md")).await.value, Value::Null);
    rig.ask(find("https://github.com/acme/web/blob/main/gone.md")).await;
    assert_eq!((rig.asked("GET", "/api/v1/repo-docs"), rig.asked("GET", "/api/v1/repo-docs/lookup")), (1, 2));

    rig.world().repo_body = "after".into();
    let pushed = |space_id: &str, repo_id: i64| {
        let data = json!({ "spaceId": space_id, "repoId": repo_id }).to_string();
        rig.core.stream().deliver(ServerEvent { event: "repo-docs:changed".into(), data });
    };
    pushed("s2", 8);
    pushed("s1", 7);
    let seen = || {
        let repo = piece(&rig.core, "repo");
        [repo["open"]["body"].clone(), repo["bySpace"]["s1"][0]["files"][0]["title"].clone(), repo["byUrl"][README]["body"].clone()]
    };
    let everywhere = async {
        while seen() != ["after", "after", "after"].map(|body| json!(body)) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), everywhere).await.unwrap_or_else(|_| panic!("still {:?}", seen()));
    assert_eq!((rig.asked("GET", "/api/v1/repo-docs"), rig.asked("GET", "/api/v1/repo-docs/r1")), (2, 2), "once per push of its repo");

    rig.ask(LibraryAsk::CloseRepoDoc { turn: 2 }).await;
    rig.ask(LibraryAsk::OpenRepoDoc { id: "r1".into(), turn: 1 }).await;
    assert_eq!(piece(&rig.core, "repo")["open"], Value::Null, "asked for before closing");
}

// ─── The answer ──────────────────────────────────────────────────────────────

/// Breakage it catches: whoever waits for an answer finding the state of
/// before it, or a state told earlier taken for the newer one.
#[tokio::test]
async fn an_answer_brings_the_state_it_left() {
    let rig = rig();
    let answer = rig.ask(open_page("l1", "p1", 1)).await;
    assert_eq!(answer.reached, Some(200));
    let states: Vec<Value> = answer.state.iter().map(|state| json!(state)).collect();
    assert_eq!((states.len(), &states[0]["part"], &states[0]["state"]["view"]["page"]["id"]), (1, &json!("pages"), &json!("p1")));
    let told: Vec<u64> = rig.heard.0.lock().unwrap().iter().map(|state| json!(state)).filter(|state| state["part"] == "pages").map(|state| state["state"]["revision"].as_u64().unwrap()).collect();
    assert!(told.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(states[0]["state"]["revision"].as_u64(), told.last().copied());

    let answer = rig.ask(open_page("l1", "p1", 2)).await;
    assert_eq!(answer.error, None);
    rig.trouble("GET", "/api/v1/docs/list/l1/pages/p3", Trouble::Refused(403, "forbidden"));
    let answer = rig.ask(open_page("l1", "p3", 3)).await;
    let error = answer.error.unwrap();
    assert_eq!((error.code.as_str(), error.status, error.message.contains("told: forbidden")), ("forbidden", 403, true));
}
