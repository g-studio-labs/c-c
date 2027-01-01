//! Private groups on screen, against a fake server that keeps one group.
//! Each test says the breakage it catches.

use std::sync::{Arc, Mutex};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{px, size, AnyWindowHandle, AppContext, Bounds, Point, SharedString, TestAppContext, WindowBounds, WindowOptions};
use serde_json::{json, Value};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, Request, Respond, ResponseTemplate};

use crate::backend::Backend;
use crate::testing::{ok, sign_in, wait_until, FakeServer};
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
        if change {
            if let Some((status, code)) = group.refuse.take() {
                return refused(status, code);
            }
        }
        match (verb, route.as_str()) {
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
        }
    }
}

fn server(change: impl FnOnce(&mut Group)) -> (FakeServer, Fake) {
    let server = FakeServer::start();
    let mut group = Group { inside: true, exists: true, members: vec!["u1".into(), "u2".into(), "u3".into()], name: "Plan".into(), refuse: None };
    change(&mut group);
    let fake = Fake(Arc::new(Mutex::new(group)));
    server.mount(Mock::given(path_regex("^/api/v1/dm/.*")).respond_with(fake.clone()));
    let get = |route: &str, data: Value| Mock::given(method("GET")).and(path(route.to_string())).respond_with(ok(data));
    server.mount(get("/api/v1/organizations/", json!([{ "id": "o1", "name": "Org", "slug": "o1", "role": "member", "memberCount": 4, "createdAt": "2026-06-09T12:00:00Z", "timezone": "" }])));
    server.mount(get("/api/v1/task-spaces/", json!([{ "id": "gen", "orgId": "o1", "name": "General", "color": "#888", "kind": "general", "folders": [], "lists": [], "people": [] },
        { "id": "a", "orgId": "o1", "name": "Product", "color": "#888", "folders": [], "lists": [], "people": [] }])));
    server.mount(get("/api/v1/task-spaces/gen/chat", json!([])));
    server.mount(get("/api/v1/docs/", json!({})));
    server.mount(get("/api/v1/tasks/", json!([])));
    server.mount(get("/api/v1/chat/latest", json!([])));
    server.mount(get("/api/v1/chat/unread", json!([])));
    server.mount(get("/api/v1/chat/following", json!([])));
    let people: Vec<Value> = ["u1", "u2", "u3", "u4"].iter().map(|id| json!({ "id": id, "username": called(id).to_lowercase(), "name": called(id) })).collect();
    server.mount(get("/api/v1/users/search", json!(people)));
    (server, fake)
}

fn open(server: &FakeServer, cx: &mut TestAppContext) -> AnyWindowHandle {
    server.install(cx);
    sign_in(cx);
    let window = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin: Point::default(), size: size(px(1100.), px(760.)) })),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(window, cx))).expect("open test window").0
    });
    wait_until(cx, "the tree arrives", |cx| on_screen(window, "tree-a", cx));
    click(window, "rail-comms", cx);
    wait_until(cx, "the list is painted", |cx| on_screen(window, "comms-direct-c1", cx));
    window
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
    assert!(on_screen(window, "group-ask", cx));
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
    let (server, fake) = server(|_| {});
    let window = open(&server, cx);
    open_sheet(window, cx);
    fake.0.lock().unwrap().inside = false;
    click(window, "group-rename", cx);
    press(window, "enter", cx);
    wait_until(cx, "told", |cx| on_screen(window, "conversation-closed", cx));
    assert_eq!(label(window, "conversation-closed", cx), "Ya no estás en este grupo.");
    assert!(!on_screen(window, "group-sheet", cx) && !on_screen(window, "comms-direct-g1", cx));
    stop(cx);
}
