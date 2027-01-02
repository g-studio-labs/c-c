//! Private groups on screen, against a fake server that keeps one group.
//! Each test says the breakage it catches.

use std::sync::{Arc, Mutex};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, AnyWindowHandle, AppContext, Bounds, Entity, Point, SharedString, TestAppContext, WindowBounds, WindowOptions};
use serde_json::{json, Value};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, Request, Respond, ResponseTemplate};

use crate::backend::Backend;
use crate::group_work::GroupChange;
use crate::testing::{ok, sign_in, wait_until, FakeServer, Gate};
use crate::workspace::Workspace;

/// What the server holds of the group `g1`. Ana (u1) looks.
struct Group {
    inside: bool,
    /// Ids, the owner first.
    members: Vec<String>,
    name: String,
    exists: bool,
    /// Answer this to the next change.
    refuse: Option<(u16, &'static str)>,
    /// Keep the answer to the next change until the test lets it go.
    hold: Option<Gate>,
    /// The people of the organization cannot be read.
    people_fail: bool,
}

#[derive(Clone)]
struct Fake(Arc<Mutex<Group>>);

fn called(id: &str) -> &'static str {
    match id {
        "u1" => "Ana",
        "u2" => "Luis",
        "u3" => "Bea",
        _ => "Eva",
    }
}

fn refused(status: u16, code: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "success": false, "message": "raw", "error": code }))
}

fn line(id: &str, author: &str, body: &str, second: u32) -> Value {
    let at = format!("2026-01-05T15:00:{second:02}Z");
    json!({ "id": id, "conversationId": "g1", "authorUserId": author, "authorName": called(author), "body": body, "createdAt": at, "updatedAt": at, "reactions": [] })
}

impl Group {
    fn info(&self) -> Value {
        let members: Vec<Value> = self
            .members
            .iter()
            .enumerate()
            .map(|(at, id)| json!({ "userId": id, "username": called(id).to_lowercase(), "name": called(id), "addedById": "u1", "joinedAt": "2026-01-05T14:00:00Z", "owner": at == 0 }))
            .collect();
        json!({ "conversationId": "g1", "orgId": "o1", "kind": "group", "name": self.name, "createdAt": "2026-01-05T14:00:00Z", "members": members })
    }

    fn list(&self) -> Value {
        let pair = json!({ "conversationId": "c1", "orgId": "o1", "userId": "u2", "username": "luis", "name": "Luis", "unread": 0, "lastMessageAt": "2026-01-04T15:00:00Z", "lastBody": "hola", "lastAuthorId": "u1" });
        if !self.inside || !self.exists {
            return json!([pair]);
        }
        let group = json!({
            "conversationId": "g1", "orgId": "o1", "userId": "", "username": "", "kind": "group", "name": self.name, "memberCount": self.members.len(), "unread": 0,
            "lastMessageAt": "2026-01-05T15:00:05Z", "lastBody": "yo llevo", "lastAuthorId": "u2", "lastAuthorName": "Luis",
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
            return ok(group.list());
        }
        if route.starts_with("/c1") {
            return ok(json!([]));
        }
        if route != "/groups" && (!route.starts_with("/g1") || !group.inside) {
            return refused(404, "not-found");
        }
        let change = route == "/groups" || route.ends_with("/leave") || verb == "PATCH" || verb == "DELETE" || verb == "POST" && route == "/g1/members";
        let gate = if change { group.hold.take() } else { None };
        let held = |answer: ResponseTemplate| if let Some(gate) = &gate { gate.hold(answer) } else { answer };
        if change {
            if let Some((status, code)) = group.refuse.take() {
                return held(refused(status, code));
            }
        }
        held(match (verb, route.as_str()) {
            ("POST", "/groups") => {
                group.inside = true;
                group.exists = true;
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
            ("DELETE", route) => {
                let gone = route.trim_start_matches("/g1/members/").to_string();
                group.members.retain(|id| *id != gone);
                ok(group.info())
            }
            ("GET", "/g1/messages") => {
                let mut created = line("s0", "u2", "", 1);
                created["kind"] = json!("system");
                created["event"] = json!({ "action": "created", "people": [{ "id": "u1", "name": "Ana" }], "name": "Plan" });
                ok(json!([created, line("m1", "u3", "![foto](/api/v1/dm/g1/attachments/a1/raw)", 2), line("m2", "u2", "yo llevo", 5)]))
            }
            ("GET", route) if route.starts_with("/g1/attachments/") => refused(404, "not-found"),
            _ => ok(json!({})),
        })
    }
}

impl Fake {
    fn set(&self, change: impl FnOnce(&mut Group)) {
        change(&mut self.0.lock().unwrap());
    }

    /// The answer to the next change waits for the gate.
    fn hold(&self) -> Gate {
        let gate = Gate::default();
        self.set(|group| group.hold = Some(gate.clone()));
        gate
    }
}

fn server(change: impl FnOnce(&mut Group)) -> (FakeServer, Fake) {
    let server = FakeServer::start();
    let mut group = Group { inside: true, exists: true, members: vec!["u1".into(), "u2".into(), "u3".into()], name: "Plan".into(), refuse: None, hold: None, people_fail: false };
    change(&mut group);
    let fake = Fake(Arc::new(Mutex::new(group)));
    server.mount(Mock::given(path_regex("^/api/v1/dm/.*")).respond_with(fake.clone()));
    let get = |route: &str, data: Value| Mock::given(method("GET")).and(path(route.to_string())).respond_with(ok(data));
    server.mount(get("/api/v1/organizations/", json!([{ "id": "o1", "name": "Org", "slug": "o1", "role": "member", "memberCount": 4, "createdAt": "2026-06-09T12:00:00Z", "timezone": "" },
        { "id": "o2", "name": "Other", "slug": "o2", "role": "member", "memberCount": 4, "createdAt": "2026-06-10T12:00:00Z", "timezone": "" }])));
    server.mount(get("/api/v1/task-spaces/", json!([{ "id": "gen", "orgId": "o1", "name": "General", "color": "#888", "kind": "general", "folders": [], "lists": [], "people": [] },
        { "id": "a", "orgId": "o1", "name": "Product", "color": "#888", "folders": [], "lists": [], "people": [] }])));
    server.mount(get("/api/v1/task-spaces/gen/chat", json!([])));
    server.mount(get("/api/v1/docs/", json!({})));
    server.mount(get("/api/v1/tasks/", json!([])));
    server.mount(get("/api/v1/chat/latest", json!([])));
    server.mount(get("/api/v1/chat/unread", json!([])));
    server.mount(get("/api/v1/chat/following", json!([])));
    let people: Vec<Value> = ["u1", "u2", "u3", "u4"].iter().map(|id| json!({ "id": id, "username": called(id).to_lowercase(), "name": called(id) })).collect();
    let directory = fake.clone();
    server.mount(Mock::given(method("GET")).and(path("/api/v1/users/search")).respond_with(move |_: &Request| {
        if directory.0.lock().unwrap().people_fail { refused(500, "internal") } else { ok(json!(people)) }
    }));
    (server, fake)
}

fn open(server: &FakeServer, cx: &mut TestAppContext) -> AnyWindowHandle {
    open_with_workspace(server, cx).0
}

fn open_with_workspace(server: &FakeServer, cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Workspace>) {
    server.install(cx);
    sign_in(cx);
    let (window, workspace) = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Point::default(), size: size(px(1100.), px(760.)) })),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(window, cx))).expect("open test window")
    });
    wait_until(cx, "the tree arrives", |cx| on_screen(window, "tree-a", cx));
    click(window, "rail-comms", cx);
    wait_until(cx, "the list is painted", |cx| on_screen(window, "comms-direct-c1", cx));
    (window, workspace)
}

fn on_screen(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> bool {
    let id = SharedString::from(id.to_string());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

fn label(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> String {
    let id = SharedString::from(id.to_string());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).and_then(|found| found.label().map(str::to_string)).unwrap_or_default()
    })
    .unwrap()
}

/// On screen and not to be used.
fn inactive(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) -> bool {
    let id = SharedString::from(id.to_string());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.find(id).disabled() == Some(true)
    })
    .unwrap()
}

fn click(window: AnyWindowHandle, id: &str, cx: &mut TestAppContext) {
    let id = SharedString::from(id.to_string());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn type_in(window: AnyWindowHandle, field: &str, text: &str, cx: &mut TestAppContext) {
    let (field, text) = (SharedString::from(field.to_string()), text.to_string());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(field, cx);
        window.input(&text, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn press(window: AnyWindowHandle, key: &str, cx: &mut TestAppContext) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press(key, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn sent(server: &FakeServer, verb: &str, route: &str) -> Vec<Value> {
    server
        .requests()
        .iter()
        .filter(|request| request.method.as_str() == verb && request.url.path() == route)
        .map(|request| serde_json::from_slice(&request.body).unwrap_or_default())
        .collect()
}

fn open_group(window: AnyWindowHandle, cx: &mut TestAppContext) {
    click(window, "comms-direct-g1", cx);
    wait_until(cx, "the group is in front", |cx| on_screen(window, "thread-event-s0", cx));
}

fn open_sheet(window: AnyWindowHandle, cx: &mut TestAppContext) {
    open_group(window, cx);
    click(window, "conversation-members", cx);
    wait_until(cx, "the members arrive", |cx| on_screen(window, "group-member-u2", cx));
}

/// Into that organization, with its conversations already here.
fn switch_org(org_id: &'static str, window: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update(|cx| Backend::run(cx, move |core| async move { core.switch_org(org_id).await; }));
    wait_until(cx, "in the other organization", |cx| {
        cx.update(|cx| Backend::snapshot(cx).read(cx).comms.org_id.as_deref() == Some(org_id)) && on_screen(window, "comms-direct-c1", cx) == (org_id == "o1")
    });
}

/// Ana finds out from the server which groups she is in.
fn reread_list(cx: &mut TestAppContext) {
    cx.update(|cx| Backend::run(cx, |core| async move { core.counters().refresh().await }));
}

fn stop(cx: &mut TestAppContext) {
    cx.update(|cx| Backend::run(cx, |core| async move { core.stream().stop() }));
}

/// Breakages: a group painted like a pair (presence dot, no count, no people
/// button) or like a channel (guest call, follow, tabs); the line of cac in a
/// bubble or empty; a file from before one joined shown as a lost picture.
#[gpui_kit::test]
fn a_group_is_told_apart_in_the_list_and_inside(cx: &mut TestAppContext) {
    let (server, _) = server(|_| {});
    let window = open(&server, cx);
    assert_eq!(label(window, "comms-direct-g1", cx), "Plan");
    assert_eq!(label(window, "comms-direct-g1-members", cx), "3 miembros");
    assert_eq!(label(window, "comms-direct-g1-preview", cx), "Luis: yo llevo");
    assert!(!on_screen(window, "comms-direct-g1-presence", cx) && !on_screen(window, "comms-direct-c1-members", cx));
    assert!(on_screen(window, "comms-new-group", cx));

    open_group(window, cx);
    assert_eq!(label(window, "conversation-title", cx), "Plan");
    assert_eq!(label(window, "conversation-members", cx), "3 miembros");
    for id in ["conversation-presence", "conversation-guest-call", "conversation-follow", "thread-bubble-s0"] {
        assert!(!on_screen(window, id, cx), "{id} in a group");
    }
    assert_eq!(label(window, "thread-event-s0", cx), "Luis creó el grupo «Plan»");
    let failed = "thread-thumb-unavailable-/api/v1/dm/g1/attachments/a1/raw";
    wait_until(cx, "the file says why", |cx| on_screen(window, failed, cx));
    assert_eq!(label(window, failed, cx), "Este archivo no está disponible.");
    stop(cx);
}

/// Breakages: creating with somebody half typed left out; not saying who will
/// see it; a refusal that says nothing; Escape that creates; the new group not
/// put in front.
#[gpui_kit::test]
fn a_group_is_created_saying_who_will_see_it(cx: &mut TestAppContext) {
    let (server, _) = server(|group| group.exists = false);
    let window = open(&server, cx);
    wait_until(cx, "the server knows groups", |cx| on_screen(window, "comms-new-group", cx));

    click(window, "comms-new-group", cx);
    wait_until(cx, "the people arrive", |cx| on_screen(window, "group-person-u2", cx));
    assert!(!on_screen(window, "group-person-u1", cx), "offers oneself");
    press(window, "escape", cx);
    wait_until(cx, "Escape closes it", |cx| !on_screen(window, "new-group", cx));

    click(window, "comms-new-group", cx);
    wait_until(cx, "the people arrive again", |cx| on_screen(window, "group-person-u2", cx));
    click(window, "group-create", cx);
    assert_eq!(label(window, "group-problem", cx), "Ponle un nombre al grupo.");
    type_in(window, "group-name", "Viaje", cx);
    type_in(window, "group-search", "bea", cx);
    press(window, "enter", cx);
    assert!(on_screen(window, "group-chosen-u3", cx), "Enter with a name typed picks it");
    assert!(sent(&server, "POST", "/api/v1/dm/groups").is_empty(), "and does not create yet");
    assert_eq!(label(window, "group-audience", cx), "Solo lo verán quienes estén dentro: tú y Bea. Nadie más de la organización.");
    click(window, "group-person-u2", cx);
    assert_eq!(label(window, "group-audience", cx), "Solo lo verán quienes estén dentro: tú, Bea y Luis. Nadie más de la organización.");
    press(window, "enter", cx);
    wait_until(cx, "created and in front", |cx| !on_screen(window, "new-group", cx) && label(window, "conversation-title", cx) == "Viaje");
    assert_eq!(sent(&server, "POST", "/api/v1/dm/groups"), [json!({ "orgId": "o1", "name": "Viaje", "userIds": ["u3", "u2"] })]);
    stop(cx);
}

/// Breakages: offering to remove to whoever may not; removing without asking;
/// a refusal swallowed; Escape closing the sheet from rename; rename or add
/// not sent; the sheet showing who it had.
#[gpui_kit::test]
fn the_sheet_does_what_its_owner_may_and_says_what_is_refused(cx: &mut TestAppContext) {
    let (server, fake) = server(|group| group.refuse = Some((403, "not-the-group-owner")));
    let window = open(&server, cx);
    open_sheet(window, cx);
    assert!(on_screen(window, "group-owner-u1", cx) && !on_screen(window, "group-owner-u2", cx));
    assert!(on_screen(window, "group-remove-u2", cx) && !on_screen(window, "group-remove-u1", cx));

    click(window, "group-remove-u2", cx);
    assert!(on_screen(window, "group-ask", cx) && !on_screen(window, "group-sheet", cx), "the sheet shows around the question");
    press(window, "escape", cx);
    assert!(!on_screen(window, "group-ask", cx) && on_screen(window, "group-sheet", cx));
    assert!(sent(&server, "DELETE", "/api/v1/dm/g1/members/u2").is_empty());
    click(window, "group-remove-u2", cx);
    click(window, "group-ask-yes", cx);
    wait_until(cx, "the refusal is said", |cx| on_screen(window, "group-problem", cx));
    assert_eq!(label(window, "group-problem", cx), "Sólo quien administra el grupo puede quitar a otra persona.");
    click(window, "group-remove-u2", cx);
    click(window, "group-ask-yes", cx);
    wait_until(cx, "they are gone", |cx| !on_screen(window, "group-member-u2", cx));

    click(window, "group-rename", cx);
    press(window, "escape", cx);
    assert!(on_screen(window, "group-sheet", cx) && !on_screen(window, "group-rename-name", cx), "Escape steps back first");
    click(window, "group-rename", cx);
    type_in(window, "group-rename-name", " 2", cx);
    press(window, "enter", cx);
    wait_until(cx, "renamed", |cx| label(window, "group-sheet-title", cx) == "Plan 2");
    assert_eq!(sent(&server, "PATCH", "/api/v1/dm/g1"), [json!({ "name": "Plan 2" })]);

    click(window, "group-add", cx);
    assert!(on_screen(window, "group-person-u4", cx) && !on_screen(window, "group-person-u3", cx), "offers who is already in");
    click(window, "group-person-u4", cx);
    click(window, "group-add-confirm", cx);
    wait_until(cx, "added", |cx| on_screen(window, "group-member-u4", cx));
    assert_eq!(sent(&server, "POST", "/api/v1/dm/g1/members"), [json!({ "userIds": ["u4"] })]);

    press(window, "escape", cx);
    wait_until(cx, "Escape closes it", |cx| !on_screen(window, "group-sheet", cx));
    fake.0.lock().unwrap().members = vec!["u2".into(), "u1".into()];
    click(window, "conversation-members", cx);
    wait_until(cx, "somebody else owns it", |cx| on_screen(window, "group-owner-u2", cx));
    assert!(!on_screen(window, "group-remove-u2", cx), "offered to whoever does not own it");
    stop(cx);
}

/// Breakages: leaving without asking or without the warning of the owner;
/// staying in the sheet or in the conversation; saying one was taken out.
#[gpui_kit::test]
fn leaving_asks_and_goes_back_to_the_list(cx: &mut TestAppContext) {
    let (server, _) = server(|_| {});
    let window = open(&server, cx);
    open_sheet(window, cx);
    click(window, "group-leave", cx);
    assert!(on_screen(window, "group-ask-warning", cx), "the owner is not warned");
    click(window, "group-ask-yes", cx);
    wait_until(cx, "out", |cx| !on_screen(window, "group-sheet", cx) && !on_screen(window, "comms-direct-g1", cx));
    assert!(on_screen(window, "conversation-pick", cx) && !on_screen(window, "conversation-closed", cx));
    assert_eq!(sent(&server, "POST", "/api/v1/dm/g1/leave").len(), 1);
    stop(cx);
}

/// Breakages: being taken out and staying in front of the group or of its
/// sheet, or nothing being said.
#[gpui_kit::test]
fn being_taken_out_says_so(cx: &mut TestAppContext) {
    let (server, fake) = server(|group| group.refuse = Some((404, "not-found")));
    let window = open(&server, cx);
    open_sheet(window, cx);
    let gate = fake.hold();
    click(window, "group-rename", cx);
    press(window, "enter", cx);
    wait_until(cx, "it is on its way", |_| gate.held() == 1);
    // Only now: a read of the group before the click would take the sheet away.
    fake.set(|group| group.inside = false);
    gate.open();
    wait_until(cx, "told", |cx| on_screen(window, "conversation-closed", cx));
    assert_eq!(label(window, "conversation-closed", cx), "Ya no estás en este grupo.");
    assert!(!on_screen(window, "group-sheet", cx) && !on_screen(window, "comms-direct-g1", cx));
    stop(cx);
}

/// Breakage: whoever is taken out with the sheet closed and a change on its way
/// being told twice, in the conversation and in a notice.
#[gpui_kit::test]
fn being_taken_out_during_a_change_is_said_once(cx: &mut TestAppContext) {
    let (server, fake) = server(|group| group.refuse = Some((404, "not-found")));
    let (window, workspace) = open_with_workspace(&server, cx);
    open_sheet(window, cx);
    let gate = fake.hold();
    click(window, "group-rename", cx);
    press(window, "enter", cx);
    wait_until(cx, "it is on its way", |_| gate.held() == 1);
    press(window, "escape", cx);
    press(window, "escape", cx);
    assert!(!on_screen(window, "group-sheet", cx) && on_screen(window, "conversation-members", cx));
    fake.set(|group| group.inside = false);
    gate.open();
    let work = cx.update(|cx| workspace.read(cx).comms.read(cx).group_work.clone());
    wait_until(cx, "told", |cx| on_screen(window, "conversation-closed", cx) && !cx.update(|cx| work.read(cx).is_changing("g1")));
    assert!(!on_screen(window, "group-notice", cx), "said twice");
    stop(cx);
}

/// Breakages: a removal confirmed while another is on its way, lost without a
/// word; the same change sent twice; what cannot be done yet looking as if it
/// could; a group left unable to change once it was answered.
#[gpui_kit::test]
fn a_group_changes_one_thing_at_a_time(cx: &mut TestAppContext) {
    let (server, fake) = server(|_| {});
    let (window, workspace) = open_with_workspace(&server, cx);
    open_sheet(window, cx);
    let gate = fake.hold();
    click(window, "group-remove-u2", cx);
    click(window, "group-ask-yes", cx);
    wait_until(cx, "it is on its way", |_| gate.held() == 1);
    for id in ["group-remove-u2", "group-remove-u3", "group-rename", "group-leave", "group-add"] {
        assert!(inactive(window, id, cx), "{id} looks usable");
    }
    click(window, "group-remove-u3", cx);
    assert!(!on_screen(window, "group-ask", cx), "asks for what it will not send");
    let work = cx.update(|cx| workspace.read(cx).comms.read(cx).group_work.clone());
    let again = cx.update(|cx| work.update(cx, |work, cx| work.change("g1".into(), GroupChange::Leave, cx)));
    assert!(again.is_none(), "two changes of a group at once");

    gate.open();
    wait_until(cx, "the first is out", |cx| !on_screen(window, "group-member-u2", cx) && !inactive(window, "group-remove-u3", cx));
    click(window, "group-remove-u3", cx);
    click(window, "group-ask-yes", cx);
    wait_until(cx, "and the second", |cx| !on_screen(window, "group-member-u3", cx));
    assert_eq!((sent(&server, "DELETE", "/api/v1/dm/g1/members/u2").len(), sent(&server, "DELETE", "/api/v1/dm/g1/members/u3").len()), (1, 1));
    assert!(sent(&server, "POST", "/api/v1/dm/g1/leave").is_empty());
    stop(cx);
}

/// Breakages: the answer of one request closing the field being written for
/// another; a name sent twice with Enter; the refusal of what was left behind
/// told as if it were of the screen in front.
#[gpui_kit::test]
fn an_answer_is_of_the_request_that_asked(cx: &mut TestAppContext) {
    let (server, fake) = server(|_| {});
    let (window, workspace) = open_with_workspace(&server, cx);
    open_sheet(window, cx);

    click(window, "group-rename", cx);
    let work = cx.update(|cx| workspace.read(cx).comms.read(cx).group_work.clone());
    cx.update(|cx| work.update(cx, |work, cx| work.change("another".into(), GroupChange::Leave, cx)));
    wait_until(cx, "the other group answers", |cx| !cx.update(|cx| work.read(cx).is_changing("another")));
    assert!(on_screen(window, "group-rename-name", cx), "thrown out of the field by another answer");

    let gate = fake.hold();
    fake.set(|group| group.refuse = Some((500, "internal")));
    type_in(window, "group-rename-name", " 2", cx);
    press(window, "enter", cx);
    wait_until(cx, "the name is on its way", |_| gate.held() == 1);
    press(window, "enter", cx);
    assert!(inactive(window, "group-rename-save", cx) && on_screen(window, "group-busy", cx));
    press(window, "escape", cx);
    assert!(on_screen(window, "group-member-u2", cx), "Escape no longer steps back");
    assert!(inactive(window, "group-rename", cx));
    gate.open();
    wait_until(cx, "the refusal is said", |cx| on_screen(window, "group-problem", cx));
    let said = label(window, "group-problem", cx);
    assert!(said.starts_with("Cambiar el nombre: Plan 2. "), "{said}");
    assert!(!on_screen(window, "group-notice", cx), "said twice");
    assert_eq!(sent(&server, "PATCH", "/api/v1/dm/g1").len(), 1);

    // In its own screen it is said alone, and what was written is still there.
    fake.set(|group| group.refuse = Some((403, "not-the-group-owner")));
    click(window, "group-rename", cx);
    assert!(!on_screen(window, "group-problem", cx), "an old refusal over a new name");
    type_in(window, "group-rename-name", " 3", cx);
    press(window, "enter", cx);
    wait_until(cx, "refused here", |cx| on_screen(window, "group-problem", cx));
    assert_eq!(label(window, "group-problem", cx), "Sólo quien administra el grupo puede quitar a otra persona.");
    press(window, "enter", cx);
    wait_until(cx, "sent as it was", |cx| label(window, "group-sheet-title", cx) == "Plan 3");
    stop(cx);
}

/// Breakages: a failure nobody is told because the sheet was closed; one told
/// twice, or without saying what failed; a sheet opened again that does not
/// know something is on its way.
#[gpui_kit::test]
fn what_fails_after_closing_the_sheet_is_said_in_a_notice(cx: &mut TestAppContext) {
    let (server, fake) = server(|group| group.refuse = Some((403, "not-the-group-owner")));
    let window = open(&server, cx);
    open_sheet(window, cx);
    let gate = fake.hold();
    click(window, "group-remove-u2", cx);
    click(window, "group-ask-yes", cx);
    wait_until(cx, "it is on its way", |_| gate.held() == 1);
    press(window, "escape", cx);
    assert!(!on_screen(window, "group-sheet", cx) && !on_screen(window, "group-notice", cx));
    click(window, "conversation-members", cx);
    assert!(inactive(window, "group-remove-u3", cx), "opened again, it forgot what was on its way");
    press(window, "escape", cx);
    gate.open();
    wait_until(cx, "the notice", |cx| on_screen(window, "group-notice", cx));
    assert_eq!(label(window, "group-notice", cx), "Plan · Quitar: Luis. Sólo quien administra el grupo puede quitar a otra persona.");

    // The sheet says it instead, and once read there it is over.
    click(window, "conversation-members", cx);
    assert!(!on_screen(window, "group-notice", cx), "said twice");
    assert_eq!(label(window, "group-problem", cx), "Quitar: Luis. Sólo quien administra el grupo puede quitar a otra persona.");
    press(window, "escape", cx);
    assert!(!on_screen(window, "group-notice", cx), "said again");

    let gate = fake.hold();
    fake.set(|group| group.refuse = Some((500, "internal")));
    click(window, "conversation-members", cx);
    click(window, "group-leave", cx);
    click(window, "group-ask-yes", cx);
    wait_until(cx, "leaving", |_| gate.held() == 1);
    press(window, "escape", cx);
    gate.open();
    wait_until(cx, "the notice of leaving", |cx| label(window, "group-notice", cx).starts_with("Plan · Salir del grupo. "));
    click(window, "group-notice-close", cx);
    assert!(!on_screen(window, "group-notice", cx));
    stop(cx);
}

/// Breakages: closing the dialog and losing what was being created, its
/// failure or what was written; two equal groups from asking twice; the group
/// taking the place of what one went on to read.
#[gpui_kit::test]
fn a_group_being_created_outlives_its_dialog(cx: &mut TestAppContext) {
    let (server, fake) = server(|group| {
        group.exists = false;
        group.refuse = Some((500, "internal"));
    });
    let (window, workspace) = open_with_workspace(&server, cx);
    wait_until(cx, "the server knows groups", |cx| on_screen(window, "comms-new-group", cx));
    click(window, "comms-direct-c1", cx);
    wait_until(cx, "reading Luis", |cx| label(window, "conversation-title", cx) == "Luis");

    let gate = fake.hold();
    click(window, "comms-new-group", cx);
    wait_until(cx, "the people arrive", |cx| on_screen(window, "group-person-u2", cx));
    type_in(window, "group-name", "Viaje", cx);
    click(window, "group-person-u3", cx);
    click(window, "group-create", cx);
    wait_until(cx, "it is on its way", |_| gate.held() == 1);
    assert!(inactive(window, "group-create", cx));
    click(window, "group-person-u2", cx);
    assert!(!on_screen(window, "group-chosen-u2", cx), "somebody added to what was already sent");
    press(window, "escape", cx);
    assert!(!on_screen(window, "new-group", cx));
    click(window, "comms-new-group", cx);
    assert!(inactive(window, "group-create", cx) && on_screen(window, "group-chosen-u3", cx), "opened again, it is empty or ready to send twice");
    click(window, "group-create", cx);
    let work = cx.update(|cx| workspace.read(cx).comms.read(cx).group_work.clone());
    let again = cx.update(|cx| work.update(cx, |work, cx| work.create("o1".into(), "Viaje".into(), Vec::new(), cx)));
    assert!(again.is_none(), "two at once");
    press(window, "escape", cx);
    gate.open();
    wait_until(cx, "the notice", |cx| label(window, "group-notice", cx).starts_with("Nuevo grupo: Viaje. "));
    assert_eq!(sent(&server, "POST", "/api/v1/dm/groups").len(), 1);

    // What was written is still there, and sent again it is created; whoever
    // closed the dialog goes on reading what they were.
    let gate = fake.hold();
    click(window, "comms-new-group", cx);
    assert!(!on_screen(window, "group-notice", cx) && on_screen(window, "group-problem", cx));
    click(window, "group-create", cx);
    wait_until(cx, "on its way again", |_| gate.held() == 1);
    press(window, "escape", cx);
    gate.open();
    wait_until(cx, "in the list", |cx| label(window, "comms-direct-g1", cx) == "Viaje" && !cx.update(|cx| work.read(cx).is_creating("o1")));
    assert_eq!(label(window, "conversation-title", cx), "Luis", "taken from what one was reading");
    let wanted = json!({ "orgId": "o1", "name": "Viaje", "userIds": ["u3"] });
    assert_eq!(sent(&server, "POST", "/api/v1/dm/groups"), [wanted.clone(), wanted]);
    click(window, "comms-new-group", cx);
    assert!(!on_screen(window, "group-chosen-u3", cx), "the one already created is offered again");
    stop(cx);
}

/// Breakages: «nobody else in the organization» when its people could not be
/// read; no way to ask again.
#[gpui_kit::test]
fn people_that_could_not_be_read_are_not_nobody(cx: &mut TestAppContext) {
    let (server, fake) = server(|group| group.people_fail = true);
    let window = open(&server, cx);
    wait_until(cx, "the server knows groups", |cx| on_screen(window, "comms-new-group", cx));
    for (opener, nobody, somebody, dialog) in [
        ("comms-new-conversation", "new-conversation-nobody", "new-conversation-u2", "new-conversation"),
        ("comms-new-group", "group-nobody", "group-person-u2", "new-group"),
    ] {
        click(window, opener, cx);
        wait_until(cx, "it is said", |cx| on_screen(window, "people-failed", cx));
        assert!(!on_screen(window, nobody, cx));
        press(window, "escape", cx);
        assert!(!on_screen(window, dialog, cx));
        if dialog == "new-group" {
            click(window, opener, cx);
            wait_until(cx, "it is said again", |cx| on_screen(window, "people-failed", cx));
            fake.set(|group| group.people_fail = false);
            click(window, "people-retry", cx);
            wait_until(cx, "the people arrive", |cx| on_screen(window, somebody, cx) && !on_screen(window, "people-failed", cx));
        }
    }
    stop(cx);
}

/// Breakage: in the quick view of the bell, a file from before one joined
/// shown as if it were still coming, or as one that was lost.
#[gpui_kit::test]
fn the_quick_view_says_that_a_file_is_not_available(cx: &mut TestAppContext) {
    let (server, _) = server(|_| {});
    let row = json!({ "id": "n1", "orgId": "o1", "kind": "dm:message", "title": "Plan", "body": "", "link": "/dm?c=g1", "createdAt": "2026-01-05T15:00:02Z", "groupKey": "dm:g1", "groupLabel": "Plan" });
    server.mount(Mock::given(method("GET")).and(path("/api/v1/notifications/")).respond_with(ok(json!({ "items": [row], "unread": 1, "groups": [] }))));
    let window = open(&server, cx);
    wait_until(cx, "the group is known", |cx| on_screen(window, "comms-direct-g1", cx));
    click(window, "notifications-bell", cx);
    wait_until(cx, "the bell", |cx| on_screen(window, "inbox-row-n1", cx));
    click(window, "inbox-row-n1", cx);
    let file = "/api/v1/dm/g1/attachments/a1/raw";
    let thumb = format!("inbox-quick-thumb-unavailable-{file}");
    wait_until(cx, "the file says why", |cx| label(window, &thumb, cx) == "Este archivo no está disponible.");
    click(window, &format!("inbox-quick-picture-{file}"), cx);
    assert_eq!(label(window, "inbox-quick-viewer-unavailable", cx), "Este archivo no está disponible.");
    stop(cx);
}

/// Breakages: the failure of one organization, with the names of its group and
/// its people, said in another; the same one never said on coming back; being
/// taken out while in another told twice on coming back.
#[gpui_kit::test]
fn a_failure_waits_for_its_organization(cx: &mut TestAppContext) {
    let (server, fake) = server(|group| group.refuse = Some((403, "not-the-group-owner")));
    let (window, workspace) = open_with_workspace(&server, cx);
    let work = cx.update(|cx| workspace.read(cx).comms.read(cx).group_work.clone());
    let answered = |cx: &mut TestAppContext| !cx.update(|cx| work.read(cx).is_changing("g1"));
    open_sheet(window, cx);
    let gate = fake.hold();
    click(window, "group-remove-u2", cx);
    click(window, "group-ask-yes", cx);
    wait_until(cx, "it is on its way", |_| gate.held() == 1);
    press(window, "escape", cx);
    switch_org("o2", window, cx);
    gate.open();
    wait_until(cx, "it failed", answered);
    assert!(!on_screen(window, "group-notice", cx), "said in another organization");
    switch_org("o1", window, cx);
    let said = "Plan · Quitar: Luis. Sólo quien administra el grupo puede quitar a otra persona.";
    wait_until(cx, "said in its own", |cx| label(window, "group-notice", cx) == said);
    switch_org("o2", window, cx);
    assert!(!on_screen(window, "group-notice", cx), "it followed to the other one");
    switch_org("o1", window, cx);
    wait_until(cx, "still unread", |cx| on_screen(window, "group-notice", cx));
    click(window, "group-notice-close", cx);

    open_sheet(window, cx);
    let gate = fake.hold();
    fake.set(|group| group.refuse = Some((404, "not-found")));
    click(window, "group-rename", cx);
    press(window, "enter", cx);
    wait_until(cx, "the name is on its way", |_| gate.held() == 1);
    press(window, "escape", cx);
    press(window, "escape", cx);
    switch_org("o2", window, cx);
    fake.set(|group| group.inside = false);
    gate.open();
    wait_until(cx, "taken out", answered);
    assert!(!on_screen(window, "group-notice", cx), "taken out of a group of another organization");
    switch_org("o1", window, cx);
    wait_until(cx, "told", |cx| on_screen(window, "conversation-closed", cx));
    assert!(!on_screen(window, "group-notice", cx), "said twice");
    stop(cx);
}

/// Breakages: a group that failed to be created in one organization said in
/// another, offered there, or created in the one in front.
#[gpui_kit::test]
fn a_group_is_created_in_the_organization_it_was_written_in(cx: &mut TestAppContext) {
    let (server, fake) = server(|group| {
        group.exists = false;
        group.refuse = Some((500, "internal"));
    });
    let (window, workspace) = open_with_workspace(&server, cx);
    let work = cx.update(|cx| workspace.read(cx).comms.read(cx).group_work.clone());
    let answered = |cx: &mut TestAppContext| !cx.update(|cx| work.read(cx).is_creating("o1"));
    wait_until(cx, "the server knows groups", |cx| on_screen(window, "comms-new-group", cx));
    let gate = fake.hold();
    click(window, "comms-new-group", cx);
    wait_until(cx, "the people arrive", |cx| on_screen(window, "group-person-u3", cx));
    type_in(window, "group-name", "Viaje", cx);
    click(window, "group-person-u3", cx);
    click(window, "group-create", cx);
    wait_until(cx, "it is on its way", |_| gate.held() == 1);
    press(window, "escape", cx);
    switch_org("o2", window, cx);
    gate.open();
    wait_until(cx, "it failed", answered);
    assert!(!on_screen(window, "group-notice", cx), "said in another organization");
    wait_until(cx, "groups here too", |cx| on_screen(window, "comms-new-group", cx));
    click(window, "comms-new-group", cx);
    assert!(on_screen(window, "new-group", cx) && !on_screen(window, "group-chosen-u3", cx), "offered in another organization");
    press(window, "escape", cx);
    switch_org("o1", window, cx);
    wait_until(cx, "said in its own", |cx| label(window, "group-notice", cx).starts_with("Nuevo grupo: Viaje. "));

    // As if «Crear» were pressed just as the organization changes.
    switch_org("o2", window, cx);
    let bea = cx.update(|cx| work.read(cx).new_group("o1").unwrap().people.clone());
    cx.update(|cx| work.update(cx, |work, cx| work.create("o1".into(), "Viaje".into(), bea, cx)));
    wait_until(cx, "created", answered);
    let wanted = json!({ "orgId": "o1", "name": "Viaje", "userIds": ["u3"] });
    assert_eq!(sent(&server, "POST", "/api/v1/dm/groups"), [wanted.clone(), wanted]);
    stop(cx);
}

/// A new name for `g1` from its sheet, held, with Luis in front meanwhile.
fn rename_and_read_luis(window: AnyWindowHandle, fake: &Fake, cx: &mut TestAppContext) -> Gate {
    let gate = fake.hold();
    click(window, "group-rename", cx);
    press(window, "enter", cx);
    wait_until(cx, "it is on its way", |_| gate.held() == 1);
    press(window, "escape", cx);
    press(window, "escape", cx);
    click(window, "comms-direct-c1", cx);
    wait_until(cx, "reading Luis", |cx| label(window, "conversation-title", cx) == "Luis");
    gate
}

/// Breakages: a failure with the name of a group one is no longer in, kept
/// until it is closed by hand or said again on being back in it; a change lost
/// without a word because one was taken out while reading something else.
#[gpui_kit::test]
fn a_failure_goes_with_the_group(cx: &mut TestAppContext) {
    let (server, fake) = server(|group| group.refuse = Some((500, "internal")));
    let (window, workspace) = open_with_workspace(&server, cx);
    let work = cx.update(|cx| workspace.read(cx).comms.read(cx).group_work.clone());
    open_sheet(window, cx);
    rename_and_read_luis(window, &fake, cx).open();
    wait_until(cx, "the notice", |cx| label(window, "group-notice", cx).starts_with("Plan · Cambiar el nombre: Plan. "));
    fake.set(|group| group.inside = false);
    reread_list(cx);
    wait_until(cx, "out of the list", |cx| !on_screen(window, "comms-direct-g1", cx));
    // The list is read from the core; the notice goes when its change is heard.
    wait_until(cx, "the notice goes with the group", |cx| !on_screen(window, "group-notice", cx));

    fake.set(|group| group.inside = true);
    reread_list(cx);
    wait_until(cx, "back in the list", |cx| on_screen(window, "comms-direct-g1", cx));
    open_sheet(window, cx);
    assert!(!on_screen(window, "group-problem", cx), "an old failure on being back");

    fake.set(|group| group.refuse = Some((404, "not-found")));
    let gate = rename_and_read_luis(window, &fake, cx);
    fake.set(|group| group.inside = false);
    gate.open();
    wait_until(cx, "answered", |cx| !cx.update(|cx| work.read(cx).is_changing("g1")));
    wait_until(cx, "why it was not done", |cx| label(window, "group-notice", cx) == "Plan · Cambiar el nombre: Plan. Ya no estás en ese grupo.");
    stop(cx);
}

/// Breakages: «you are not in that group any more» left on screen, or said in
/// its sheet, once one is in it again; not said while it is true.
#[gpui_kit::test]
fn being_out_is_not_said_once_one_is_back(cx: &mut TestAppContext) {
    let (server, fake) = server(|group| group.refuse = Some((404, "not-found")));
    let window = open(&server, cx);
    open_sheet(window, cx);
    let gate = rename_and_read_luis(window, &fake, cx);
    fake.set(|group| group.inside = false);
    gate.open();
    wait_until(cx, "why it was not done", |cx| label(window, "group-notice", cx) == "Plan · Cambiar el nombre: Plan. Ya no estás en ese grupo.");

    fake.set(|group| group.inside = true);
    reread_list(cx);
    wait_until(cx, "back in the list", |cx| on_screen(window, "comms-direct-g1", cx));
    wait_until(cx, "it is not true any more", |cx| !on_screen(window, "group-notice", cx));
    open_sheet(window, cx);
    assert!(!on_screen(window, "group-problem", cx), "said among its members");
    stop(cx);
}

/// Breakages: on opening again a group that failed, what was sent instead of
/// what was last written: the name, who was clicked or who was picked with Enter.
#[gpui_kit::test]
fn a_failed_group_comes_back_as_last_written(cx: &mut TestAppContext) {
    let (server, _) = server(|group| {
        group.exists = false;
        group.refuse = Some((500, "internal"));
    });
    let window = open(&server, cx);
    wait_until(cx, "the server knows groups", |cx| on_screen(window, "comms-new-group", cx));
    let reopen = |cx: &mut TestAppContext| {
        press(window, "escape", cx);
        assert!(!on_screen(window, "new-group", cx));
        click(window, "comms-new-group", cx);
    };
    click(window, "comms-new-group", cx);
    wait_until(cx, "the people arrive", |cx| on_screen(window, "group-person-u2", cx));
    type_in(window, "group-name", "Viaje", cx);
    click(window, "group-person-u3", cx);
    click(window, "group-create", cx);
    wait_until(cx, "it failed", |cx| on_screen(window, "group-problem", cx));

    click(window, "group-person-u2", cx);
    reopen(cx);
    assert!(on_screen(window, "group-chosen-u2", cx), "who was clicked is lost");
    type_in(window, "group-search", "eva", cx);
    press(window, "enter", cx);
    reopen(cx);
    assert!(on_screen(window, "group-chosen-u4", cx), "who was picked with Enter is lost");
    type_in(window, "group-name", " 2", cx);
    reopen(cx);
    click(window, "group-create", cx);
    wait_until(cx, "created", |cx| !on_screen(window, "new-group", cx));
    let posts = sent(&server, "POST", "/api/v1/dm/groups");
    assert_eq!(posts.last().unwrap(), &json!({ "orgId": "o1", "name": "Viaje 2", "userIds": ["u3", "u2", "u4"] }));
    stop(cx);
}
