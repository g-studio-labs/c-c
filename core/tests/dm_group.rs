//! Private groups against a fake server that keeps one group. Each test says
//! the breakage it catches.

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cac_core::{Announcement, ApiError, CommsState, Config, Conversation, Core, Listener, Locale, NoticeTarget, ServerEvent, Session, Storage, ThreadLine};
use serde_json::{json, Value};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

#[path = "support/gated.rs"]
mod gated;
use gated::{Gate, GatedProxy};

#[derive(Default)]
struct MemoryStorage(Mutex<HashMap<String, String>>);

impl Storage for MemoryStorage {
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

impl MemoryStorage {
    fn holds(&self, text: &str) -> bool {
        self.0.lock().unwrap().values().any(|kept| kept.contains(text))
    }
}

#[derive(Default)]
struct Recorder {
    comms: Mutex<Vec<CommsState>>,
    notices: Mutex<Vec<Announcement>>,
    /// Looked at on every change of Communication, as a screen would.
    looks: Mutex<Option<Box<dyn Fn(&CommsState) + Send>>>,
}

impl Listener for Recorder {
    fn session_changed(&self, _session: Option<Session>) {}
    fn comms_changed(&self, state: CommsState) {
        if let Some(look) = self.looks.lock().unwrap().as_ref() {
            look(&state);
        }
        self.comms.lock().unwrap().push(state);
    }
    fn announce(&self, announcement: Announcement) {
        self.notices.lock().unwrap().push(announcement);
    }
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

fn refused(status: u16, code: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "success": false, "message": "raw", "error": code }))
}

/// What the server holds of the group `g1`. Ana (u1) looks.
struct Group {
    /// A server before the groups: their routes do not exist.
    old: bool,
    inside: bool,
    listed: bool,
    name: String,
    /// Ids, the owner first.
    members: Vec<String>,
    lines: Vec<Value>,
    unread: i64,
    last: (String, String),
    last_at: String,
    /// Answer this to the next change.
    refuse: Option<(u16, &'static str)>,
}

fn called(id: &str) -> &'static str {
    match id {
        "u1" => "Ana",
        "u2" => "Luis",
        "u3" => "Bea",
        _ => "Eva",
    }
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Group>>);

impl Group {
    fn info(&self) -> Value {
        let members: Vec<Value> = self
            .members
            .iter()
            .enumerate()
            .map(|(at, id)| json!({ "userId": id, "username": called(id).to_lowercase(), "name": called(id), "addedById": "u2", "joinedAt": "2026-10-15T14:00:00Z", "owner": at == 0 }))
            .collect();
        json!({ "conversationId": "g1", "orgId": "o1", "kind": "group", "name": self.name, "createdAt": "2026-10-15T14:00:00Z", "members": members })
    }

    fn list(&self, groups: bool) -> Value {
        let pair = json!({ "conversationId": "c1", "orgId": "o1", "userId": "u2", "username": "luis", "name": "Luis", "unread": 0, "lastMessageAt": "2026-10-15T13:00:00Z", "lastBody": "hola", "lastAuthorId": "u1" });
        if !groups || self.old || !self.inside || !self.listed {
            return json!([pair]);
        }
        let group = json!({
            "conversationId": "g1", "orgId": "o1", "userId": "", "username": "", "kind": "group", "name": self.name, "memberCount": self.members.len(), "unread": self.unread,
            "lastMessageAt": self.last_at, "lastBody": self.last.1, "lastAuthorId": self.last.0, "lastAuthorName": called(&self.last.0),
        });
        json!([group, pair])
    }
}

impl Respond for Fake {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut group = self.0.lock().unwrap();
        let route = request.url.path().trim_start_matches("/api/v1/dm").to_string();
        let verb = request.method.as_str();
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        if (verb, route.as_str()) == ("GET", "/") {
            return ok(group.list(request.url.query() == Some("groups=1")));
        }
        let change = (verb, route.as_str()) == ("POST", "/groups") || route.ends_with("/leave") || route.contains("/members") || verb == "PATCH" && route == "/g1";
        if group.old && change {
            return ResponseTemplate::new(404).set_body_string("404 page not found");
        }
        if !route.starts_with("/g1") && route != "/groups" {
            return if route.starts_with("/c1") { ok(json!([])) } else { refused(404, "not-found") };
        }
        if route != "/groups" && !group.inside {
            return refused(404, "not-found");
        }
        if verb != "GET" && change {
            if let Some((status, code)) = group.refuse.take() {
                return refused(status, code);
            }
        }
        match (verb, route.as_str()) {
            ("POST", "/groups") => {
                group.inside = true;
                group.listed = true;
                group.name = body["name"].as_str().unwrap().into();
                group.members = std::iter::once("u1".to_string()).chain(body["userIds"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_string())).collect();
                ok(group.info())
            }
            ("PATCH", "/g1") => {
                group.name = body["name"].as_str().unwrap().into();
                ok(group.info())
            }
            ("GET", "/g1/members") => ok(group.info()),
            ("POST", "/g1/members") => {
                group.members.extend(body["userIds"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_string()));
                ok(group.info())
            }
            ("POST", "/g1/leave") => {
                group.inside = false;
                ResponseTemplate::new(200).set_body_json(json!({ "success": true }))
            }
            ("DELETE", route) if route.starts_with("/g1/members/") => {
                let gone = route.trim_start_matches("/g1/members/").to_string();
                group.members.retain(|id| *id != gone);
                ok(group.info())
            }
            ("GET", "/g1/messages") => {
                let asked = request.url.query_pairs().any(|(key, value)| key == "groups" && value == "1");
                ok(group.lines.iter().filter(|line| asked || line["kind"].is_null()).cloned().collect())
            }
            ("GET", route) if route.starts_with("/g1/attachments/") => refused(404, "not-found"),
            _ => ok(json!({})),
        }
    }
}

struct Rig {
    server: MockServer,
    proxy: GatedProxy,
    core: Core,
    recorder: Arc<Recorder>,
    storage: Arc<MemoryStorage>,
    group: Fake,
}

fn line(id: &str, author: &str, body: &str, second: u32) -> Value {
    let at = format!("2026-10-15T15:00:{second:02}Z");
    json!({ "id": id, "conversationId": "g1", "authorUserId": author, "authorName": called(author), "body": body, "createdAt": at, "updatedAt": at, "reactions": [] })
}

fn system(id: &str, author: &str, second: u32, event: Value) -> Value {
    let mut line = line(id, author, "", second);
    line["kind"] = json!("system");
    line["event"] = event;
    line
}

/// In the organization `o1`, with the general room, one pair and `g1`.
async fn rig() -> Rig {
    rig_with(|_| {}).await
}

async fn rig_with(change: impl FnOnce(&mut Group)) -> Rig {
    let server = MockServer::start().await;
    let mut group = Group {
        old: false,
        inside: true,
        listed: true,
        name: "Plan".into(),
        members: vec!["u2".into(), "u1".into(), "u3".into()],
        lines: vec![
            system("s0", "u2", 1, json!({ "action": "created", "people": [{ "id": "u1", "name": "Ana" }, { "id": "u3", "name": "Bea" }], "name": "Plan" })),
            line("m1", "u1", "¿vamos?", 2),
            line("m2", "u3", "sí", 3),
            system("s1", "u2", 4, json!({ "action": "added", "people": [{ "id": "u1", "name": "Ana" }] })),
            line("m3", "u2", "**yo** llevo", 5),
        ],
        unread: 2,
        last: ("u2".into(), "**yo** llevo".into()),
        last_at: "2026-10-15T15:00:05Z".into(),
        refuse: None,
    };
    change(&mut group);
    let group = Fake(Arc::new(Mutex::new(group)));
    Mock::given(path_regex("^/api/v1/dm/.*")).respond_with(group.clone()).mount(&server).await;
    let get = |route: &str, data: Value| Mock::given(method("GET")).and(path(route.to_string())).respond_with(ok(data));
    get("/api/v1/organizations/", json!([{ "id": "o1", "name": "Org", "slug": "o1", "role": "member", "memberCount": 4, "createdAt": "2026-06-09T12:00:00Z" }])).mount(&server).await;
    get("/api/v1/task-spaces/", json!([{ "id": "gen", "orgId": "o1", "name": "General", "color": "#888", "kind": "general", "folders": [], "lists": [], "people": [] }])).mount(&server).await;
    get("/api/v1/task-spaces/gen/chat", json!([])).mount(&server).await;
    get("/api/v1/chat/latest", json!([])).mount(&server).await;
    get("/api/v1/chat/unread", json!([])).mount(&server).await;
    get("/api/v1/chat/following", json!([])).mount(&server).await;
    let people: Vec<Value> = ["u1", "u2", "u3", "u4"].iter().map(|id| json!({ "id": id, "username": called(id).to_lowercase(), "name": called(id) })).collect();
    get("/api/v1/users/search", json!(people)).mount(&server).await;

    let recorder = Arc::new(Recorder::default());
    let storage = Arc::new(MemoryStorage::default());
    let proxy = GatedProxy::start(server.uri());
    let mut config = Config::new(proxy.uri());
    config.stream_backoff = Duration::from_millis(40);
    let core = Core::new(config, storage.clone(), recorder.clone()).unwrap();
    core.sign_in(serde_json::from_value(json!({ "id": "u1", "username": "ana", "name": "Ana" })).unwrap(), "access".into(), "refresh".into()).unwrap();
    Rig { server, proxy, core, recorder, storage, group }
}

fn g1() -> Conversation {
    Conversation::Direct { conversation_id: "g1".into() }
}

impl Rig {
    async fn open_group(&self) {
        self.core.open_workspace().await;
        self.core.comms().enter();
        assert!(self.core.comms().select(g1()));
        self.core.chat().follow().await;
    }

    fn change(&self, change: impl FnOnce(&mut Group)) {
        change(&mut self.group.0.lock().unwrap());
    }

    fn lines(&self, locale: Locale) -> Vec<ThreadLine> {
        cac_core::thread_lines(&self.core.chat().state(), Some("u1"), locale, &chrono::Utc::now())
    }

    async fn requests(&self, verb: &str, route: &str) -> Vec<Value> {
        let all = self.server.received_requests().await.unwrap();
        all.iter().filter(|one| one.method.as_str() == verb && one.url.path() == route).map(|one| serde_json::from_slice(&one.body).unwrap_or_default()).collect()
    }

    /// Delivers those events once the gate is opened.
    async fn events(&self, frames: &str) -> Gate {
        let said = Gate::default();
        Mock::given(method("GET"))
            .and(path("/api/v1/events"))
            .respond_with(said.hold(ResponseTemplate::new(200).set_body_raw(frames.as_bytes().to_vec(), "text/event-stream")))
            .up_to_n_times(1)
            .mount(&self.server)
            .await;
        said
    }

    /// The group closed, without an error and without anything else in front.
    fn assert_closed(&self, phrase: Option<&str>) {
        let state = self.core.comms().state();
        assert_eq!(state.closed_group.as_ref().map(|closed| closed.phrase(Locale::Es)), Some(phrase.map(String::from)));
        assert_eq!(state.selected, None, "something else took its place by itself");
        assert!(!state.directs.iter().any(|direct| direct.conversation_id == "g1"));
        let thread = self.core.chat().state();
        assert!(!thread.failed && thread.messages.is_empty() && thread.conversation.is_none());
    }
}

fn code(result: Result<impl Sized, ApiError>) -> String {
    match result {
        Err(ApiError::Server { code, .. }) => code,
        Err(other) => format!("{other:?}"),
        Ok(_) => "ok".into(),
    }
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..300 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("did not happen: {what}");
}

/// Breakages it catches: a list asked without `groups=1`; a group row without
/// who spoke, with the ticks or the presence of a pair, or without how many
/// they are; a badge that is not counted; not offering to create one.
#[tokio::test]
async fn a_group_is_listed_among_the_directs() {
    let rig = rig().await;
    rig.core.open_workspace().await;
    let panel = rig.core.comms().panel("", Locale::Es, &chrono::Utc::now());
    let rows = &panel.directs.rows;
    assert_eq!(rows.iter().map(|row| (row.name.as_str(), row.members)).collect::<Vec<_>>(), [("Plan", Some(3)), ("Luis", None)]);
    assert_eq!((rows[0].preview.as_deref(), rows[0].badge.as_deref()), (Some("Luis: yo llevo"), Some("2")));
    assert_eq!((rows[0].present, rows[0].ticks, rows[0].seen_title.as_str()), (None, None, ""));
    assert_eq!((rows[1].present, rows[1].ticks), (Some(false), Some(false)));
    assert_eq!(rig.core.counters().state().comms, Some(2));
    assert!(panel.offers_new_group);

    rig.change(|group| group.last = ("u1".into(), "voy".into()));
    rig.core.counters().refresh().await;
    let mine = rig.core.comms().panel("", Locale::Es, &chrono::Utc::now()).directs.rows.remove(0);
    assert_eq!((mine.preview.as_deref(), mine.ticks), (Some("Tú: voy"), None));

    rig.core.comms().enter();
    assert!(rig.core.comms().select(g1()));
    let title = cac_core::conversation_title(&rig.core.comms().state(), chrono::Utc::now(), Locale::Es).unwrap();
    assert_eq!((title.title.as_str(), title.direct, title.members.as_deref()), ("Plan", false, Some("3 miembros")));
    rig.core.stream().stop();
}

/// Breakages it catches: offering to create a group where the route does not
/// exist; not offering it to somebody who still has none.
#[tokio::test]
async fn creating_is_offered_only_by_a_server_that_knows_the_groups() {
    let offered = |rig: &Rig| rig.core.comms().panel("", Locale::Es, &chrono::Utc::now()).offers_new_group;
    let old = rig_with(|group| group.old = true).await;
    old.core.open_workspace().await;
    assert_eq!(old.core.comms().state().directs.len(), 1);
    assert!(!offered(&old));
    old.change(|group| {
        group.old = false;
        group.inside = false;
    });
    old.core.comms().load().await;
    assert!(offered(&old), "the server was updated, and it was not asked again");
    old.core.stream().stop();
}

/// Breakages it catches: a system line signed or empty; counting it as unread,
/// which moves the mark one line up; the ticks of a pair in a group; a line
/// of cac offered to be edited; the phrase of a pair on withdrawing.
#[tokio::test]
async fn a_group_is_read_as_a_direct_with_the_lines_of_cac() {
    let rig = rig().await;
    rig.open_group().await;
    let lines = rig.lines(Locale::Es);
    assert_eq!(
        lines.iter().map(|line| line.event_text.as_deref()).collect::<Vec<_>>(),
        [Some("Luis creó el grupo «Plan»"), None, None, Some("Luis te agregó"), None]
    );
    assert_eq!(rig.lines(Locale::En)[3].event_text.as_deref(), Some("Luis added you"));
    assert!(lines[3].system && !lines[3].can_edit);
    assert!(lines[1].mine && lines[1].can_edit && lines[1].ticks.is_none());
    assert_eq!(lines.iter().filter(|line| line.new_from).map(|line| line.id.as_str()).collect::<Vec<_>>(), ["m2"]);
    assert_eq!(rig.requests("POST", "/api/v1/dm/g1/read").await.len(), 1);
    assert_eq!(rig.core.chat().withdraw_question(&g1(), Locale::Es).body, "Deja de salir en el grupo para todo el mundo.");

    rig.core.chat().send(g1(), "voy".into(), Some("m2".into())).await.unwrap();
    assert_eq!(rig.requests("POST", "/api/v1/dm/g1/messages").await, [json!({ "body": "voy", "replyToId": "m2" })]);
    rig.core.stream().stop();
}

/// Breakages it catches: «could not be read» on a group one was taken out of;
/// another conversation opened, and marked read, in its place; the phrase
/// staying after choosing something else.
#[tokio::test]
async fn being_taken_out_closes_the_group_with_a_phrase() {
    let rig = rig().await;
    rig.open_group().await;
    rig.change(|group| group.inside = false);
    rig.core.chat().refresh().await;
    rig.assert_closed(Some("Ya no estás en este grupo."));
    rig.core.chat().follow().await;
    assert!(rig.requests("POST", "/api/v1/task-spaces/gen/chat/read").await.is_empty());

    assert!(rig.core.comms().select(Conversation::Direct { conversation_id: "c1".into() }));
    assert_eq!(rig.core.comms().state().closed_group, None);
    rig.core.stream().stop();
}

/// The same found out by opening it, by the list and by writing.
///
/// Breakages it catches: each of those ways left without the phrase; writing
/// that answers «that does not exist»; the 404 of a message taken as being out.
#[tokio::test]
async fn every_way_of_finding_out_closes_it() {
    let opening = rig().await;
    opening.core.open_workspace().await;
    opening.core.comms().enter();
    assert!(opening.core.comms().select(g1()));
    opening.change(|group| group.inside = false);
    opening.core.chat().follow().await;
    opening.assert_closed(Some("Ya no estás en este grupo."));
    opening.core.stream().stop();

    let listing = rig().await;
    listing.open_group().await;
    listing.change(|group| group.inside = false);
    listing.core.counters().refresh().await;
    listing.assert_closed(Some("Ya no estás en este grupo."));
    listing.core.stream().stop();

    let writing = rig().await;
    writing.open_group().await;
    Mock::given(method("PATCH")).and(path("/api/v1/dm/g1/messages/m1")).respond_with(refused(404, "not-found")).with_priority(1).mount(&writing.server).await;
    assert_eq!(code(writing.core.chat().edit(g1(), "m1".into(), "otra".into()).await), "not-found");
    assert_eq!(writing.core.comms().state().selected, Some(g1()), "a message that is gone closed the group");
    writing.change(|group| group.inside = false);
    assert_eq!(code(writing.core.chat().send(g1(), "hola".into(), None).await), "not-in-group");
    writing.assert_closed(Some("Ya no estás en este grupo."));
    writing.core.stream().stop();
}

/// A list asked for before the group existed arrives after it.
///
/// Breakage it catches: a group just created closed by that list.
#[tokio::test]
async fn a_late_list_does_not_close_a_group_one_is_in() {
    let rig = rig().await;
    rig.open_group().await;
    rig.change(|group| group.listed = false);
    rig.core.counters().refresh().await;
    let state = rig.core.comms().state();
    assert_eq!((state.selected, state.closed_group), (Some(g1()), None));
    rig.core.stream().stop();
}

/// Breakages it catches: asking for what the server refuses; a group created
/// and not put in front; a name with its spaces.
#[tokio::test]
async fn a_group_is_created_and_put_in_front() {
    let rig = rig_with(|group| group.inside = false).await;
    rig.core.open_workspace().await;
    let comms = rig.core.comms();
    assert_eq!(code(comms.create_group("  ", vec!["u2".into()]).await), "group-needs-a-name");
    assert_eq!(code(comms.create_group("Viaje", vec![]).await), "group-needs-people");
    assert!(rig.requests("POST", "/api/v1/dm/groups").await.is_empty());

    assert_eq!(comms.create_group(" Viaje ", vec!["u2".into(), "u3".into()]).await.unwrap(), "g1");
    assert_eq!(rig.requests("POST", "/api/v1/dm/groups").await, [json!({ "orgId": "o1", "name": "Viaje", "userIds": ["u2", "u3"] })]);
    let state = comms.state();
    assert_eq!((state.selected, state.directs[0].shown_name()), (Some(g1()), "Viaje"));
    assert_eq!(comms.group_sheet("g1", Locale::Es).unwrap().members.len(), 3);

    rig.change(|group| group.refuse = Some((403, "not-colleagues")));
    assert_eq!(code(comms.create_group("Otro", vec!["u9".into()]).await), "group-not-colleagues");
    rig.core.stream().stop();
}

/// Breakages it catches: offering to add somebody who is in; a change that
/// does not reach the list, the members or the conversation; a refusal that
/// leaves on screen what is not true.
#[tokio::test]
async fn a_group_is_renamed_and_people_come_and_go() {
    let rig = rig_with(|group| group.members = vec!["u1".into(), "u2".into()]).await;
    rig.open_group().await;
    let comms = rig.core.comms();
    comms.load_people().await;
    comms.load_group("g1").await.unwrap();
    assert_eq!(comms.group_candidates("g1", "").into_iter().map(|person| person.id).collect::<Vec<_>>(), ["u3", "u4"]);
    assert_eq!(comms.group_candidates("g1", "ev").len(), 1);

    let reads = rig.requests("GET", "/api/v1/dm/g1/messages").await.len();
    comms.add_to_group("g1", vec!["u3".into()]).await.unwrap();
    assert_eq!(rig.requests("POST", "/api/v1/dm/g1/members").await, [json!({ "userIds": ["u3"] })]);
    assert_eq!(comms.state().directs[0].member_count, 3);
    assert_eq!(comms.state().group.unwrap().members.len(), 3);
    assert_eq!(rig.requests("GET", "/api/v1/dm/g1/messages").await.len(), reads + 1, "the line of cac is not read");

    comms.rename_group("g1", "Viaje ").await.unwrap();
    assert_eq!(rig.requests("PATCH", "/api/v1/dm/g1").await, [json!({ "name": "Viaje" })]);
    assert_eq!(comms.state().directs[0].shown_name(), "Viaje");

    assert_eq!(comms.remove_from_group_question("g1", "u3", Locale::Es).title, "¿Quitar a Bea de «Viaje»?");
    comms.remove_from_group("g1", "u3").await.unwrap();
    assert_eq!(rig.requests("DELETE", "/api/v1/dm/g1/members/u3").await.len(), 1);
    assert_eq!(comms.group_sheet("g1", Locale::Es).unwrap().count_label, "2 miembros");

    rig.change(|group| {
        group.refuse = Some((403, "not-the-group-owner"));
        group.members = vec!["u2".into(), "u1".into()];
    });
    assert_eq!(code(comms.remove_from_group("g1", "u2").await), "not-the-group-owner");
    assert!(!comms.group_sheet("g1", Locale::Es).unwrap().owned, "it still offers to remove");
    rig.core.stream().stop();
}

/// Breakages it catches: «you are no longer in it» to somebody who chose to
/// leave from here; taking oneself out by the route that answers with a group; not
/// warning the owner; a failure to leave that closes the group anyway.
#[tokio::test]
async fn leaving_closes_it_without_a_phrase() {
    let rig = rig_with(|group| group.members = vec!["u1".into(), "u2".into()]).await;
    rig.open_group().await;
    let comms = rig.core.comms();
    comms.load_group("g1").await.unwrap();
    let question = comms.leave_group_question("g1", Locale::Es);
    assert_eq!((question.title.as_str(), question.warning.is_some()), ("¿Salir de «Plan»?", true));

    rig.change(|group| group.refuse = Some((403, "group-in-person")));
    assert_eq!(code(comms.leave_group("g1").await), "group-in-person");
    assert_eq!(comms.state().selected, Some(g1()));

    comms.remove_from_group("g1", "u1").await.unwrap();
    assert_eq!(rig.requests("POST", "/api/v1/dm/g1/leave").await.len(), 2);
    rig.assert_closed(None);
    rig.core.stream().stop();
}

/// Breakages it catches: each event of a group that moves nothing: the list,
/// the conversation, who is in it; a notice without the name of the group, or
/// none because somebody else wrote right after.
#[tokio::test]
async fn the_events_of_a_group_move_what_they_touch() {
    let rig = rig().await;
    let said = rig
        .events(concat!(
            "event: dm-group:read\ndata: {\"conversationId\":\"g1\",\"userId\":\"u3\",\"at\":\"2026-10-15T15:00:09Z\"}\n\n",
            "event: dm-group:message\ndata: {\"conversationId\":\"g1\",\"messageId\":\"m4\",\"actorId\":\"u2\",\"authorName\":\"Luis\",\"edited\":false,\"agentName\":\"\",\"groupName\":\"Plan\"}\n\n",
        ))
        .await;
    rig.core.open_workspace().await;
    rig.core.comms().load_group("g1").await.unwrap();
    rig.change(|group| {
        group.last = ("u3".into(), "y yo".into());
        group.last_at = "2026-10-15T15:00:08Z".into();
        group.unread = 4;
    });
    said.open();
    until("the row moves", || rig.core.comms().state().directs[0].unread == 4).await;
    until("it is told", || !rig.recorder.notices.lock().unwrap().is_empty()).await;
    let notice = rig.recorder.notices.lock().unwrap()[0].clone();
    assert_eq!((notice.title(Locale::Es).as_str(), notice.body(Locale::Es).as_str(), notice.target.org_id.as_deref()), ("Luis en Plan", "", Some("o1")));
    assert!(rig.core.comms().select(g1()));
    let read_at = rig.core.comms().state().group.unwrap().members[2].last_read_at.clone();
    assert_eq!(read_at.as_deref(), Some("2026-10-15T15:00:09Z"));
    rig.core.stream().stop();
}

/// Breakage it catches: the row of a group that is not open keeping the name
/// and the count it had.
#[tokio::test]
async fn a_change_in_a_group_that_is_not_open_reaches_its_row() {
    let rig = rig().await;
    let said = rig.events("event: dm-group:changed\ndata: {\"conversationId\":\"g1\",\"messageId\":\"s2\",\"actorId\":\"u2\",\"action\":\"renamed\",\"groupName\":\"Viaje\"}\n\n").await;
    rig.core.open_workspace().await;
    rig.change(|group| group.name = "Viaje".into());
    said.open();
    until("the row is renamed", || rig.core.comms().state().directs[0].shown_name() == "Viaje").await;
    rig.core.stream().stop();
}

/// Taken out, or having left from another device.
///
/// Breakages it catches: the conversation staying on screen; the bell keeping
/// its count, when the server already took the group out of it.
#[tokio::test]
async fn whoever_is_taken_out_is_told_at_once() {
    let rig = rig().await;
    let said = rig.events("event: dm-group:removed\ndata: {\"conversationId\":\"g1\"}\n\n").await;
    rig.open_group().await;
    // Nothing else has answered yet: only the event can tell.
    Mock::given(method("GET")).and(path("/api/v1/dm/")).respond_with(Gate::default().hold(ok(json!([])))).with_priority(1).mount(&rig.server).await;
    let bell = rig.requests("GET", "/api/v1/notifications/").await.len();
    said.open();
    until("it closes", || rig.core.comms().state().closed_group.is_some()).await;
    rig.assert_closed(Some("Ya no estás en este grupo."));
    for _ in 0..300 {
        if rig.requests("GET", "/api/v1/notifications/").await.len() > bell {
            rig.core.stream().stop();
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the bell was not counted again");
}

/// Breakages it catches: «that does not exist» for a file from before one
/// joined; the same phrase in a pair, where it is gone.
#[tokio::test]
async fn a_file_from_before_one_joined_is_not_available() {
    let rig = rig().await;
    rig.core.open_workspace().await;
    let path = "/api/v1/dm/g1/attachments/a1/raw";
    assert_eq!(code(rig.core.chat().picture(path).await), "attachment-unavailable");
    let target = std::env::temp_dir().join(format!("cac-dm-group-{}", std::process::id()));
    assert_eq!(code(rig.core.chat().save_file(path, &target).await), "attachment-unavailable");
    Mock::given(method("GET")).and(path_regex("^/api/v1/dm/c1/attachments/")).respond_with(refused(404, "not-found")).with_priority(1).mount(&rig.server).await;
    assert_ne!(code(rig.core.chat().picture("/api/v1/dm/c1/attachments/a1/raw").await), "attachment-unavailable");
    rig.core.stream().stop();
}

/// Breakages it catches: a reaction or a change of the group that is not seen
/// until the next message.
#[tokio::test]
async fn a_reaction_and_a_change_are_seen_on_their_own() {
    for (event, data) in [("dm-group:reaction", json!({ "conversationId": "g1", "messageId": "m1", "actorId": "u2" })), ("dm-group:changed", json!({ "conversationId": "g1", "messageId": "s2", "actorId": "u2", "action": "added", "groupName": "Plan" }))] {
        let rig = rig().await;
        let said = rig.events(&format!("event: {event}\ndata: {data}\n\n")).await;
        rig.open_group().await;
        rig.core.comms().load_group("g1").await.unwrap();
        rig.change(|group| {
            group.members.push("u4".into());
            group.lines.push(line("m9", "u3", "nuevo", 9));
        });
        said.open();
        until(event, || rig.core.chat().state().messages.iter().any(|message| message.id == "m9")).await;
        if event == "dm-group:changed" {
            until("the members are read again", || rig.core.comms().state().group.is_some_and(|group| group.members.len() == 4)).await;
            until("the list says how many", || rig.core.comms().state().directs[0].member_count == 4).await;
        }
        rig.core.stream().stop();
    }
}

// ── Nothing of a group stays ────────────────────────────────────────────

fn ids(rig: &Rig) -> Vec<String> {
    rig.core.chat().state().messages.iter().map(|message| message.id.clone()).collect()
}

fn listed(rig: &Rig) -> bool {
    rig.core.comms().state().directs.iter().any(|direct| direct.conversation_id == "g1")
}

fn unlocated(status: u16) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "success": false, "message": "raw" }))
}

impl Rig {
    /// Answers that from now on; one that is [`Self::held`] goes first.
    async fn instead(&self, verb: &str, route: &str, answer: ResponseTemplate) {
        Mock::given(method(verb)).and(path(route.to_string())).respond_with(answer).with_priority(3).mount(&self.server).await;
    }

    /// The next answer there, held until the gate is opened.
    async fn held(&self, verb: &str, route: &str, answer: ResponseTemplate) -> Gate {
        let gate = Gate::default();
        Mock::given(method(verb)).and(path(route.to_string())).respond_with(gate.hold(answer)).up_to_n_times(1).with_priority(1).mount(&self.server).await;
        gate
    }

    fn now_listed(&self) -> ResponseTemplate {
        ok(self.group.0.lock().unwrap().list(true))
    }
}

/// Taken out and added again.
///
/// Breakages it catches: the messages from before, which one may not read any
/// more, above the new ones; the message a notice pointed at still pending; the
/// place kept on disk; a 404 of a message still taken as being out.
#[tokio::test]
async fn coming_back_to_a_group_starts_from_nothing() {
    let rig = rig().await;
    rig.open_group().await;
    assert!(rig.core.notices().open(NoticeTarget { conversation: g1(), org_id: Some("o1".into()), message_id: Some("m1".into()) }).await);
    assert!(rig.core.notices().pending_focus(&g1()).is_some());
    assert_eq!(ids(&rig).len(), 5);

    rig.change(|group| group.inside = false);
    rig.core.chat().refresh().await;
    rig.assert_closed(Some("Ya no estás en este grupo."));
    assert!(!rig.storage.holds(r#""g1""#), "something of the group stays on disk");

    rig.change(|group| {
        group.inside = true;
        group.lines = vec![system("s9", "u2", 20, json!({ "action": "added", "people": [{ "id": "u1", "name": "Ana" }] })), line("m9", "u2", "hola otra vez", 21)];
    });
    rig.core.counters().refresh().await;
    assert!(rig.core.comms().select(g1()));
    rig.core.chat().follow().await;
    assert_eq!(ids(&rig), ["s9", "m9"]);
    assert_eq!(rig.core.notices().pending_focus(&g1()), None);
    rig.instead("PATCH", "/api/v1/dm/g1/messages/m9", refused(404, "not-found")).await;
    assert_eq!(code(rig.core.chat().edit(g1(), "m9".into(), "otra".into()).await), "not-found");
    rig.core.stream().stop();
}

/// Breakages it catches: a list asked for before leaving and delivered after
/// putting the group back with its unread; the same with who is in it.
#[tokio::test]
async fn what_was_asked_before_leaving_does_not_bring_the_group_back() {
    let rig = rig().await;
    rig.open_group().await;
    let list = rig.held("GET", "/api/v1/dm/", rig.now_listed()).await;
    let info = ok(rig.group.0.lock().unwrap().info());
    let members = rig.held("GET", "/api/v1/dm/g1/members", info).await;
    let core = rig.core.clone();
    let listing = tokio::spawn(async move { core.counters().refresh().await });
    let core = rig.core.clone();
    let loading = tokio::spawn(async move { core.comms().load_group("g1").await });
    until("both are on their way", || list.held() == 1 && members.held() == 1).await;

    rig.core.comms().leave_group("g1").await.unwrap();
    list.open();
    members.open();
    listing.await.unwrap();
    assert_eq!(code(loading.await.unwrap()), "not-in-group");
    rig.assert_closed(None);
    assert_eq!(rig.core.counters().state().comms, Some(0));
    assert_eq!(rig.core.comms().group_sheet("g1", Locale::Es), None);
    rig.core.stream().stop();
}

/// Breakage it catches: any 404 taken as being out. A server from before the
/// groups, or a proxy, answers one without `not-found`.
#[tokio::test]
async fn a_404_that_does_not_say_what_is_missing_closes_nothing() {
    let rig = rig().await;
    rig.open_group().await;
    rig.instead("GET", "/api/v1/dm/g1/members", unlocated(404)).await;
    rig.instead("GET", "/api/v1/dm/g1/messages", unlocated(404)).await;
    rig.change(|group| group.listed = false);
    rig.core.chat().refresh().await;
    rig.core.counters().refresh().await;
    assert!(rig.core.comms().load_group("g1").await.is_err());
    let state = rig.core.comms().state();
    assert_eq!((state.selected, state.closed_group), (Some(g1()), None));
    assert!(listed(&rig));
    rig.core.stream().stop();
}

/// Breakage it catches: a pair closed like a group, with «you are no longer in
/// this group», by a 404 of its messages.
#[tokio::test]
async fn a_pair_is_never_closed_like_a_group() {
    let rig = rig().await;
    rig.core.open_workspace().await;
    rig.core.comms().enter();
    let pair = Conversation::Direct { conversation_id: "c1".into() };
    assert!(rig.core.comms().select(pair.clone()));
    rig.core.chat().follow().await;
    rig.instead("GET", "/api/v1/dm/c1/messages", refused(404, "not-found")).await;
    rig.instead("POST", "/api/v1/dm/c1/messages", refused(404, "not-found")).await;
    rig.instead("GET", "/api/v1/dm/c1/members", refused(404, "not-found")).await;
    rig.core.chat().refresh().await;
    assert_eq!(code(rig.core.chat().send(pair.clone(), "hola".into(), None).await), "not-found");
    let state = rig.core.comms().state();
    assert_eq!((state.selected, state.closed_group), (Some(pair), None));
    assert!(state.directs.iter().any(|direct| direct.conversation_id == "c1"));
    rig.core.stream().stop();
}

/// Taken out while looking at another organization, found out there or on
/// coming back.
///
/// Breakages it catches: the phrase told in the other organization; coming back
/// to the general room, which is marked read, without a word, either once the
/// list says it or while it is on its way.
#[tokio::test]
async fn taken_out_while_in_another_organization_is_told_on_coming_back() {
    for found_out_there in [true, false] {
        let rig = rig().await;
        let org = |id: &str| json!({ "id": id, "name": id, "slug": id, "role": "member", "memberCount": 4, "createdAt": "2026-06-09T12:00:00Z" });
        rig.instead("GET", "/api/v1/organizations/", ok(json!([org("o1"), org("o2")]))).await;
        rig.open_group().await;
        assert!(rig.core.switch_org("o2").await);
        rig.change(|group| group.inside = false);
        if found_out_there {
            rig.core.counters().refresh().await;
        }
        assert_eq!(rig.core.comms().state().closed_group, None, "told in another organization");

        let list = rig.held("GET", "/api/v1/dm/", rig.now_listed()).await;
        let core = rig.core.clone();
        let back = tokio::spawn(async move { core.switch_org("o1").await });
        until("the list is asked for", || list.held() == 1).await;
        assert_eq!(rig.core.comms().state().selected, None, "something else took its place");
        rig.core.chat().follow().await;
        list.open();
        assert!(back.await.unwrap());
        rig.core.chat().follow().await;
        rig.assert_closed(Some("Ya no estás en este grupo."));
        assert!(rig.requests("POST", "/api/v1/task-spaces/gen/chat/read").await.is_empty());
        rig.core.stream().stop();
    }
}

/// Breakages it catches: «that does not exist» for a message, or a new name,
/// that was on its way when the group was closed.
#[tokio::test]
async fn what_was_on_its_way_when_it_closed_is_told_as_being_out() {
    let rig = rig().await;
    rig.open_group().await;
    let sent = rig.held("POST", "/api/v1/dm/g1/messages", refused(404, "not-found")).await;
    let named = rig.held("PATCH", "/api/v1/dm/g1", refused(404, "not-found")).await;
    let core = rig.core.clone();
    let sending = tokio::spawn(async move { core.chat().send(g1(), "hola".into(), None).await });
    let core = rig.core.clone();
    let naming = tokio::spawn(async move { core.comms().rename_group("g1", "Viaje").await });
    until("both are on their way", || sent.held() == 1 && named.held() == 1).await;
    rig.change(|group| group.inside = false);
    rig.core.chat().refresh().await;
    rig.assert_closed(Some("Ya no estás en este grupo."));
    sent.open();
    named.open();
    assert_eq!(code(sending.await.unwrap()), "not-in-group");
    assert_eq!(code(naming.await.unwrap()), "not-in-group");
    rig.core.stream().stop();
}

/// Who is in a group arrives when somebody else is already in.
///
/// Breakages it catches: the groups, or who is in them, kept for the next
/// person, after signing out or without it; those that arrive late too, or a
/// late list emptying the one of whoever is in now.
#[tokio::test]
async fn nothing_of_a_group_is_left_for_the_next_person() {
    for signing_out in [true, false] {
        let rig = rig().await;
        rig.open_group().await;
        rig.core.comms().load_group("g1").await.unwrap();
        let info = ok(rig.group.0.lock().unwrap().info());
        let members = rig.held("GET", "/api/v1/dm/g1/members", info).await;
        let list = rig.held("GET", "/api/v1/dm/", rig.now_listed()).await;
        let core = rig.core.clone();
        let loading = tokio::spawn(async move { core.comms().load_group("g1").await });
        let core = rig.core.clone();
        let listing = tokio::spawn(async move { core.counters().refresh().await });
        until("both are on their way", || members.held() == 1 && list.held() == 1).await;
        if signing_out {
            rig.core.logout().await;
        }
        rig.core.sign_in(serde_json::from_value(json!({ "id": "u4", "username": "eva", "name": "Eva" })).unwrap(), "access-4".into(), "refresh-4".into()).unwrap();
        assert_eq!(rig.core.comms().group_sheet("g1", Locale::Es), None);
        assert!(!listed(&rig), "signing out: {signing_out}");
        rig.core.open_workspace().await;
        assert!(listed(&rig), "Eva is in it too");
        members.open();
        list.open();
        let _ = loading.await;
        let _ = listing.await;
        assert_eq!(rig.core.comms().group_sheet("g1", Locale::Es), None, "signing out: {signing_out}");
        assert!(listed(&rig), "signing out: {signing_out}");
        rig.core.stream().stop();
    }
}

fn feed() -> Value {
    let row = |id: &str, link: &str, title: &str| json!({ "id": id, "orgId": "o1", "kind": "dm:message", "title": title, "body": "", "link": link, "createdAt": "2026-10-15T15:00:05Z" });
    json!({
        "items": [row("n1", "/dm?c=g1", "Luis en Plan"), row("n2", "/dm?c=c1", "Luis")],
        "unread": 4,
        "groups": [{ "key": "dm:g1", "label": "Plan", "total": 3, "unread": 3 }, { "key": "dm:c1", "label": "Luis", "total": 1, "unread": 1 }],
    })
}

/// Breakages it catches: «Luis en Plan» staying in an open tray, or in its
/// count, after being taken out; the tray not asked for again; a tray asked
/// for before leaving bringing it back.
#[tokio::test]
async fn a_closed_group_leaves_the_tray() {
    let rig = rig().await;
    let said = rig.events("event: dm-group:removed\ndata: {\"conversationId\":\"g1\"}\n\n").await;
    rig.instead("GET", "/api/v1/notifications/", ok(feed())).await;
    rig.open_group().await;
    rig.core.inbox().load().await;
    assert_eq!(rig.core.inbox().state().feed.items.len(), 2);

    let late = rig.held_first("/api/v1/notifications/", ok(feed())).await;
    let core = rig.core.clone();
    let loading = tokio::spawn(async move { core.inbox().load().await });
    until("the tray is asked for", || late.held() == 1).await;
    let trays = rig.trays().await;
    rig.held_always("/api/v1/notifications/", ok(feed())).await;
    said.open();
    let kept = || {
        let feed = rig.core.inbox().state().feed;
        (feed.items.iter().map(|item| item.id.clone()).collect::<Vec<_>>(), feed.unread, feed.groups.len())
    };
    until("it leaves the tray", || kept() == (vec!["n2".to_string()], 1, 1)).await;
    late.open();
    loading.await.unwrap();
    assert_eq!(kept(), (vec!["n2".to_string()], 1, 1));
    for _ in 0..300 {
        if rig.trays().await > trays {
            rig.core.stream().stop();
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the tray was not asked for again");
}

impl Rig {
    async fn held_first(&self, route: &str, answer: ResponseTemplate) -> Gate {
        let gate = Gate::default();
        Mock::given(method("GET")).and(path(route.to_string())).and(wiremock::matchers::query_param("limit", "50")).respond_with(gate.hold(answer)).up_to_n_times(1).with_priority(1).mount(&self.server).await;
        gate
    }

    async fn held_always(&self, route: &str, answer: ResponseTemplate) {
        Mock::given(method("GET")).and(path(route.to_string())).respond_with(Gate::default().hold(answer)).with_priority(2).mount(&self.server).await;
    }

    /// How many times the whole tray was asked for, and not just its count.
    async fn trays(&self) -> usize {
        let all = self.server.received_requests().await.unwrap();
        all.iter().filter(|one| one.url.path() == "/api/v1/notifications/" && one.url.query().unwrap_or("").contains("limit=50")).count()
    }
}

/// Breakage it catches: «there is nobody» for people who could not be read.
#[tokio::test]
async fn loading_the_people_says_whether_it_failed() {
    let rig = rig().await;
    let comms = rig.core.comms();
    assert!(!comms.load_people().await, "without an organization");
    rig.core.open_workspace().await;
    let down = rig.held("GET", "/api/v1/users/search", unlocated(500)).await;
    down.open();
    assert!(!comms.load_people().await);
    assert!(comms.people("").is_empty());
    assert!(comms.load_people().await);
    assert!(!comms.people("").is_empty());
    rig.instead("GET", "/api/v1/users/search", ok(json!([]))).await;
    assert!(comms.load_people().await, "nobody is not a failure");
    rig.core.stream().stop();
}

/// Breakage it catches: the list read again, older than the arrival, putting
/// out the dot of a pair.
#[tokio::test]
async fn a_list_read_again_keeps_who_showed_up() {
    let rig = rig().await;
    rig.core.open_workspace().await;
    let seen = || rig.core.comms().state().directs.iter().find(|direct| direct.conversation_id == "c1").and_then(|direct| direct.last_seen_at.clone());
    assert_eq!(seen(), None);
    let at = "2026-10-15T15:10:00Z";
    rig.core.stream().deliver(ServerEvent { event: "presence:changed".into(), data: json!({ "userId": "u2", "lastSeenAt": at }).to_string() });
    assert_eq!(seen().as_deref(), Some(at));
    rig.core.counters().refresh().await;
    assert_eq!(seen().as_deref(), Some(at));
    assert!(listed(&rig));
    rig.core.stream().stop();
}

/// Created, and taken out while the list is read.
///
/// Breakage it catches: a group one is not in any more given as created, for
/// the screen to open.
#[tokio::test]
async fn a_group_lost_while_it_was_created_is_not_given() {
    for in_front in [true, false] {
        let rig = rig_with(|group| group.inside = false).await;
        rig.core.open_workspace().await;
        let list = rig.held("GET", "/api/v1/dm/", rig.now_listed()).await;
        let core = rig.core.clone();
        let creating = tokio::spawn(async move {
            let people = vec!["u2".to_string()];
            if in_front { core.comms().create_group("Viaje", people).await } else { core.comms().make_group("o1", "Viaje", people).await }
        });
        until("the list is on its way", || list.held() == 1).await;
        rig.change(|group| group.inside = false);
        rig.core.stream().deliver(ServerEvent { event: "dm-group:removed".into(), data: json!({ "conversationId": "g1" }).to_string() });
        list.open();
        assert_eq!(code(creating.await.unwrap()), "not-in-group", "in front: {in_front}");
        assert_ne!(rig.core.comms().state().selected, Some(g1()));
        rig.core.stream().stop();
    }
}

/// Breakage it catches: the screen told that the group left the list with its
/// people still kept, and nothing telling it again once they are gone.
#[tokio::test]
async fn its_people_are_gone_when_the_screen_hears_of_it() {
    let rig = rig().await;
    rig.open_group().await;
    rig.core.comms().load_group("g1").await.unwrap();
    assert!(rig.core.comms().group_sheet("g1", Locale::Es).is_some());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (core, kept) = (rig.core.clone(), heard.clone());
    *rig.recorder.looks.lock().unwrap() = Some(Box::new(move |state| {
        if !state.directs.iter().any(|direct| direct.conversation_id == "g1") {
            kept.lock().unwrap().push(core.comms().group_sheet("g1", Locale::Es).is_some());
        }
    }));
    rig.change(|group| group.inside = false);
    rig.core.chat().refresh().await;
    rig.assert_closed(Some("Ya no estás en este grupo."));
    let heard = heard.lock().unwrap().clone();
    assert!(!heard.is_empty() && !heard.contains(&true), "{heard:?}");
    *rig.recorder.looks.lock().unwrap() = None;
    rig.core.stream().stop();
}

// ── What arrives late ───────────────────────────────────────────────────

impl Rig {
    /// Taken out, and added again with what `change` leaves in the server.
    async fn out_and_back(&self, change: impl FnOnce(&mut Group)) {
        self.change(|group| group.inside = false);
        self.core.counters().refresh().await;
        self.assert_closed(Some("Ya no estás en este grupo."));
        self.change(|group| {
            group.inside = true;
            change(group);
        });
        self.core.counters().refresh().await;
    }

    fn assert_in_front(&self) {
        let state = self.core.comms().state();
        assert_eq!((state.selected, state.closed_group), (Some(g1()), None));
        assert!(listed(self));
    }

    async fn held_notifications(&self, limit: &str, answer: ResponseTemplate) -> Gate {
        let gate = Gate::default();
        Mock::given(method("GET")).and(path("/api/v1/notifications/")).and(wiremock::matchers::query_param("limit", limit)).respond_with(gate.hold(answer)).up_to_n_times(1).with_priority(1).mount(&self.server).await;
        gate
    }
}

/// Asked for, taken out, added again, opened, and only then «not found».
///
/// Breakages it catches: the group closed, with the phrase, while in it; its
/// people never read; «you are not in it» for a new name.
#[tokio::test]
async fn a_404_from_an_earlier_stay_does_not_close_the_group() {
    let rig = rig().await;
    rig.open_group().await;
    let read = rig.held("GET", "/api/v1/dm/g1/messages", refused(404, "not-found")).await;
    let members = rig.held("GET", "/api/v1/dm/g1/members", refused(404, "not-found")).await;
    let named = rig.held("PATCH", "/api/v1/dm/g1", refused(404, "not-found")).await;
    let core = rig.core.clone();
    let reading = tokio::spawn(async move { core.chat().refresh().await });
    let core = rig.core.clone();
    let loading = tokio::spawn(async move { core.comms().load_group("g1").await });
    let core = rig.core.clone();
    let naming = tokio::spawn(async move { core.comms().rename_group("g1", "Viaje").await });
    until("the three are on their way", || read.held() == 1 && members.held() == 1 && named.held() == 1).await;

    rig.out_and_back(|_| {}).await;
    assert!(rig.core.comms().select(g1()));
    rig.core.chat().follow().await;
    read.open();
    reading.await.unwrap();
    rig.assert_in_front();
    members.open();
    loading.await.unwrap().unwrap();
    rig.assert_in_front();
    assert!(rig.core.comms().group_sheet("g1", Locale::Es).is_some());
    named.open();
    assert_eq!(code(naming.await.unwrap()), "not-found");
    rig.assert_in_front();
    assert!(!ids(&rig).is_empty());
    rig.core.stream().stop();
}

/// Breakages it catches: a list from before leaving taking away, or painting
/// over, the group one is back in; a read from then emptying what is unread
/// now; the notices from then back in the tray and in the bell.
#[tokio::test]
async fn what_was_asked_in_an_earlier_stay_says_nothing_of_this_one() {
    let rig = rig().await;
    rig.instead("GET", "/api/v1/notifications/", ok(json!({ "items": [feed()["items"][1]], "unread": 1, "groups": [] }))).await;
    let marked = rig.held("POST", "/api/v1/dm/g1/read", ok(json!({}))).await;
    rig.core.open_workspace().await;
    rig.core.comms().enter();
    assert!(rig.core.comms().select(g1()));
    let core = rig.core.clone();
    let opening = tokio::spawn(async move { core.chat().follow().await });
    until("it is being marked as read", || marked.held() == 1).await;
    let list = rig.held("GET", "/api/v1/dm/", rig.now_listed()).await;
    let bell = rig.held_notifications("1", ok(feed())).await;
    let tray = rig.held_notifications("50", ok(feed())).await;
    let core = rig.core.clone();
    let listing = tokio::spawn(async move { core.counters().refresh().await });
    let core = rig.core.clone();
    let loading = tokio::spawn(async move { core.inbox().load().await });
    until("the lists are on their way", || list.held() == 1 && bell.held() == 1 && tray.held() == 1).await;

    rig.out_and_back(|group| {
        group.name = "Viaje".into();
        group.unread = 3;
    })
    .await;
    let row = || rig.core.comms().state().directs.into_iter().find(|direct| direct.conversation_id == "g1").map(|direct| (direct.shown_name().to_string(), direct.unread));
    marked.open();
    opening.await.unwrap();
    assert_eq!(row(), Some(("Viaje".into(), 3)), "what is unread now was marked as read");
    list.open();
    bell.open();
    listing.await.unwrap();
    assert_eq!(row(), Some(("Viaje".into(), 3)), "the list from before");
    assert_eq!(rig.core.counters().state().notifications, Some(1), "the bell from before");
    tray.open();
    loading.await.unwrap();
    assert_eq!(rig.core.inbox().state().feed.items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["n2"]);
    rig.core.stream().stop();
}

/// Breakages it catches: leaving, answered late, closing the group one was
/// added to since; not closing it when it was this stay that it ended.
#[tokio::test]
async fn leaving_answered_late_asks_which_stay_it_ended() {
    for still_in in [true, false] {
        let rig = rig().await;
        rig.open_group().await;
        let left = rig.held("POST", "/api/v1/dm/g1/leave", ok(json!({}))).await;
        let core = rig.core.clone();
        let leaving = tokio::spawn(async move { core.comms().leave_group("g1").await });
        until("it is on its way", || left.held() == 1).await;
        rig.change(|group| group.inside = false);
        rig.core.chat().refresh().await;
        rig.assert_closed(None);
        rig.change(|group| group.inside = true);
        rig.core.counters().refresh().await;
        assert!(rig.core.comms().select(g1()));
        rig.core.chat().follow().await;

        rig.change(|group| group.inside = still_in);
        left.open();
        leaving.await.unwrap().unwrap();
        if still_in {
            rig.assert_in_front();
        } else {
            rig.assert_closed(None);
        }
        rig.core.stream().stop();
    }
}

/// Breakage it catches: a file from before, which cannot be read in this stay,
/// given to be sent in it.
#[tokio::test]
async fn a_file_uploaded_in_an_earlier_stay_is_not_for_this_one() {
    let rig = rig().await;
    rig.open_group().await;
    let file = json!({ "id": "a1", "conversationId": "g1", "url": "/api/v1/dm/g1/attachments/a1/raw", "fileName": "acta.pdf", "contentType": "application/pdf" });
    let uploaded = rig.held("POST", "/api/v1/dm/g1/attachments", ok(file)).await;
    let core = rig.core.clone();
    let uploading = tokio::spawn(async move { core.chat().attach(g1(), "acta.pdf".into(), b"%PDF".to_vec()).await });
    until("it is on its way", || uploaded.held() == 1).await;
    rig.out_and_back(|_| {}).await;
    uploaded.open();
    assert_eq!(code(uploading.await.unwrap()), "not-in-group");
    rig.core.stream().stop();
}

/// Breakages it catches: «you are no longer in this group» over the group one
/// was just added to; a group one chose to leave opening by itself.
#[tokio::test]
async fn being_added_again_takes_the_phrase_away() {
    let rig = rig().await;
    rig.open_group().await;
    rig.out_and_back(|_| {}).await;
    rig.assert_in_front();

    rig.core.comms().leave_group("g1").await.unwrap();
    rig.change(|group| group.inside = true);
    rig.core.counters().refresh().await;
    assert!(listed(&rig));
    assert_eq!(rig.core.comms().state().selected, None);
    rig.core.stream().stop();
}

impl Rig {
    /// Eva comes in on top of Ana, or after she signs out. She is in `g1` too.
    async fn eva_comes_in(&self, signing_out: bool) {
        if signing_out {
            self.core.logout().await;
        }
        self.core.sign_in(serde_json::from_value(json!({ "id": "u4", "username": "eva", "name": "Eva" })).unwrap(), "access-4".into(), "refresh-4".into()).unwrap();
        self.core.open_workspace().await;
        self.core.comms().enter();
        assert!(self.core.comms().select(g1()));
        self.core.chat().follow().await;
    }
}

/// Ana asks for her tray, and it arrives with Eva in.
///
/// Breakages it catches: Eva reading Ana's notices or their count; «it could
/// not be read» for a tray she never opened.
#[tokio::test]
async fn a_late_tray_is_not_for_the_next_person() {
    for (signing_out, answer) in [(true, ok(feed())), (false, ok(feed())), (false, unlocated(500))] {
        let rig = rig().await;
        rig.open_group().await;
        let bell = rig.held_notifications("1", answer.clone()).await;
        let tray = rig.held_notifications("50", answer).await;
        rig.instead("GET", "/api/v1/notifications/", ok(json!({ "items": [], "unread": 0, "groups": [] }))).await;
        let core = rig.core.clone();
        let loading = tokio::spawn(async move { core.inbox().load().await });
        let core = rig.core.clone();
        let counting = tokio::spawn(async move { core.counters().refresh().await });
        until("both are on their way", || tray.held() == 1 && bell.held() == 1).await;
        rig.eva_comes_in(signing_out).await;
        tray.open();
        bell.open();
        loading.await.unwrap();
        counting.await.unwrap();
        let state = rig.core.inbox().state();
        assert!(state.feed.items.is_empty() && !state.loaded && !state.failed, "signing out: {signing_out}: {state:?}");
        assert_eq!(rig.core.counters().state().notifications, Some(0), "signing out: {signing_out}");
        rig.core.stream().stop();
    }
}

/// Ana's list of people is on its way when Eva comes in on top of her.
///
/// Breakages it catches: Eva without people, because they were «already being
/// asked for»; Ana's list kept for Eva, or lighting up her directs.
#[tokio::test]
async fn a_people_list_on_its_way_is_not_the_one_of_the_next_person() {
    for signing_out in [true, false] {
        let rig = rig().await;
        rig.core.open_workspace().await;
        let now = chrono::Utc::now().to_rfc3339();
        let late = rig.held("GET", "/api/v1/users/search", ok(json!([{ "id": "u2", "username": "luis", "name": "Of Ana", "lastSeenAt": now }]))).await;
        let core = rig.core.clone();
        let loading = tokio::spawn(async move { core.comms().load_people().await });
        until("it is on its way", || late.held() == 1).await;
        rig.eva_comes_in(signing_out).await;
        until("Eva has her people", || !rig.core.comms().people("").is_empty()).await;
        late.open();
        assert!(!loading.await.unwrap());
        assert!(!rig.core.comms().people("").iter().any(|person| person.name.as_deref() == Some("Of Ana")), "signing out: {signing_out}");
        let directs = rig.core.comms().state().directs;
        assert!(!directs.iter().any(|direct| direct.last_seen_at.is_some()), "signing out: {signing_out}");
        rig.core.stream().stop();
    }
}

/// Breakage it catches: Ana leaving the group, answered with Eva in, closing
/// it to Eva.
#[tokio::test]
async fn leaving_answered_late_does_not_close_it_to_the_next_person() {
    for signing_out in [true, false] {
        let rig = rig().await;
        rig.open_group().await;
        let left = rig.held("POST", "/api/v1/dm/g1/leave", ok(json!({}))).await;
        let core = rig.core.clone();
        let leaving = tokio::spawn(async move { core.comms().leave_group("g1").await });
        until("it is on its way", || left.held() == 1).await;
        rig.eva_comes_in(signing_out).await;
        left.open();
        assert_eq!(code(leaving.await.unwrap()), "SessionExpired");
        rig.assert_in_front();
        rig.core.stream().stop();
    }
}

/// Breakage it catches: what Ana asked for, refused because her token was past
/// its time, done again in the name of Eva.
#[tokio::test]
async fn nothing_is_asked_again_in_the_name_of_the_next_person() {
    let rig = rig().await;
    rig.open_group().await;
    let left = rig.held("POST", "/api/v1/dm/g1/leave", refused(401, "expired-token")).await;
    let sent = rig.held("POST", "/api/v1/dm/g1/attachments", refused(401, "expired-token")).await;
    let core = rig.core.clone();
    let leaving = tokio::spawn(async move { core.comms().leave_group("g1").await });
    let core = rig.core.clone();
    let uploading = tokio::spawn(async move { core.chat().attach(g1(), "acta.pdf".into(), b"%PDF".to_vec()).await });
    until("both are on their way", || left.held() == 1 && sent.held() == 1).await;
    rig.eva_comes_in(false).await;
    left.open();
    sent.open();
    assert_eq!(code(leaving.await.unwrap()), "SessionExpired");
    assert_eq!(code(uploading.await.unwrap()), "SessionExpired");
    let all = rig.server.received_requests().await.unwrap();
    for route in ["/api/v1/dm/g1/leave", "/api/v1/dm/g1/attachments"] {
        assert_eq!(all.iter().filter(|one| one.url.path() == route).count(), 1, "{route}");
    }
    rig.assert_in_front();
    rig.core.stream().stop();
}

/// What is undone when the server refuses it is put back as it was for Ana.
///
/// Breakages it catches: the channels Ana follows, her notification switches or
/// the reactions she saw given to Eva; her message on its way holding Eva's, or
/// its answer letting Eva send hers twice; the pair Ana was opening remembered
/// for Eva.
#[tokio::test]
async fn what_is_undone_late_is_not_undone_for_the_next_person() {
    let rig = rig().await;
    rig.instead("GET", "/api/v1/chat/following", ok(json!(["gen"]))).await;
    rig.instead("POST", "/api/v1/dm/open", ok(json!({ "id": "c9" }))).await;
    rig.open_group().await;
    let muted = rig.held("DELETE", "/api/v1/task-spaces/gen/chat/follow", unlocated(500)).await;
    let switched = rig.held("PATCH", "/api/v1/notifications/preferences", unlocated(500)).await;
    let reacted = rig.held("POST", "/api/v1/dm/g1/messages/m1/reactions", unlocated(500)).await;
    let sent = rig.held("POST", "/api/v1/dm/g1/messages", ok(json!({}))).await;
    let core = rig.core.clone();
    let muting = tokio::spawn(async move { core.comms().set_following("gen", false).await });
    let core = rig.core.clone();
    let switching = tokio::spawn(async move { core.notification_prefs().toggle(cac_core::PrefKey::Dms).await });
    let core = rig.core.clone();
    let reacting = tokio::spawn(async move { core.chat().react(g1(), "m1".into(), "👍".into(), true).await });
    let core = rig.core.clone();
    let sending = tokio::spawn(async move { core.chat().send(g1(), "de Ana".into(), None).await });
    until("they are on their way", || muted.held() == 1 && switched.held() == 1 && reacted.held() == 1 && sent.held() == 1).await;
    let list = rig.held("GET", "/api/v1/dm/", rig.now_listed()).await;
    let core = rig.core.clone();
    let opening = tokio::spawn(async move { core.comms().open_with("u2").await });
    until("the pair is open and the list asked for", || list.held() == 1).await;

    Mock::given(method("GET")).and(path("/api/v1/chat/following")).respond_with(ok(json!([]))).with_priority(2).mount(&rig.server).await;
    rig.change(|group| group.lines[1]["reactions"] = json!([{ "emoji": "🎉", "count": 1, "mine": true, "names": ["Eva"] }]));
    rig.eva_comes_in(false).await;
    let hers = rig.held("POST", "/api/v1/dm/g1/messages", ok(json!({}))).await;
    let core = rig.core.clone();
    let sending_hers = tokio::spawn(async move { core.chat().send(g1(), "de Eva".into(), None).await });
    until("hers is on its way too", || hers.held() == 1 || sending_hers.is_finished()).await;
    assert!(!sending_hers.is_finished(), "Ana's message held hers");

    for gate in [&muted, &switched, &reacted, &sent, &list] {
        gate.open();
    }
    assert!(muting.await.unwrap().is_err() && switching.await.unwrap().is_err() && reacting.await.unwrap().is_err() && sending.await.unwrap().is_err());
    assert_eq!(code(opening.await.unwrap()), "SessionExpired");
    assert_eq!(rig.core.comms().following(), Some(Default::default()));
    assert_eq!(rig.core.notification_prefs().current(), None);
    let thread = rig.core.chat().state();
    assert_eq!(thread.messages[1].reactions.iter().map(|one| one.emoji.as_str()).collect::<Vec<_>>(), ["🎉"]);
    assert!(thread.sending, "hers is still on its way");
    assert!(!rig.storage.holds("c9"));
    rig.assert_in_front();
    hers.open();
    sending_hers.await.unwrap().unwrap();
    rig.core.stream().stop();
}

// ── What was being written ──────────────────────────────────────────────

/// Breakages it catches: what was being written staying in the box or
/// on disk; a screen that closes late, or a file
/// that finishes uploading, writing it again; nothing to be written after
/// coming back.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_being_written_in_a_group_goes_with_it() {
    let rig = rig().await;
    rig.open_group().await;
    let chat = rig.core.chat();
    let down = rig.held("POST", "/api/v1/dm/g1/messages", unlocated(500)).await;
    down.open();
    chat.write_draft(g1(), "llevo la caja".into());
    assert!(chat.send_draft(g1()).await.is_err());
    until("it reaches the disk", || rig.storage.holds("llevo la caja")).await;

    let file = json!({ "id": "a1", "conversationId": "g1", "url": "/api/v1/dm/g1/attachments/a1/raw", "fileName": "acta.pdf", "contentType": "application/pdf" });
    let uploaded = rig.held("POST", "/api/v1/dm/g1/attachments", ok(file)).await;
    let core = rig.core.clone();
    let uploading = tokio::spawn(async move { core.chat().attach_to_draft(g1(), "acta.pdf".into(), b"%PDF".to_vec()).await });
    until("the file is on its way", || uploaded.held() == 1).await;

    rig.change(|group| group.inside = false);
    chat.refresh().await;
    rig.assert_closed(Some("Ya no estás en este grupo."));
    let nothing = || {
        assert_eq!(chat.draft(&g1()), cac_core::ChatDraft::default());
        assert!(!rig.storage.holds(r#""g1""#) && !rig.storage.holds("llevo la caja"));
    };
    nothing();
    chat.write_draft(g1(), "llevo la caja".into());
    uploaded.open();
    assert_eq!(code(uploading.await.unwrap()), "not-in-group");
    assert_eq!(code(chat.send_draft(g1()).await), "not-in-group");
    rig.core.flush_drafts();
    nothing();

    rig.change(|group| group.inside = true);
    rig.core.counters().refresh().await;
    chat.write_draft(g1(), "ya volví".into());
    assert_eq!(chat.draft(&g1()).text, "ya volví");
    rig.core.stream().stop();
}

/// Breakages it catches: what was being written in a group one was taken out of
/// with the app closed coming back from the disk; losing with it what is for
/// somebody else, or for a group one is still in.
#[tokio::test(flavor = "multi_thread")]
async fn a_draft_of_a_group_one_was_taken_out_of_with_the_app_closed_is_dropped() {
    for inside in [false, true] {
        let rig = rig().await;
        rig.open_group().await;
        let pair = Conversation::Direct { conversation_id: "c1".into() };
        rig.core.chat().write_draft(g1(), "llevo la caja".into());
        rig.core.chat().write_draft(pair.clone(), "hola Luis".into());
        rig.core.flush_drafts();
        until("they reach the disk", || rig.storage.holds("llevo la caja") && rig.storage.holds("hola Luis")).await;
        rig.core.stream().stop();

        rig.change(|group| group.inside = inside);
        let core = Core::new(Config::new(rig.proxy.uri()), rig.storage.clone(), Arc::new(Recorder::default())).unwrap();
        core.open_workspace().await;
        assert_eq!(core.chat().draft(&g1()).text, if inside { "llevo la caja" } else { "" });
        assert_eq!(core.chat().draft(&pair).text, "hola Luis");
        core.flush_drafts();
        assert_eq!(rig.storage.holds("llevo la caja"), inside);
        core.stream().stop();
    }
}

/// Breakages it catches: what is being written after coming back going away with
/// a 404 from before; a file from before cited in it; the end of a message from before emptying it.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_written_after_coming_back_is_not_of_the_earlier_stay() {
    let rig = rig().await;
    rig.open_group().await;
    let file = |id: &str| ok(json!({ "id": id, "conversationId": "g1", "url": format!("/api/v1/dm/g1/attachments/{id}/raw"), "fileName": "acta.pdf", "contentType": "application/pdf" }));
    let attach = || {
        let core = rig.core.clone();
        tokio::spawn(async move { core.chat().attach_to_draft(g1(), "acta.pdf".into(), b"%PDF".to_vec()).await })
    };
    rig.core.chat().write_draft(g1(), "voy".into());
    let sent = rig.held("POST", "/api/v1/dm/g1/messages", ok(json!({}))).await;
    let core = rig.core.clone();
    let sending = tokio::spawn(async move { core.chat().send_draft(g1()).await });
    until("the message is on its way", || sent.held() == 1).await;
    let before = rig.held("POST", "/api/v1/dm/g1/attachments", file("a1")).await;
    let uploading = attach();
    let read = rig.held("GET", "/api/v1/dm/g1/messages", refused(404, "not-found")).await;
    let core = rig.core.clone();
    let reading = tokio::spawn(async move { core.chat().refresh().await });
    until("the three are on their way", || before.held() == 1 && read.held() == 1).await;

    rig.out_and_back(|_| {}).await;
    let now = rig.held("POST", "/api/v1/dm/g1/attachments", file("a2")).await;
    let uploading_now = attach();
    until("the new file is on its way", || now.held() == 1).await;
    rig.core.chat().write_draft(g1(), "voy".into());
    let draft = || rig.core.chat().draft(&g1());
    read.open();
    reading.await.unwrap();
    before.open();
    assert_eq!(code(uploading.await.unwrap()), "not-in-group");
    assert_eq!(draft().text, "voy");
    sent.open();
    let _ = sending.await.unwrap();
    assert_eq!(draft().text, "voy");
    now.open();
    uploading_now.await.unwrap().unwrap();
    assert!(draft().text.contains("/attachments/a2/") && !draft().text.contains("/attachments/a1/"));
    rig.core.stream().stop();
}

/// Breakage it catches: a correction from before, accepted late, taking out of
/// the box the one being written after coming back.
#[tokio::test(flavor = "multi_thread")]
async fn a_correction_from_an_earlier_stay_does_not_end_the_one_being_written() {
    let rig = rig().await;
    rig.open_group().await;
    let accepted = rig.held("PATCH", "/api/v1/dm/g1/messages/m1", ok(json!({}))).await;
    rig.core.chat().start_edit(g1(), "m1".into());
    rig.core.chat().write_draft(g1(), "¿vamos ya?".into());
    let core = rig.core.clone();
    let correcting = tokio::spawn(async move { core.chat().send_draft(g1()).await });
    until("the correction is on its way", || accepted.held() == 1).await;

    rig.out_and_back(|_| {}).await;
    rig.open_group().await;
    rig.core.chat().start_edit(g1(), "m1".into());
    rig.core.chat().write_draft(g1(), "¿vamos mañana?".into());
    accepted.open();
    let _ = correcting.await.unwrap();
    let draft = rig.core.chat().draft(&g1());
    assert_eq!((draft.text.as_str(), draft.editing.as_deref()), ("¿vamos mañana?", Some("m1")));
    rig.core.stream().stop();
}
