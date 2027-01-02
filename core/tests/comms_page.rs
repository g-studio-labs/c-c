//! Communication for the React page, against a made-up server. Each test says
//! the breakages it catches, checked by breaking the code (`/mutar`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cac_core::comms_page::{AnnouncementView, CommsAction, CommsPlace, PageTab};
use cac_core::{Announcement, ApiError, Config, Conversation, Core, Listener, ServerEvent, Session, Storage};
use serde_json::{json, Value};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

#[path = "support/gated.rs"]
mod gated;
use gated::{front, until, Gate};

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

#[derive(Default)]
struct Recorder {
    lists: Mutex<usize>,
    shown: Mutex<usize>,
    announced: Mutex<Vec<Announcement>>,
}

impl Listener for Recorder {
    fn session_changed(&self, _: Option<Session>) {}
    fn comms_changed(&self, _: cac_core::CommsState) {
        *self.lists.lock().unwrap() += 1;
    }
    fn show_request(&self, _: String) {
        *self.shown.lock().unwrap() += 1;
    }
    fn announce(&self, announcement: Announcement) {
        self.announced.lock().unwrap().push(announcement);
    }
}

/// What the server answers now, by «METHOD /path», with or without its query.
#[derive(Clone, Default)]
struct Answers(Arc<Mutex<HashMap<String, (u16, Value, Option<Gate>)>>>);

impl Answers {
    fn set(&self, route: &str, data: Value) {
        self.0.lock().unwrap().insert(route.into(), (200, data, None));
    }
    fn held(&self, route: &str, data: Value) -> Gate {
        let gate = Gate::default();
        self.0.lock().unwrap().insert(route.into(), (200, data, Some(gate.clone())));
        gate
    }
    fn fail(&self, route: &str, status: u16, code: &str) {
        self.0.lock().unwrap().insert(route.into(), (status, json!(code), None));
    }
    fn to(&self, request: &Request) -> ResponseTemplate {
        let bare = format!("{} {}", request.method, request.url.path());
        let whole = format!("{bare}?{}", request.url.query().unwrap_or_default());
        let answers = self.0.lock().unwrap();
        let Some((status, data, gate)) = answers.get(&whole).or_else(|| answers.get(&bare)) else {
            return ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": null }));
        };
        let answer = match status {
            200 => ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data })),
            status => ResponseTemplate::new(*status).set_body_json(json!({ "success": false, "message": "no", "error": data })),
        };
        match gate {
            Some(gate) => gate.hold(answer),
            None => answer,
        }
    }
}

struct Rig {
    server: MockServer,
    answers: Answers,
    core: Core,
    recorder: Arc<Recorder>,
}

fn direct(id: &str, unread: i64) -> Value {
    json!({ "conversationId": id, "orgId": "o1", "userId": format!("user-{id}"), "username": id, "name": id, "unread": unread, "lastBody": "hola", "lastAuthorId": "u2", "lastMessageAt": format!("2027-01-01T10:00:0{unread}Z") })
}

fn rung(id: &str, key: &str) -> Value {
    json!({ "id": id, "orgId": "o1", "kind": "dm:message", "title": "t", "body": "b", "link": format!("/dm?c={key}"), "createdAt": "2027-01-01T10:00:00Z", "groupKey": format!("dm:{key}"), "groupLabel": key })
}

fn message(id: &str, second: usize) -> Value {
    let at = format!("2027-01-01T10:00:{second:02}Z");
    json!({ "id": id, "spaceId": "z", "conversationId": "d1", "authorUserId": "u2", "authorName": "Luis", "body": "x", "createdAt": at, "updatedAt": at })
}

/// Ana in `o1` (channel `a`, direct `d1`) and `o2` (channel `z`).
async fn rig() -> Rig {
    let server = MockServer::start().await;
    let answers = Answers::default();
    let org = |id: &str| json!({ "id": id, "name": id, "slug": id, "role": "member", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z" });
    let space = |id: &str, org: &str| json!({ "id": id, "orgId": org, "name": id, "color": "#888", "kind": null, "folders": [], "lists": [], "people": [] });
    answers.set("GET /api/v1/organizations/", json!([org("o1"), org("o2")]));
    answers.set("GET /api/v1/task-spaces/?orgId=o1", json!([space("a", "o1")]));
    answers.set("GET /api/v1/task-spaces/?orgId=o2", json!([space("z", "o2")]));
    answers.set("GET /api/v1/dm/", json!([direct("d1", 0)]));
    answers.set("GET /api/v1/chat/unread", json!([{ "spaceId": "z", "count": 3 }]));
    answers.set("GET /api/v1/chat/latest", json!([]));
    answers.set("GET /api/v1/chat/following", json!([]));
    answers.set("GET /api/v1/notifications/", json!({ "items": [], "unread": 0, "groups": [] }));
    let route = answers.clone();
    Mock::given(any()).respond_with(move |request: &Request| route.to(request)).mount(&server).await;
    let recorder = Arc::new(Recorder::default());
    let core = Core::new(Config::for_page(front(&server.uri())), Arc::new(MemoryStorage::default()), recorder.clone()).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana", "name": "Ana" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    Rig { server, answers, core, recorder }
}

impl Rig {
    async fn act(&self, action: CommsAction) -> Result<Value, ApiError> {
        self.core.comms_action(action).await
    }
    async fn follow(&self, org: Option<&str>) {
        self.act(CommsAction::FollowOrg { org_id: org.map(Into::into) }).await.unwrap();
    }
    async fn look(&self, conversation: Conversation, org: &str) -> Result<Value, ApiError> {
        self.act(CommsAction::Look { at: CommsPlace::Conversation { conversation, org_id: Some(org.into()) } }).await
    }
    async fn asked(&self, method: &str, path: &str) -> Vec<String> {
        let all = self.server.received_requests().await.unwrap();
        all.into_iter().filter(|request| request.method.as_str() == method && request.url.path() == path).map(|request| request.url.query().unwrap_or_default().to_string()).collect()
    }
    fn hear(&self, event: &str, data: Value) {
        self.core.stream().deliver(ServerEvent { event: event.into(), data: data.to_string() });
    }
}

fn channel(id: &str) -> Conversation {
    Conversation::Channel { space_id: id.into() }
}

fn private(id: &str) -> Conversation {
    Conversation::Direct { conversation_id: id.into() }
}

fn code(answer: Result<Value, ApiError>) -> String {
    match answer.unwrap_err() {
        ApiError::Server { code, .. } => code,
        other => other.to_string(),
    }
}

/// The page paints no groups and no withdrawn messages, so it asks for none.
///
/// Catches: the native paths going out from the page.
#[tokio::test]
async fn the_page_asks_for_no_groups_and_no_withdrawn_messages() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    rig.look(private("d1"), "o1").await.unwrap();
    rig.look(channel("a"), "o1").await.unwrap();
    assert!(rig.asked("GET", "/api/v1/dm/").await.iter().all(String::is_empty));
    assert_eq!(rig.asked("GET", "/api/v1/dm/d1/messages").await, ["limit=50"]);
    assert_eq!(rig.asked("GET", "/api/v1/task-spaces/a/chat").await, ["limit=50"]);
}

/// A notice of a group is not shown nor counted, one of a direct born since
/// the list was read is, and without the list nothing is hidden.
///
/// Catches: not leaving them out; leaving them out without reading the list
/// again; hiding everything when the list cannot be read.
#[tokio::test]
async fn a_notice_that_cannot_be_opened_is_neither_shown_nor_counted() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    let feed = json!({ "items": [rung("n1", "group"), rung("n2", "d1"), rung("n3", "d2")], "unread": 7,
        "groups": [{ "key": "dm:group", "label": "g", "total": 5, "unread": 5 }, { "key": "dm:d1", "label": "d1", "total": 1, "unread": 1 }, { "key": "dm:d2", "label": "d2", "total": 1, "unread": 1 }] });
    rig.answers.set("GET /api/v1/notifications/", feed);
    rig.answers.set("GET /api/v1/dm/", json!([direct("d1", 1), direct("d2", 1)]));
    rig.core.inbox().load().await;
    let state = rig.core.inbox().state();
    assert_eq!(state.feed.items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["n2", "n3"]);
    assert_eq!((state.feed.unread, rig.core.counters().state().notifications), (2, Some(2)));

    let blind = self::rig().await;
    blind.answers.fail("GET /api/v1/dm/", 500, "internal");
    blind.answers.set("GET /api/v1/notifications/", json!({ "items": [rung("n1", "d1")], "unread": 1, "groups": [] }));
    blind.follow(Some("o1")).await;
    assert_eq!(blind.core.inbox().state().feed.items.len(), 1);
}

/// Catches: the event of a group reaching the lists; whole-event filtering
/// that also drops the ones of a direct.
#[tokio::test]
async fn what_happens_in_a_group_moves_nothing() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    let before = rig.asked("GET", "/api/v1/dm/").await.len();
    rig.hear("dm-group:message", json!({ "conversationId": "group", "messageId": "m", "actorId": "u2" }));
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(rig.asked("GET", "/api/v1/dm/").await.len(), before);
    rig.answers.set("GET /api/v1/dm/", json!([direct("d1", 4)]));
    rig.hear("dm:message", json!({ "conversationId": "d1", "messageId": "m", "actorId": "u2" }));
    until("the direct counts", || rig.core.comms().view().conversations.is_some_and(|all| all[0].unread == 4)).await;
}

/// The page asks before moving whoever looks, and says itself that it did.
///
/// Catches: the core moving to the other organization, or acknowledging it.
#[tokio::test]
async fn an_agent_asking_to_look_does_not_move_the_page() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    rig.answers.set("GET /api/v1/requests", json!([{ "id": "r9", "code": "pa-9", "orgId": "o2", "kind": "decide", "status": "open" }]));
    assert_eq!(rig.act(CommsAction::PlaceOfRequest { code: "PA-9".into() }).await.unwrap(), "o2");
    rig.hear("request:open", json!({ "code": "pa-9", "orgId": "o2", "nonce": "n" }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o1"));
    assert_eq!(*rig.recorder.shown.lock().unwrap(), 0);
    assert!(rig.asked("POST", "/api/v1/requests/pa-9/opened").await.is_empty());
    rig.act(CommsAction::RequestShown { code: "PA-9".into(), nonce: "n".into() }).await.unwrap();
    assert_eq!(rig.asked("POST", "/api/v1/requests/pa-9/opened").await.len(), 1);
}

/// An address can name a channel of another organization, or one that is not
/// theirs.
///
/// Catches: falling back to the first channel (it would paint another
/// conversation); not moving to the organization of the address; leaving the
/// one before in front.
#[tokio::test]
async fn an_address_opens_its_conversation_or_says_it_is_not_there() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    rig.answers.set("GET /api/v1/task-spaces/z/chat", json!([message("m", 1)]));
    rig.look(channel("z"), "o2").await.unwrap();
    let thread = rig.core.chat().state();
    assert_eq!((thread.conversation.clone(), thread.messages.len()), (Some(channel("z")), 1));
    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o2"));

    rig.look(private("d1"), "o1").await.unwrap();
    assert_eq!(code(rig.look(channel("nope"), "o1").await), "not-found");
    assert!(!rig.core.comms().state().on_screen);
    rig.look(private("d1"), "o1").await.unwrap();
    assert_eq!(code(rig.look(private("nope"), "o1").await), "not-found");
    assert!(!rig.core.comms().state().on_screen);
    assert!(rig.asked("GET", "/api/v1/task-spaces/a/chat").await.is_empty());
}

/// Catches: the first address, slower, taking the place of the second.
#[tokio::test]
async fn the_last_place_wins_over_one_still_being_looked_for() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    let gate = rig.answers.held("GET /api/v1/task-spaces/?orgId=o2", json!([{ "id": "z", "orgId": "o2", "name": "z", "color": "#888", "kind": null, "folders": [], "lists": [], "people": [] }]));
    let core = rig.core.clone();
    let slow = tokio::spawn(async move { core.comms_action(CommsAction::Look { at: CommsPlace::Conversation { conversation: channel("z"), org_id: Some("o2".into()) } }).await });
    until("it is being looked for", || gate.held() > 0).await;
    rig.look(private("d1"), "o1").await.unwrap();
    gate.open();
    slow.await.unwrap().unwrap();
    assert_eq!(rig.core.chat().state().conversation, Some(private("d1")));
}

/// Catches: swallowing why it could not be opened, or why the page before did
/// not arrive; saying it again on the next page.
#[tokio::test]
async fn what_fails_to_open_says_why() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    rig.answers.fail("GET /api/v1/task-spaces/a/chat", 403, "forbidden");
    assert_eq!(code(rig.look(channel("a"), "o1").await), "forbidden");

    let full: Vec<Value> = (0..50).map(|n| message(&format!("m{n}"), n)).collect();
    rig.answers.set("GET /api/v1/dm/d1/messages", json!(full));
    rig.look(private("d1"), "o1").await.unwrap();
    rig.answers.fail("GET /api/v1/dm/d1/messages", 500, "internal");
    assert_eq!(code(rig.act(CommsAction::OlderMessages).await), "internal");
    rig.answers.set("GET /api/v1/dm/d1/messages", json!([]));
    rig.act(CommsAction::OlderMessages).await.unwrap();
}

/// Whoever was just invited is in no organization, and the bell rings there.
///
/// Catches: not asking without an organization.
#[tokio::test]
async fn the_bell_rings_without_an_organization() {
    let rig = rig().await;
    rig.answers.set("GET /api/v1/notifications/", json!({ "items": [{ "id": "i1", "orgId": "", "kind": "org:invited", "title": "t", "body": "b", "link": "/", "createdAt": "2027-01-01T10:00:00Z" }], "unread": 1, "groups": [] }));
    rig.follow(None).await;
    let state = rig.core.inbox().state();
    assert_eq!((state.loaded, state.org_id, state.feed.unread), (true, None, 1));
}

/// The rail marks what is unread anywhere, also where nobody is looking.
///
/// Catches: telling only the lists of this organization, or only once its
/// channels are known.
#[tokio::test]
async fn the_lists_bring_every_organization_and_say_when_they_change() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    assert_eq!(rig.core.comms().view().unread.unwrap()[0].count, 3);
    let told = *rig.recorder.lists.lock().unwrap();
    rig.answers.set("GET /api/v1/chat/unread", json!([{ "spaceId": "z", "count": 4 }]));
    rig.hear("chat:message", json!({ "spaceId": "z", "messageId": "m9", "actorId": "u2", "kind": "user", "edited": false }));
    until("it says four", || rig.core.comms().view().unread.is_some_and(|all| all[0].count == 4)).await;
    assert!(*rig.recorder.lists.lock().unwrap() > told);
}

/// Catches: coming back to the window asking for the wall and the requests;
/// not asking for them after a cut.
#[tokio::test]
async fn coming_back_to_the_window_is_not_a_cut() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    rig.act(CommsAction::LoadWall).await.unwrap();
    let wall = rig.asked("GET", "/api/v1/posts").await.len();
    assert!(wall > 0);
    let unread = rig.asked("GET", "/api/v1/chat/unread").await.len();
    rig.act(CommsAction::CatchUp { after_cut: false }).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(rig.asked("GET", "/api/v1/chat/unread").await.len() > unread);
    assert_eq!(rig.asked("GET", "/api/v1/posts").await.len(), wall);
    rig.act(CommsAction::CatchUp { after_cut: true }).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(rig.asked("GET", "/api/v1/posts").await.len() > wall);
}

/// Catches: painting the results of the search before; losing the first page
/// when the second arrives; a failure that says nothing.
#[tokio::test]
async fn a_tab_keeps_its_pages_and_drops_what_arrives_late() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    let item = |id: &str| json!({ "id": id, "url": "/u", "fileName": id, "messageId": "m", "postedAt": "2027-01-01T10:00:00Z" });
    let open = |query: &str| CommsAction::OpenTab { tab: PageTab::Media, space_id: "a".into(), query: query.into() };
    rig.answers.set("GET /api/v1/task-spaces/a/chat/media", json!({ "items": [item("f1")], "before": "c1" }));
    let first = rig.act(open("")).await.unwrap();
    assert_eq!((first["rows"].as_array().unwrap().len(), first["hasMore"].clone()), (1, json!(true)));
    rig.answers.set("GET /api/v1/task-spaces/a/chat/media", json!({ "items": [item("f2")], "before": null }));
    let more = rig.act(CommsAction::MoreOfTab { tab: PageTab::Media }).await.unwrap();
    assert_eq!((more["rows"].as_array().unwrap().len(), more["hasMore"].clone()), (2, json!(false)));

    let gate = rig.answers.held("GET /api/v1/task-spaces/a/chat/media", json!({ "items": [item("old")], "before": null }));
    let (core, late) = (rig.core.clone(), open("vie"));
    let late = tokio::spawn(async move { core.comms_action(late).await });
    until("the first search is on its way", || gate.held() > 0).await;
    rig.answers.set("GET /api/v1/task-spaces/a/chat/media", json!({ "items": [item("new")], "before": null }));
    assert_eq!(rig.act(open("viejo")).await.unwrap()["rows"][0]["id"], "new");
    gate.open();
    assert_eq!(late.await.unwrap().unwrap(), Value::Null);
    rig.answers.fail("GET /api/v1/task-spaces/a/chat/media", 500, "internal");
    assert_eq!(code(rig.act(open("")).await), "internal");
}

/// Catches: a refused save that stays as if it had gone in.
#[tokio::test]
async fn preferences_go_whole_and_come_back_if_refused() {
    let rig = rig().await;
    let prefs = |quiet: bool| -> cac_core::NotificationPrefs { serde_json::from_value(json!({ "telemetryQuiet": quiet, "workQuiet": false })).unwrap() };
    rig.answers.set("PATCH /api/v1/notifications/preferences", json!(prefs(true)));
    rig.act(CommsAction::SavePrefs { prefs: prefs(true) }).await.unwrap();
    assert!(rig.core.notification_prefs().current().unwrap().telemetry_quiet);
    rig.answers.fail("PATCH /api/v1/notifications/preferences", 500, "internal");
    assert_eq!(code(rig.act(CommsAction::SavePrefs { prefs: prefs(false) }).await), "internal");
    assert!(rig.core.notification_prefs().current().unwrap().telemetry_quiet);
}

/// Catches: the notice written in one language only.
#[tokio::test]
async fn a_notice_arrives_written_in_both_languages() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    rig.answers.set("GET /api/v1/dm/", json!([direct("d1", 1)]));
    rig.hear("dm:message", json!({ "conversationId": "d1", "messageId": "m", "actorId": "u2" }));
    until("it is announced", || !rig.recorder.announced.lock().unwrap().is_empty()).await;
    let view = AnnouncementView::from(rig.recorder.announced.lock().unwrap()[0].clone());
    assert!(!view.en.title.is_empty() && !view.es.title.is_empty());
    assert_ne!((view.en.title, view.en.body), (view.es.title, view.es.body));
}

/// What an agent writes with my token comes with my own name on it: this
/// screen has not seen it, and it is not news for me.
///
/// Catches: taking it for an echo and not reading the thread again;
/// announcing my own words.
#[tokio::test]
async fn what_my_agent_writes_shows_and_is_not_announced() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    rig.answers.set("GET /api/v1/dm/d1/messages", json!([message("m1", 1)]));
    rig.look(private("d1"), "o1").await.unwrap();
    rig.answers.set("GET /api/v1/dm/d1/messages", json!([message("m1", 1), message("m2", 2)]));
    rig.hear("dm:message", json!({ "conversationId": "d1", "messageId": "m2", "actorId": "u1", "viaAgent": true }));
    until("it is in the thread", || rig.core.chat().state().messages.len() == 2).await;
    assert!(rig.recorder.announced.lock().unwrap().is_empty());
}

fn request(number: usize, status: &str) -> Value {
    json!({ "id": format!("r{number}"), "code": format!("pa-{number}"), "orgId": "o1", "kind": "decide", "status": status, "canAnswer": status == "open" })
}

/// The page has no «more»: what the server has is what it paints.
///
/// Catches: asking by pages, on entering or when one changes; losing the
/// answered ones after the first page.
#[tokio::test]
async fn every_request_reaches_the_page() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    let whole = |status: &str| json!((0..120).map(|n| request(n, status)).collect::<Vec<_>>());
    for (query, status) in [("scope=mine&status=open", "open"), ("scope=team&status=open", "open"), ("scope=mine&status=closed&orgId=o1", "answered")] {
        rig.answers.set(&format!("GET /api/v1/requests?{query}"), whole(status));
    }
    // By pages, as the server does when it is given a cursor.
    rig.answers.set("GET /api/v1/requests", json!({ "requests": (0..50).map(|n| request(n, "open")).collect::<Vec<_>>(), "next": "c1" }));
    rig.act(CommsAction::LoadRequests { highlight: None }).await.unwrap();
    let state = rig.core.requests().state();
    assert_eq!((state.open.len(), state.closed.len()), (120, 120));
    let all = json!((0..130).map(|n| request(n, "open")).collect::<Vec<_>>());
    rig.answers.set("GET /api/v1/requests?scope=mine&status=open", all);
    rig.hear("request:updated", json!({ "code": "pa-1" }));
    until("the new ones are there", || rig.core.requests().state().open.len() != 120).await;
    assert_eq!(rig.core.requests().state().open.len(), 130);
}

/// Catches: an address opened with the server down that stays empty once it is
/// back; opening it over the place they went to meanwhile; insisting on one
/// that is not there; saying «it does not exist» of one that could not be
/// looked for.
#[tokio::test]
async fn what_was_asked_for_with_the_server_down_opens_when_it_is_back() {
    for (here, list, back, thread) in [
        (channel("a"), "GET /api/v1/task-spaces/?orgId=o1", json!([{ "id": "a", "orgId": "o1", "name": "a", "color": "#888", "kind": null, "folders": [], "lists": [], "people": [] }]), "GET /api/v1/task-spaces/a/chat"),
        (private("d2"), "GET /api/v1/dm/", json!([direct("d1", 0), direct("d2", 0)]), "GET /api/v1/dm/d2/messages"),
    ] {
        let rig = rig().await;
        rig.follow(Some("o1")).await;
        rig.answers.set(thread, json!([message("m1", 1)]));
        rig.answers.fail(list, 503, "down");
        assert_ne!(code(rig.look(here.clone(), "o1").await), "not-found");
        rig.act(CommsAction::CatchUp { after_cut: false }).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!rig.core.comms().state().on_screen);

        rig.answers.set(list, back);
        rig.act(CommsAction::CatchUp { after_cut: true }).await.unwrap();
        until("it opens", || {
            let thread = rig.core.chat().state();
            thread.conversation.as_ref() == Some(&here) && thread.messages.len() == 1
        })
        .await;
        assert!(rig.core.comms().state().on_screen);
    }

    let gone = rig().await;
    gone.follow(Some("o1")).await;
    gone.answers.fail("GET /api/v1/dm/", 503, "down");
    assert_ne!(code(gone.look(private("d2"), "o1").await), "not-found");
    gone.act(CommsAction::Look { at: CommsPlace::Elsewhere }).await.unwrap();
    gone.answers.set("GET /api/v1/dm/", json!([direct("d2", 0)]));
    gone.act(CommsAction::CatchUp { after_cut: true }).await.unwrap();
    until("the list is back", || gone.core.comms().view().conversations.is_some_and(|all| all[0].conversation_id == "d2")).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!gone.core.comms().state().on_screen);
}

/// The Tauri page brings its organizations by itself, and the core has to ask.
///
/// Catches: staying without an organization after starting with the server
/// down; losing the place that was asked for in it.
#[tokio::test]
async fn an_organization_followed_with_the_server_down_is_followed_when_it_is_back() {
    let rig = rig().await;
    let orgs = rig.answers.0.lock().unwrap()["GET /api/v1/organizations/"].1.clone();
    rig.answers.fail("GET /api/v1/organizations/", 503, "down");
    rig.follow(Some("o2")).await;
    assert_ne!(code(rig.look(channel("z"), "o2").await), "not-found");
    assert_eq!(rig.core.orgs().state().current_org_id, None);
    rig.answers.set("GET /api/v1/organizations/", orgs);
    rig.act(CommsAction::CatchUp { after_cut: false }).await.unwrap();
    until("it opens", || rig.core.comms().state().on_screen).await;
    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o2"));
    until("its numbers are asked for", || rig.core.counters().state().org_id.as_deref() == Some("o2")).await;
}

/// Catches: the button doing nothing for whoever is in no organization; the
/// organization left out for whoever is in one.
#[tokio::test]
async fn all_is_marked_read_with_an_organization_and_without() {
    for (org, query) in [(None, ""), (Some("o1"), "orgId=o1")] {
        let rig = rig().await;
        rig.answers.set("GET /api/v1/notifications/", json!({ "items": [{ "id": "i1", "orgId": "", "kind": "org:invited", "title": "t", "body": "b", "link": "/", "createdAt": "2027-01-01T10:00:00Z" }], "unread": 1, "groups": [] }));
        rig.follow(org).await;
        rig.core.inbox().load().await;
        rig.act(CommsAction::MarkAllRead).await.unwrap();
        assert_eq!(rig.asked("POST", "/api/v1/notifications/read-all").await, [query]);
        let feed = rig.core.inbox().state().feed;
        assert_eq!((feed.unread, feed.items[0].read_at.is_some()), (0, true));
    }
}

/// Who can write is the server's to say: the role here may be the one of
/// before.
///
/// Catches: refusing by the role that came with the organizations; swallowing
/// the refusal of the server.
#[tokio::test]
async fn whoever_was_a_viewer_writes_as_soon_as_the_server_lets_them() {
    let rig = rig().await;
    rig.answers.set("GET /api/v1/organizations/", json!([{ "id": "o1", "name": "o1", "slug": "o1", "role": "viewer", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z" }]));
    rig.follow(Some("o1")).await;
    rig.look(channel("a"), "o1").await.unwrap();
    let say = || CommsAction::SendMessage { conversation: channel("a"), body: "hola".into(), reply_to_id: None };
    rig.act(say()).await.unwrap();
    assert_eq!(rig.asked("POST", "/api/v1/task-spaces/a/chat").await.len(), 1);
    rig.answers.fail("POST /api/v1/task-spaces/a/chat", 403, "viewer-read-only");
    assert_eq!(code(rig.act(say()).await), "viewer-read-only");
}

/// Catches: going on with the role of before when it changes while they are
/// inside; refusing what the new one allows.
#[tokio::test]
async fn whoever_goes_from_viewer_to_member_can_write() {
    let rig = rig().await;
    let org = |role: &str| json!([{ "id": "o1", "name": "o1", "slug": "o1", "role": role, "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z" }]);
    rig.answers.set("GET /api/v1/organizations/", org("viewer"));
    rig.follow(Some("o1")).await;
    rig.look(channel("a"), "o1").await.unwrap();
    let role = || rig.core.orgs().state().current().map(|org| org.role.clone());
    assert_eq!(role().as_deref(), Some("viewer"));
    rig.answers.set("GET /api/v1/organizations/", org("member"));
    rig.hear("org:role", json!({ "orgId": "o1", "role": "member" }));
    until("the role is the new one", || role().as_deref() == Some("member")).await;
    assert!(rig.core.chat().state().can_write);
    rig.act(CommsAction::SendMessage { conversation: channel("a"), body: "hola".into(), reply_to_id: None }).await.unwrap();
    assert_eq!(rig.asked("POST", "/api/v1/task-spaces/a/chat").await.len(), 1);
}

/// Catches: a request of the organization they have just joined that is not
/// told of until another one changes.
#[tokio::test]
async fn a_request_of_an_organization_just_joined_is_told_of() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    rig.answers.set("GET /api/v1/requests", json!([{ "id": "r9", "code": "pa-9", "orgId": "o3", "kind": "decide", "status": "open", "canAnswer": true }]));
    rig.act(CommsAction::CountRequests).await.unwrap();
    let elsewhere = || rig.core.requests().state().elsewhere.into_iter().map(|there| there.org_name).collect::<Vec<_>>();
    assert!(elsewhere().is_empty());
    let mut orgs = rig.answers.0.lock().unwrap()["GET /api/v1/organizations/"].1.clone();
    orgs.as_array_mut().unwrap().push(json!({ "id": "o3", "name": "Norte", "slug": "o3", "role": "member", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z" }));
    rig.answers.set("GET /api/v1/organizations/", orgs);
    rig.hear("org:membership", json!({ "orgId": "o3" }));
    until("it is told of", || elsewhere() == ["Norte"]).await;
}

/// Catches: two organizations asked for while the list is on its way, and the
/// core staying in the first because its list arrived last.
#[tokio::test]
async fn the_last_organization_asked_for_wins_however_the_lists_arrive() {
    let rig = rig().await;
    let orgs = rig.answers.0.lock().unwrap()["GET /api/v1/organizations/"].1.clone();
    let follow = |org: &str| {
        let (core, org_id) = (rig.core.clone(), Some(org.to_string()));
        tokio::spawn(async move { core.comms_action(CommsAction::FollowOrg { org_id }).await })
    };
    let slow = rig.answers.held("GET /api/v1/organizations/", orgs.clone());
    let first = follow("o1");
    until("the first list is on its way", || slow.held() > 0).await;
    rig.answers.set("GET /api/v1/organizations/", orgs);
    follow("o2").await.unwrap().unwrap();
    slow.open();
    first.await.unwrap().unwrap();
    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o2"));
    assert_eq!(rig.core.counters().state().org_id.as_deref(), Some("o2"));
}

/// Catches: going on in the organization they were taken out of, when it was
/// the only one.
#[tokio::test]
async fn whoever_is_left_without_an_organization_is_in_none() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    rig.answers.set("GET /api/v1/organizations/", json!([]));
    rig.follow(None).await;
    assert_eq!(rig.core.orgs().state().current_org_id, None);
}

/// Catches: a channel made since the page opened shown as not followed; the
/// list that was on its way undoing what they have just pressed.
#[tokio::test]
async fn opening_a_channel_says_whether_it_is_followed() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    let follows = || rig.core.comms().following().is_some_and(|all| all.contains("a"));
    assert!(!follows());
    rig.answers.set("GET /api/v1/chat/following", json!(["a"]));
    rig.look(channel("a"), "o1").await.unwrap();
    until("it is followed", follows).await;

    let late = rig.answers.held("GET /api/v1/chat/following", json!(["a"]));
    rig.act(CommsAction::Look { at: CommsPlace::Elsewhere }).await.unwrap();
    rig.look(channel("a"), "o1").await.unwrap();
    until("the list is on its way", || late.held() > 0).await;
    rig.answers.set("GET /api/v1/chat/following", json!([]));
    rig.act(CommsAction::SetFollowing { space_id: "a".into(), on: false }).await.unwrap();
    late.open();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!follows());
}

/// Leaving and coming back in says «none» and then the same one again.
///
/// Catches: the one said first, slower, leaving the numbers of the rail in
/// what nobody asks for any more, whichever of the two it is.
#[tokio::test]
async fn the_numbers_are_of_the_last_organization_said() {
    for (before, first, last) in [(Some("o1"), None, Some("o1")), (None, Some("o1"), None)] {
        let rig = rig().await;
        if before.is_some() {
            rig.follow(before).await;
        }
        let orgs = rig.answers.0.lock().unwrap()["GET /api/v1/organizations/"].1.clone();
        let slow = rig.answers.held("GET /api/v1/organizations/", orgs);
        let (core, org_id) = (rig.core.clone(), first.map(str::to_string));
        let late = tokio::spawn(async move { core.comms_action(CommsAction::FollowOrg { org_id }).await });
        until("the list is on its way", || slow.held() > 0).await;
        rig.follow(last).await;
        slow.open();
        late.await.unwrap().unwrap();
        assert_eq!(rig.core.counters().state().org_id.as_deref(), last);
    }
}

/// Catches: a channel that could not be opened taking the core back to its
/// organization once the page is in another.
#[tokio::test]
async fn what_could_not_be_opened_does_not_bring_its_organization_back() {
    let rig = rig().await;
    rig.follow(Some("o1")).await;
    let spaces = "GET /api/v1/task-spaces/?orgId=o2";
    let there = rig.answers.0.lock().unwrap()[spaces].1.clone();
    rig.answers.fail(spaces, 503, "down");
    assert_ne!(code(rig.look(channel("z"), "o2").await), "not-found");
    rig.follow(Some("o1")).await;
    rig.answers.set(spaces, there);
    rig.act(CommsAction::CatchUp { after_cut: true }).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o1"));
    assert!(!rig.core.comms().state().on_screen);
}
