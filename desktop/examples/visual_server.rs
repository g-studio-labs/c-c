//! The fake backend `scripts/visual-pass.sh` points the desktop app at.
//!
//! Same wiremock the window tests use, but as a process: it listens on the port
//! given as the first argument, serves one organization in shadow mode with a
//! request of every class, an authority map, a task and "Mi trabajo", and runs
//! until it is killed. Any person may sign in with whatever tokens: it never
//! checks them.

use std::net::TcpListener;
use std::time::Duration;

use serde_json::{json, Value};
use wiremock::matchers::{method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A uuid, like the real ones: the app takes anything else for a ref and asks `tasks/by-ref/…`.
const TASK_ID: &str = "7b1f3c2e-5a4d-4e8b-9c6a-1d2e3f4a5b6c";

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data }))
}

fn get(route: &str) -> wiremock::MockBuilder {
    Mock::given(method("GET")).and(path(route.to_string()))
}

fn request(code: &str, kind: &str, class: Option<u8>, to: (&str, &str), mine: bool, body: Value) -> Value {
    let mut item = json!({
        "id": format!("id-{code}"), "code": code, "orgId": "o1", "kind": kind, "summary": format!("Summary of {code}"), "body": body,
        "version": 1, "status": "open", "requestedOf": { "id": to.0, "name": to.1 }, "requestedBy": { "id": "bot", "name": "Agente" }, "via": "mcp",
        "task": { "id": TASK_ID, "ref": "demo-1", "title": "Ship the backend", "priority": "high", "status": "in_progress", "link": format!("/tasks?task={TASK_ID}") },
        "createdAt": "2026-11-24T10:00:00Z", "updatedAt": "2026-11-24T10:00:00Z", "canAnswer": mine, "link": format!("/requests?open={code}"),
    });
    if let Some(class) = class {
        item["action"] = json!(format!("demo.class{class}"));
        item["surface"] = json!("demo:surface");
        item["class"] = json!(class);
        item["ruleId"] = json!("r1");
        item["context"] = json!({ "why": "Goes out to the client", "checked": "Yesterday's thread", "ifYes": "It is published today", "ifNo": "It stays a draft" });
    }
    item
}

fn main() {
    tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap().block_on(run());
}

async fn run() {
    let port = std::env::args().nth(1).expect("usage: visual_server <port>");
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("port in use");
    let server = MockServer::builder().listener(listener).start().await;

    let org = json!({ "id": "o1", "name": "Demo Org", "slug": "demo", "role": "admin", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z", "timezone": "", "defaultInviteRole": "member" });
    let space = json!({
        "id": "a", "orgId": "o1", "name": "Product", "color": "#20D9E8",
        "folders": [{ "id": "f-a", "name": "Folder", "folders": [], "lists": [{ "id": "in-a", "name": "In folder", "openCount": 2, "taskCount": 2 }] }],
        "lists": [{ "id": "l-a", "name": "Pending", "openCount": 3, "taskCount": 5 }], "people": [],
    });
    let mut task: Value = serde_json::from_str(include_str!("../../core/tests/fixtures/open_task.json")).unwrap();
    task["id"] = json!(TASK_ID);
    task["spaceId"] = json!("a");
    task["spaceName"] = json!("Product");
    task["listId"] = json!("l-a");
    let mut detail: Value = serde_json::from_str(include_str!("../../core/tests/fixtures/task_detail.json")).unwrap();
    detail["task"]["id"] = json!(TASK_ID);
    let mut column = detail["status"].clone();
    column["listId"] = detail["task"]["listId"].clone();

    let ana = ("u1", "Ana Ruiz");
    let mine = vec![
        request("req-1", "approve_message", Some(4), ana, true, json!({ "draft": "Hello team", "destination": "Basecamp" })),
        request("req-2", "decide", Some(3), ana, true, json!({ "question": "Which one?", "options": [{ "label": "A", "consequence": "fast" }] })),
        request("req-3", "test", Some(2), ana, true, json!({ "url": "https://staging.example.com", "steps": ["Sign in"], "expected": "07:30" })),
        request("req-4", "test", Some(1), ana, true, json!({ "url": "https://staging.example.com", "steps": ["Sign in"], "expected": "07:30" })),
        request("req-5", "test", None, ana, true, json!({ "url": "https://staging.example.com", "steps": ["Sign in"], "expected": "07:30" })),
    ];
    let mut team = mine.clone();
    team.push(request("req-6", "decide", Some(4), ("u2", "Luis"), false, json!({ "question": "Which?", "options": [{ "label": "A", "consequence": "fast" }] })));

    let list = |scope: &str, status: &str| get("/api/v1/requests").and(query_param("scope", scope.to_string())).and(query_param("status", status.to_string()));
    let mocks = vec![
        get("/api/v1/organizations/").respond_with(ok(json!([org]))),
        get("/api/v1/organizations/o1/members").respond_with(ok(json!([
            { "userId": "u1", "username": "ana", "name": "Ana Ruiz", "email": "ana@example.test", "role": "admin", "lastSeenAt": null },
            { "userId": "u2", "username": "luis", "name": "Luis", "email": "luis@example.test", "role": "member" },
        ]))),
        get("/api/v1/organizations/o1/invitations").respond_with(ok(json!([]))),
        get("/api/v1/organizations/o1/meetings/").respond_with(ok(json!([]))),
        get("/api/v1/report-projects/").respond_with(ok(json!([]))),
        get("/api/v1/task-spaces/").respond_with(ok(json!([space]))),
        get("/api/v1/docs/").respond_with(ok(json!({}))),
        get("/api/v1/tasks/").respond_with(ok(json!([task]))),
        get(&format!("/api/v1/tasks/{TASK_ID}")).respond_with(ok(detail)),
        Mock::given(method("GET")).and(path_regex("^/api/v1/task-lists/[^/]+/statuses$")).respond_with(ok(json!([column]))),
        list("team", "open").respond_with(ok(Value::Array(team))),
        list("mine", "open").respond_with(ok(Value::Array(mine))),
        list("mine", "closed").respond_with(ok(json!([]))),
        list("team", "closed").respond_with(ok(json!([]))),
        get("/api/v1/chat/following").respond_with(ok(json!([]))),
        get("/api/v1/chat/latest").respond_with(ok(json!([]))),
        get("/api/v1/chat/unread").respond_with(ok(json!([]))),
        get("/api/v1/dm/").respond_with(ok(json!([]))),
        get("/api/v1/invitations/").respond_with(ok(json!([]))),
        get("/api/v1/notifications/").respond_with(ok(json!([]))),
        get("/api/v1/servers/").respond_with(ok(json!([]))),
        get("/api/v1/posts").respond_with(ok(json!({ "posts": [], "nextCursor": null }))),
        get("/api/v1/authority/mode").respond_with(ok(json!({ "mode": "shadow" }))),
        get("/api/v1/authority/rules").respond_with(ok(json!([
            { "id": "r1", "action": "demo.class4", "surface": "demo:*", "class": 4, "locked": true, "promotable": true, "ownerKind": "users", "fallbackAfterMinutes": 0, "source": "R-1" },
            { "id": "r2", "action": "demo.class3", "surface": "demo:*", "class": 3, "locked": false, "promotable": true, "ownerKind": "users", "fallbackAfterMinutes": 30, "source": "R-2" },
        ]))),
        get("/api/v1/actions").respond_with(ok(json!([
            { "id": "ac1", "orgId": "o1", "action": "demo.class2", "surface": "demo:db", "class": 2, "summary": "Fixed a test row", "backup": "table_bk_0", "revert": "restore.sql", "verified": "a read", "links": [], "by": { "id": "bot", "name": "Agente" }, "createdAt": "2026-11-29T10:00:00Z" },
        ]))),
        // Like the real server: an event stream that stays open and says nothing.
        get("/api/v1/events").respond_with(ResponseTemplate::new(200).set_body_raw(Vec::new(), "text/event-stream").set_delay(Duration::from_secs(3600))).with_priority(10),
    ];
    for mock in mocks {
        mock.mount(&server).await;
    }
    // What nothing above answers is said out loud: a screen that asks for something the fake does not serve would otherwise draw empty and look fine.
    Mock::given(wiremock::matchers::any())
        .respond_with(|request: &wiremock::Request| {
            println!("unmatched {} {}", request.method, request.url.path());
            ResponseTemplate::new(404)
        })
        .with_priority(255)
        .mount(&server)
        .await;
    println!("visual_server listening on {}", server.uri());
    std::future::pending::<()>().await;
}
