//! The tasks module as the web and the Tauri app reach it: one list of
//! intentions, and the state that comes back. Against a fake server.

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cac_core::{text, AskError, Config, Core, Listener, Locale, NodeKind, OpenListState, ServerEvent, Session, Storage, TaskAsk, TaskState};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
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

/// Whether the page of a task was painted without it at some point.
#[derive(Default)]
struct Blinks(AtomicBool);

impl Listener for Blinks {
    fn session_changed(&self, _session: Option<Session>) {}
    fn task_changed(&self, state: TaskState) {
        self.0.fetch_or(state.detail.is_none(), Ordering::SeqCst);
    }
}

struct Rig {
    server: MockServer,
    core: Core,
    blinks: Arc<Blinks>,
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

fn no(status: u16, code: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "success": false, "error": code, "message": "No" }))
}

/// Someone is in, and the organizations are not loaded: the Tauri app.
async fn rig_with(page: bool) -> Rig {
    let server = MockServer::start().await;
    let mut config = Config::new(front(&server.uri()));
    config.page = page;
    let blinks = Arc::new(Blinks::default());
    let core = Core::new(config, Arc::new(MemoryStorage::default()), blinks.clone()).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    Rig { server, core, blinks }
}

impl Rig {
    async fn mount(&self, verb: &str, route: &str, answer: ResponseTemplate) {
        Mock::given(method(verb)).and(path(route)).respond_with(answer).mount(&self.server).await;
    }

    /// Only the next one: what is mounted after it answers the rest.
    async fn once(&self, verb: &str, route: &str, answer: ResponseTemplate) {
        Mock::given(method(verb)).and(path(route)).respond_with(answer).up_to_n_times(1).mount(&self.server).await;
    }

    /// As it comes over a bridge.
    async fn ask(&self, ask: Value) -> Result<Value, AskError> {
        self.core.ask(serde_json::from_value::<TaskAsk>(ask).unwrap()).await
    }

    async fn asked(&self, verb: &str, route: &str) -> Vec<Request> {
        self.server.received_requests().await.unwrap().into_iter().filter(|r| r.method.as_str() == verb && r.url.path() == route).collect()
    }

    /// How many times the board, the open task and the tree were asked for.
    async fn readings(&self) -> [usize; 3] {
        let mut readings = [0; 3];
        for (count, route) in readings.iter_mut().zip(["/api/v1/task-lists/l1/board", "/api/v1/tasks/parent", TREE]) {
            *count = self.asked("GET", route).await.len();
        }
        readings
    }

    fn list(&self) -> OpenListState {
        self.core.open_list().state()
    }

    /// The cards on screen, as `id@column`.
    fn cards(&self) -> Vec<String> {
        self.list().board.map(|board| board.tasks.iter().map(|task| format!("{}@{}", task.id, task.status_id)).collect()).unwrap_or_default()
    }

    async fn hear(&self, event: &str, data: Value) {
        self.core.stream().deliver(ServerEvent { event: event.into(), data: data.to_string() });
    }
}

const TREE: &str = "/api/v1/task-spaces/";

fn board(list: &str, cards: &[(&str, &str)]) -> Value {
    let column = |id: &str, status: &str, kind: &str| json!({ "id": id, "listId": list, "name": id, "status": status, "kind": kind });
    json!({
        "list": { "id": list, "name": list },
        "statuses": [column("todo", "pending", "open"), column("done", "resolved", "done")],
        "tasks": cards.iter().map(|(id, column)| json!({ "id": id, "seq": 1, "title": id, "statusId": column, "waitingOn": ["Ana"], "tags": [{ "id": "g1", "name": "ui", "color": "#111111" }] })).collect::<Vec<_>>(),
    })
}

fn detail(id: &str, list: &str, title: &str) -> Value {
    json!({
        "task": { "id": id, "orgId": "o1", "listId": list, "seq": 1, "title": title, "status": "pending", "createdAt": "2026-12-01T10:00:00Z", "updatedAt": "2026-12-01T10:00:00Z" },
        "status": { "id": "todo", "listId": list, "name": "To do", "status": "pending", "kind": "open" },
        "listName": list, "spaceName": "Space",
        "tags": [{ "id": "g1", "name": "ui", "color": "#111111" }],
    })
}

fn tree(lists: &[&str]) -> Value {
    json!([
        { "id": "sp0", "orgId": "o1", "name": "General", "kind": "general", "folders": [], "lists": [], "people": [] },
        { "id": "sp1", "orgId": "o1", "name": "Space", "folders": [{ "id": "f1", "name": "Folder", "folders": [], "lists": [] }],
          "lists": lists.iter().map(|id| json!({ "id": id, "name": id, "openCount": 1 })).collect::<Vec<_>>(), "people": [] },
    ])
}

/// A card moves before the server answers, and what it says of it stays.
///
/// Breakages it catches: waiting for the answer to paint; sending the move
/// without its neighbours; not asking for the board afterwards.
#[tokio::test]
async fn a_card_moves_before_the_server_answers() {
    let rig = rig_with(false).await;
    let gate = Gate::default();
    rig.once("GET", "/api/v1/task-lists/l1/board", ok(board("l1", &[("a", "todo"), ("b", "done")]))).await;
    rig.mount("GET", "/api/v1/task-lists/l1/board", ok(board("l1", &[("b", "done"), ("a", "done")]))).await;
    rig.mount("POST", "/api/v1/tasks/a/move", gate.hold(ok(json!({})))).await;
    rig.ask(json!({ "ask": "selectList", "listId": "l1" })).await.unwrap();
    rig.ask(json!({ "ask": "refreshBoard" })).await.unwrap();
    assert_eq!(rig.cards(), ["a@todo", "b@done"]);
    assert_eq!(rig.list().board.unwrap().tasks[0].waiting_on, ["Ana"]);

    let core = rig.core.clone();
    let plan = json!({ "ask": "moveTask", "plan": { "taskId": "a", "statusId": "done", "afterId": null, "beforeId": "b" } });
    let moving = tokio::spawn(async move { core.ask(serde_json::from_value(plan).unwrap()).await });
    until("the move is on its way", || gate.held() == 1).await;
    assert_eq!(rig.cards(), ["a@done", "b@done"]);
    gate.open();
    moving.await.unwrap().unwrap();
    assert_eq!(rig.cards(), ["b@done", "a@done"], "the order is the server's");
    let sent: Value = rig.asked("POST", "/api/v1/tasks/a/move").await[0].body_json().unwrap();
    assert_eq!(sent, json!({ "statusId": "done", "beforeId": "b" }));
}

/// A move the server does not take goes back, even when the board cannot be
/// asked for again, and its reason reaches whoever moved it.
///
/// Breakages it catches: leaving the card where it was dropped; swallowing the
/// refusal; losing its code.
#[tokio::test]
async fn a_refused_move_goes_back_and_says_why() {
    let rig = rig_with(false).await;
    rig.once("GET", "/api/v1/task-lists/l1/board", ok(board("l1", &[("a", "todo"), ("b", "done")]))).await;
    rig.mount("GET", "/api/v1/task-lists/l1/board", no(503, "down")).await;
    rig.mount("POST", "/api/v1/tasks/a/move", no(409, "bad-transition")).await;
    rig.core.open_list().select(Some("l1"));
    rig.core.open_list().refresh().await;
    let refused = rig.ask(json!({ "ask": "moveTask", "plan": { "taskId": "a", "statusId": "done", "afterId": null, "beforeId": null } })).await.unwrap_err();
    assert_eq!((refused.code.as_str(), refused.status), ("bad-transition", 409));
    assert_eq!(rig.cards(), ["a@todo", "b@done"]);
    assert_eq!(rig.list().failure.map(|failure| (failure.code, failure.status)), Some(("down".into(), 503)));
}

/// The board of a list that is not being looked at any more is not painted
/// under the name of the one that is.
///
/// Breakage it catches: painting whatever arrives.
#[tokio::test]
async fn a_late_board_of_another_list_is_not_painted() {
    let rig = rig_with(false).await;
    let gate = Gate::default();
    rig.mount("GET", "/api/v1/task-lists/l1/board", gate.hold(ok(board("l1", &[("old", "todo")])))).await;
    rig.mount("GET", "/api/v1/task-lists/l2/board", ok(board("l2", &[("new", "todo")]))).await;
    rig.core.open_list().select(Some("l1"));
    let core = rig.core.clone();
    let late = tokio::spawn(async move { core.open_list().refresh().await });
    until("the first board is on its way", || gate.held() == 1).await;
    rig.core.open_list().select(Some("l2"));
    assert_eq!(rig.cards(), Vec::<String>::new(), "the board of the other list stayed");
    rig.core.open_list().refresh().await;
    gate.open();
    late.await.unwrap();
    assert_eq!(rig.cards(), ["new@todo"]);
    assert!(!rig.list().loading);
}

/// What happens to a task of the list on screen refreshes its board and
/// whatever task is open; what happens in another list, neither.
///
/// Breakages it catches: a colleague's card that only shows after reloading;
/// asking for the board at every event of the organization; an open parent that
/// does not hear of its subtask.
#[tokio::test]
async fn an_event_refreshes_only_the_list_on_screen() {
    let rig = rig_with(false).await;
    rig.mount("GET", "/api/v1/task-lists/l1/board", ok(board("l1", &[("a", "todo")]))).await;
    rig.once("GET", "/api/v1/tasks/parent", ok(detail("parent", "l1", "Before"))).await;
    rig.mount("GET", "/api/v1/tasks/parent", ok(detail("parent", "l1", "After"))).await;
    rig.core.open_list().select(Some("l1"));
    rig.core.tasks().open("parent").await;

    rig.hear("task:move", json!({ "taskId": "x", "listId": "l9" })).await;
    rig.hear("task:move", json!({ "taskId": "child", "listId": "l1" })).await;
    until("the open task was read again", || rig.core.tasks().state().detail.is_some_and(|detail| detail.task.title == "After")).await;
    assert_eq!(rig.cards(), ["a@todo"]);
    assert_eq!(rig.asked("GET", "/api/v1/task-lists/l1/board").await.len(), 1);
}

/// With no list on screen nothing asks for a board: the native app keeps its
/// own.
///
/// Breakage it catches: a request per event for an app that does not use this.
#[tokio::test]
async fn without_a_list_on_screen_no_board_is_asked_for() {
    let rig = rig_with(false).await;
    rig.hear("task:move", json!({ "taskId": "x", "listId": "l1" })).await;
    rig.core.stream().catch_up();
    rig.ask(json!({ "ask": "refreshBoard" })).await.unwrap();
    assert!(rig.server.received_requests().await.unwrap().is_empty());
}

/// The counts of the tree follow the tasks: a burst of events is one request.
///
/// Breakages it catches: not counting again; once per event; counting where
/// nobody asked for it.
#[tokio::test]
async fn a_burst_of_events_counts_the_tree_once() {
    for (live, expected) in [(true, 2), (false, 1)] {
        let rig = rig_with(live).await;
        rig.mount("GET", TREE, ok(tree(&["l1"]))).await;
        rig.hear("task:move", json!({ "taskId": "x", "listId": "l1" })).await;
        rig.ask(json!({ "ask": "loadTree", "orgId": "o1" })).await.unwrap();
        for _ in 0..5 {
            rig.hear("task:move", json!({ "taskId": "x", "listId": "l1" })).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        assert_eq!(rig.asked("GET", TREE).await.len(), expected, "live: {live}");
    }
}

/// The general room comes apart from the spaces, and a list that is no longer
/// in the tree stops being looked at.
///
/// Breakages it catches: losing the room (the channels of the web come from
/// here); painting it among the spaces with tasks; staying on the board of a
/// deleted list; leaving one that is still there.
#[tokio::test]
async fn the_tree_brings_the_general_room_and_drops_a_list_that_is_gone() {
    let rig = rig_with(false).await;
    rig.once("GET", TREE, ok(tree(&["l1"]))).await;
    rig.mount("GET", TREE, ok(tree(&[]))).await;
    rig.core.open_list().select(Some("l1"));
    rig.ask(json!({ "ask": "loadTree", "orgId": "o1" })).await.unwrap();
    let state = rig.core.tree().state();
    assert_eq!(state.general.unwrap().id, "sp0");
    assert_eq!(state.spaces.iter().map(|space| space.id.as_str()).collect::<Vec<_>>(), ["sp1"]);
    assert_eq!(rig.list().list_id.as_deref(), Some("l1"));
    rig.ask(json!({ "ask": "loadTree", "orgId": "o1" })).await.unwrap();
    assert_eq!(rig.list().list_id, None);
}

/// Where the organizations are not loaded the role is not known: the change is
/// sent, and the server says. What is created says its id.
///
/// Breakages it catches: refusing every change of the tree in the Tauri app;
/// answering without the id, which leaves the new list unopened.
#[tokio::test]
async fn an_unknown_role_lets_the_server_decide() {
    let rig = rig_with(false).await;
    rig.mount("GET", TREE, ok(tree(&["l1"]))).await;
    rig.mount("POST", "/api/v1/task-spaces/sp1/lists", ok(json!({ "id": "l2" }))).await;
    rig.mount("POST", "/api/v1/task-spaces/sp1/folders", no(403, "viewer-read-only")).await;
    rig.ask(json!({ "ask": "loadTree", "orgId": "o1" })).await.unwrap();
    let create = |kind: &str| json!({ "ask": "createNode", "parent": "folder", "parentId": "f1", "kind": kind, "name": " New " });
    assert_eq!(rig.ask(create("list")).await.unwrap(), json!("l2"));
    let sent: Value = rig.asked("POST", "/api/v1/task-spaces/sp1/lists").await[0].body_json().unwrap();
    assert_eq!(sent, json!({ "name": "New", "folderId": "f1" }));
    assert_eq!(rig.ask(create("folder")).await.unwrap_err().code, "viewer-read-only");
    let gone = rig.ask(json!({ "ask": "deleteNode", "kind": "list", "id": "nope" })).await.unwrap_err();
    assert_eq!((gone.code.as_str(), gone.status), ("node-gone", 0));
}

/// A task is changed without being open, the board is read again, and the one
/// that is open stays as it was.
///
/// Breakages it catches: changing only the open one; putting the answer of
/// another task in the open page; sending what nobody touched.
#[tokio::test]
async fn a_task_that_is_not_open_is_changed_by_its_id() {
    let rig = rig_with(false).await;
    rig.mount("GET", "/api/v1/tasks/a", ok(detail("a", "l1", "Open"))).await;
    rig.mount("PATCH", "/api/v1/tasks/b", ok(detail("b", "l1", "Other"))).await;
    rig.mount("GET", "/api/v1/task-lists/l1/board", ok(board("l1", &[("b", "todo")]))).await;
    rig.core.open_list().select(Some("l1"));
    rig.core.tasks().open("a").await;
    rig.ask(json!({ "ask": "updateTask", "taskId": "b", "patch": { "due": { "set": { "day": "2026-12-24" } } } })).await.unwrap();
    rig.ask(json!({ "ask": "updateTask", "taskId": "b", "patch": { "due": "clear", "tagIds": [] } })).await.unwrap();
    let sent: Vec<Value> = rig.asked("PATCH", "/api/v1/tasks/b").await.iter().map(|r| r.body_json().unwrap()).collect();
    assert_eq!(sent, [json!({ "dueAt": "2026-12-24T00:00:00Z" }), json!({ "clearDueAt": true, "tagIds": [] })]);
    assert_eq!(rig.core.tasks().state().detail.unwrap().task.title, "Open");
    assert_eq!(rig.cards(), ["b@todo"]);
}

/// Deleting a task closes it if it was open, and its board is read again.
///
/// Breakages it catches: the page of something deleted left open; the card
/// still there; closing the open one when it was another that went.
#[tokio::test]
async fn a_deleted_task_leaves_the_page_and_the_board() {
    let rig = rig_with(false).await;
    rig.mount("GET", "/api/v1/tasks/a", ok(detail("a", "l1", "Open"))).await;
    rig.mount("DELETE", "/api/v1/tasks/a", ok(json!({}))).await;
    rig.mount("DELETE", "/api/v1/tasks/b", ok(json!({}))).await;
    rig.mount("GET", "/api/v1/task-lists/l1/board", ok(board("l1", &[]))).await;
    rig.core.open_list().select(Some("l1"));
    rig.core.tasks().open("a").await;
    rig.ask(json!({ "ask": "deleteTask", "taskId": "b" })).await.unwrap();
    assert_eq!(rig.core.tasks().state().task_id.as_deref(), Some("a"));
    rig.ask(json!({ "ask": "deleteTask", "taskId": "a" })).await.unwrap();
    assert_eq!(rig.core.tasks().state().task_id, None);
    assert_eq!(rig.asked("GET", "/api/v1/task-lists/l1/board").await.len(), 2);
}

/// A decision written along with a comment says it was taken in the task.
///
/// Breakages it catches: a decision without its origin; inventing a visibility
/// nobody chose, which would hide the comment from the client or show it.
#[tokio::test]
async fn a_comment_takes_its_decision_along() {
    let rig = rig_with(false).await;
    rig.mount("POST", "/api/v1/tasks/a/comments", ok(detail("a", "l1", "A"))).await;
    rig.ask(json!({ "ask": "addComment", "taskId": "a", "body": "Yes", "decision": { "title": "T", "body": "B", "tag": "api" } })).await.unwrap();
    let sent: Value = rig.asked("POST", "/api/v1/tasks/a/comments").await[0].body_json().unwrap();
    assert_eq!(sent, json!({ "body": "Yes", "decision": { "title": "T", "body": "B", "tag": "api", "origin": "task" } }));
}

/// Who reads what is written is said when someone chose it, and only then: with
/// nothing said the server shows it to the client.
///
/// Breakages it catches: losing the choice on the way, which hands the client a
/// note meant for the team; inventing one nobody made.
#[tokio::test]
async fn who_reads_it_reaches_the_server_only_when_someone_chose() {
    let rig = rig_with(false).await;
    rig.mount("POST", "/api/v1/tasks/a/comments", ok(detail("a", "l1", "A"))).await;
    rig.mount("POST", "/api/v1/task-lists/l1/tasks", ok(detail("n", "l1", "T")["task"].clone())).await;
    rig.mount("PATCH", "/api/v1/tasks/a", ok(detail("a", "l1", "A"))).await;
    for choice in [json!("internal"), json!("public"), Value::Null] {
        rig.ask(json!({ "ask": "addComment", "taskId": "a", "body": "Hi", "visibility": choice })).await.unwrap();
        rig.ask(json!({ "ask": "createTask", "listId": "l1", "task": { "title": "T", "visibility": choice } })).await.unwrap();
        rig.ask(json!({ "ask": "updateTask", "taskId": "a", "patch": { "title": "T", "visibility": choice } })).await.unwrap();
    }
    let mut wrong = Vec::new();
    for (verb, route, said) in [
        ("POST", "/api/v1/tasks/a/comments", json!({ "body": "Hi" })),
        ("POST", "/api/v1/task-lists/l1/tasks", json!({ "title": "T" })),
        ("PATCH", "/api/v1/tasks/a", json!({ "title": "T" })),
    ] {
        let chosen = |who: &str| {
            let mut body = said.clone();
            body["visibility"] = json!(who);
            body
        };
        let sent: Vec<Value> = rig.asked(verb, route).await.iter().map(|r| r.body_json().unwrap()).collect();
        if sent != [chosen("internal"), chosen("public"), said.clone()] {
            wrong.push(format!("{verb} {route}: {sent:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// «My work» with the task `a`, the board of its list on screen and, open, the
/// task `parent` it hangs from.
async fn rig_looking_at_everything() -> Rig {
    let rig = rig_with(false).await;
    let mut row: Value = serde_json::from_str(include_str!("fixtures/open_task.json")).unwrap();
    for (field, value) in [("id", "a"), ("listId", "l1"), ("status", "pending"), ("flow", "internal")] {
        row[field] = json!(value);
    }
    (row["dueAt"], row["subtasksTotal"]) = (Value::Null, json!(1));
    rig.mount("GET", "/api/v1/tasks/", ok(json!([row]))).await;
    let mut parent = detail("parent", "l1", "Parent");
    parent["comments"] = json!([{ "id": "c1", "body": "Hi", "createdAt": "2026-12-01T10:00:00Z" }]);
    rig.mount("GET", "/api/v1/tasks/parent", ok(parent)).await;
    rig.mount("GET", TREE, ok(tree(&["l1"]))).await;
    rig.mount("GET", "/api/v1/task-lists/l1/board", ok(board("l1", &[("a", "todo")]))).await;
    rig.mount("GET", "/api/v1/task-lists/l1/statuses", ok(board("l1", &[])["statuses"].clone())).await;
    for list in ["l1", "l2"] {
        rig.mount("POST", &format!("/api/v1/task-lists/{list}/tasks"), ok(detail("n", list, "T")["task"].clone())).await;
    }
    rig.mount("POST", "/api/v1/tasks/a/move", ok(json!({}))).await;
    rig.mount("PATCH", "/api/v1/tasks/a", ok(detail("a", "l1", "A"))).await;
    rig.mount("DELETE", "/api/v1/tasks/a", ok(json!({}))).await;
    rig.mount("POST", "/api/v1/tasks/a/comments", ok(detail("a", "l1", "A"))).await;
    rig.mount("DELETE", "/api/v1/tasks/parent/comments/c1", ok(json!({}))).await;
    rig.ask(json!({ "ask": "loadTree", "orgId": "o1" })).await.unwrap();
    rig.core.my_work().load(None).await;
    rig.core.open_list().select(Some("l1"));
    rig.core.open_list().refresh().await;
    rig.core.tasks().open("parent").await;
    rig
}

/// What an action leaves old on screen is read again before it answers: the
/// board, the open task (ticking a subtask changes its parent) and the counts
/// of the tree. Nobody waits for an event of the server for it.
///
/// Breakages it catches: the page of a task with the status it had before; a
/// parent that does not see its subtask; a card without its new comment; counts
/// of before; asking for what the action did not touch; and emptying the page
/// meanwhile, which takes the description being written with it.
#[tokio::test]
async fn what_an_action_changes_is_read_again() {
    // What each one reads again: the board, the open task and the tree.
    let cases = [
        (json!({ "ask": "moveTask", "plan": { "taskId": "a", "statusId": "done", "afterId": null, "beforeId": null } }), [1, 1, 0]),
        (json!({ "ask": "dropOnStatus", "taskId": "a", "status": "done" }), [1, 1, 0]),
        (json!({ "ask": "setDueDay", "taskId": "a", "day": "2026-12-24" }), [1, 0, 0]),
        (json!({ "ask": "createTask", "listId": "l1", "task": { "title": "T", "parentId": "parent" } }), [1, 1, 1]),
        (json!({ "ask": "createTask", "listId": "l1", "task": { "title": "T" } }), [1, 0, 1]),
        (json!({ "ask": "createTask", "listId": "l2", "task": { "title": "T" } }), [0, 0, 1]),
        (json!({ "ask": "updateTask", "taskId": "a", "patch": { "title": "T" } }), [1, 0, 0]),
        (json!({ "ask": "deleteTask", "taskId": "a" }), [1, 0, 1]),
        (json!({ "ask": "addComment", "taskId": "a", "body": "Hi" }), [1, 0, 0]),
        (json!({ "ask": "deleteComment", "commentId": "c1" }), [1, 1, 0]),
    ];
    let mut wrong = Vec::new();
    for (ask, expected) in cases {
        let rig = rig_looking_at_everything().await;
        let before = rig.readings().await;
        rig.blinks.0.store(false, Ordering::SeqCst);
        rig.ask(ask.clone()).await.unwrap();
        let emptied = rig.blinks.0.load(Ordering::SeqCst);
        let after = rig.readings().await;
        let asked = [0, 1, 2].map(|of| after[of] - before[of]);
        if emptied || asked != expected {
            wrong.push(format!("{ask}: {asked:?} for {expected:?}, emptied: {emptied}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The stream that comes back reads again the board and the open task, once.
///
/// Breakages it catches: coming back without one of the two; twice; and
/// emptying the page meanwhile.
#[tokio::test]
async fn coming_back_from_a_cut_reads_again_what_is_on_screen() {
    let rig = rig_looking_at_everything().await;
    let before = rig.readings().await;
    rig.blinks.0.store(false, Ordering::SeqCst);
    rig.core.stream().catch_up();
    // The board is the last one asked for.
    let board_read = async {
        while rig.readings().await[0] == before[0] {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), board_read).await.expect("the board is read again");
    let after = rig.readings().await;
    assert_eq!([after[0] - before[0], after[1] - before[1]], [1, 1]);
    assert!(!rig.blinks.0.load(Ordering::SeqCst));
}

/// The open task is read again with no board of its list on screen: from «my
/// work» there is none.
///
/// Breakages it catches: hanging that reading from the board; leaving the page
/// with the status the task had before.
#[tokio::test]
async fn an_open_task_that_moves_shows_its_new_status_without_a_board() {
    let rig = rig_with(false).await;
    let mut done = detail("a", "l1", "A");
    done["task"]["status"] = json!("resolved");
    rig.once("GET", "/api/v1/tasks/a", ok(detail("a", "l1", "A"))).await;
    rig.mount("GET", "/api/v1/tasks/a", ok(done)).await;
    rig.mount("POST", "/api/v1/tasks/a/move", ok(json!({}))).await;
    rig.core.tasks().open("a").await;
    rig.ask(json!({ "ask": "moveTask", "plan": { "taskId": "a", "statusId": "done", "afterId": null, "beforeId": null } })).await.unwrap();
    assert_eq!(rig.core.tasks().state().detail.unwrap().task.status, "resolved");
    assert!(rig.asked("GET", "/api/v1/task-lists/l1/board").await.is_empty());
}

/// A task that did not open and is read at the next try no longer says why it
/// did not.
///
/// Breakage it catches: clearing the text of the failure and leaving its code,
/// which is what the web paints.
#[tokio::test]
async fn a_task_that_opens_at_last_forgets_why_it_did_not() {
    let rig = rig_with(false).await;
    rig.once("GET", "/api/v1/tasks/a", no(503, "down")).await;
    rig.mount("GET", "/api/v1/tasks/a", ok(detail("a", "l1", "A"))).await;
    rig.ask(json!({ "ask": "openTask", "taskId": "a" })).await.unwrap_err();
    rig.ask(json!({ "ask": "refreshTask" })).await.unwrap();
    let state = rig.core.tasks().state();
    assert!(state.detail.is_some());
    assert_eq!((state.error, state.failure), (None, None));
}

/// What the core refuses by itself is said in the language of who reads it: no
/// server sent a phrase for it.
///
/// Breakage it catches: a code without its phrase, which the web shows with the
/// English of the core.
#[test]
fn what_the_core_refuses_has_its_phrase_in_both_languages() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut codes = vec!["attachment-not-found".to_string(), "not-a-pull-url".to_string(), "column-missing".to_string()];
    for file in ["task/mod.rs", "mywork/board.rs", "mywork/calendar.rs", "tree.rs"] {
        let code = std::fs::read_to_string(src.join(file)).unwrap();
        let code = code.split("#[cfg(test)]").next().unwrap();
        for opening in ["refused(\"", "#[error(\""] {
            codes.extend(code.split(opening).skip(1).filter_map(|rest| rest.split('"').next()).filter(|code| !code.contains('{')).map(str::to_string));
        }
    }
    assert!(codes.iter().any(|code| code == "empty-comment") && codes.iter().any(|code| code == "node-gone"), "{codes:?}");
    for code in codes {
        let key = format!("errors:{code}");
        let (en, es) = (text(Locale::En, &key), text(Locale::Es, &key));
        assert!(en != key && es != key && en != es, "{code}: «{en}» / «{es}»");
    }
}

/// The channel of a client is changed field by field: what is not said stays
/// as it was.
///
/// Breakages it catches: tying a node without its name, which renames it to
/// nothing; a blank secret, with which every webhook of the client fails its
/// signature; moving the inbox or pausing a project with more than that.
#[tokio::test]
async fn a_channel_keeps_what_nobody_touched() {
    let rig = rig_with(false).await;
    rig.mount("GET", TREE, ok(tree(&["l1"]))).await;
    for route in ["/api/v1/task-lists/l1", "/api/v1/task-lists/l1/channel", "/api/v1/report-projects/p1"] {
        rig.mount("PATCH", route, ok(json!({}))).await;
    }
    rig.ask(json!({ "ask": "loadTree", "orgId": "o1" })).await.unwrap();
    rig.ask(json!({ "ask": "bindChannel", "kind": "list", "id": "l1", "name": "Sprint", "projectId": "" })).await.unwrap();
    rig.ask(json!({ "ask": "updateChannel", "kind": "list", "id": "l1", "rules": { "name": "Client", "webhookUrl": "https://example.test/hook", "webhookSecret": " " } })).await.unwrap();
    rig.ask(json!({ "ask": "updateProject", "id": "p1", "patch": { "listId": "l9" } })).await.unwrap();
    rig.ask(json!({ "ask": "updateProject", "id": "p1", "patch": { "isActive": false } })).await.unwrap();
    let mut sent = Vec::new();
    for route in ["/api/v1/task-lists/l1", "/api/v1/task-lists/l1/channel", "/api/v1/report-projects/p1"] {
        sent.extend(rig.asked("PATCH", route).await.iter().map(|r| r.body_json::<Value>().unwrap()));
    }
    assert_eq!(sent, [
        json!({ "name": "Sprint", "projectId": "" }),
        json!({ "name": "Client", "webhookUrl": "https://example.test/hook" }),
        json!({ "listId": "l9" }),
        json!({ "isActive": false }),
    ]);
}

/// A tag changes colour in every place that holds a copy of it.
///
/// Breakage it catches: the board or the open task keeping the old one until
/// they are read again.
#[tokio::test]
async fn a_tag_changes_colour_everywhere_at_once() {
    let rig = rig_with(false).await;
    rig.mount("GET", "/api/v1/tasks/a", ok(detail("a", "l1", "A"))).await;
    rig.mount("GET", "/api/v1/task-tags/", ok(json!([{ "id": "g1", "name": "ui", "color": "#111111" }, { "id": "g2", "name": "api", "color": "#222222" }]))).await;
    rig.mount("GET", "/api/v1/task-lists/l1/board", ok(board("l1", &[("a", "todo")]))).await;
    rig.mount("PATCH", "/api/v1/task-tags/g1", ok(json!({ "id": "g1", "name": "ui", "color": "#999999" }))).await;
    rig.core.open_list().select(Some("l1"));
    rig.core.open_list().refresh().await;
    rig.core.tasks().open("a").await;
    rig.ask(json!({ "ask": "setTagColor", "id": "g1", "color": "#999999" })).await.unwrap();
    let state = rig.core.tasks().state();
    assert_eq!(state.detail.unwrap().tags[0].color, "#999999");
    assert_eq!(state.tags.iter().map(|tag| tag.color.as_str()).collect::<Vec<_>>(), ["#999999", "#222222"]);
    assert_eq!(rig.list().board.unwrap().tasks[0].tags[0].color, "#999999");
}

/// The two state machines, as the board of the web asks them: with the names
/// of its columns.
///
/// Breakages it catches: giving the strict one to internal work (buttons that
/// do nothing), or the loose one to a client's ticket.
#[tokio::test]
async fn each_flow_says_where_a_card_can_go() {
    let rig = rig_with(false).await;
    let tables = rig.ask(json!({ "ask": "transitions" })).await.unwrap();
    assert_eq!(tables["client"], json!({ "open": ["in_progress", "closed"], "in_progress": ["open", "done", "closed"], "done": ["in_progress", "closed"], "closed": [] }));
    assert_eq!(tables["internal"]["closed"], json!(["open", "in_progress", "done"]));
    assert_eq!(tables["internal"]["open"], json!(["in_progress", "done", "closed"]));
}

/// The activity is there without the servers module, for the organization it
/// is asked for.
///
/// Breakages it catches: depending on the organization the core looks at,
/// which the Tauri app does not load; letting in what is of another one.
#[tokio::test]
async fn the_activity_is_of_the_organization_it_is_asked_for() {
    let rig = rig_with(false).await;
    let run = |id: &str, org: &str| json!({ "id": id, "orgId": org, "repoFullName": "acme/web", "runId": 1, "status": "queued", "occurredAt": "2026-12-01T10:00:00Z" });
    rig.mount("GET", "/api/v1/organizations/o2/activity/", ok(json!({ "items": [{ "kind": "run", "at": "2026-12-01T09:00:00Z", "run": run("r1", "o2") }], "hasMore": false }))).await;
    rig.ask(json!({ "ask": "openActivity", "orgId": "o2", "filter": {} })).await.unwrap();
    rig.hear("ci:run", run("r2", "o2")).await;
    rig.hear("ci:run", run("r3", "o1")).await;
    let ids: Vec<String> = rig.core.activity().state().unwrap().entries.iter().map(|entry| entry.id().to_string()).collect();
    assert_eq!(ids, ["r2", "r1"]);
}

/// A collection keeps in which folder each request hangs, there and back, and
/// a burst of changes is one save.
///
/// Breakages it catches: reading `parentId` by another name, which empties
/// every folder when it is saved; one `PUT` per key; an answer painted over
/// what was written after it.
#[tokio::test]
async fn a_collection_is_saved_once_per_burst_with_its_folders() {
    let rig = rig_with(false).await;
    let gate = Gate::default();
    let node = |url: &str| json!({ "type": "request", "id": "r1", "parentId": "f1", "name": "R", "method": "GET", "url": url, "headers": [], "body": "" });
    let save = |url: &str, now: bool| {
        let (core, ask) = (rig.core.clone(), json!({ "ask": "saveCollection", "id": "c1", "nodes": [node(url)], "now": now }));
        tokio::spawn(async move { core.ask(serde_json::from_value(ask).unwrap()).await.unwrap() })
    };
    rig.once("PUT", "/api/v1/collections/c1/tree", gate.hold(ok(json!([node("second")])))).await;
    rig.mount("PUT", "/api/v1/collections/c1/tree", ok(json!([node("third")]))).await;
    let first = save("first", false);
    tokio::task::yield_now().await;
    let second = save("second", true);
    until("the second save is on its way", || gate.held() == 1).await;
    let third = save("third", true);
    tokio::task::yield_now().await;
    gate.open();
    assert_eq!(first.await.unwrap(), Value::Null);
    assert_eq!(second.await.unwrap(), Value::Null, "its answer was already old");
    assert_eq!(third.await.unwrap(), json!([node("third")]));
    let sent: Vec<Value> = rig.asked("PUT", "/api/v1/collections/c1/tree").await.iter().map(|r| r.body_json::<Value>().unwrap()["nodes"][0].clone()).collect();
    assert_eq!(sent, [node("second"), node("third")]);
}

/// The telemetry settings of a project come out as they came in.
///
/// Breakage it catches: handing them over as text, which the form of the web
/// reads as «not configured» and then saves.
#[tokio::test]
async fn the_telemetry_of_a_project_is_an_object() {
    let rig = rig_with(false).await;
    let config = json!({ "retentionDays": 30 });
    rig.mount("GET", "/api/v1/report-projects/", ok(json!([{ "id": "p1", "orgId": "o1", "name": "P", "telemetryConfig": config }, { "id": "p2", "orgId": "o2", "name": "Q" }, { "id": "p3", "orgId": "o1", "name": "R" }]))).await;
    let projects = rig.ask(json!({ "ask": "projects", "orgId": "o1" })).await.unwrap();
    assert_eq!(projects.as_array().unwrap().len(), 2);
    assert_eq!(projects[0]["telemetryConfig"], config);
    assert_eq!(projects[1]["telemetryConfig"], Value::Null);
}

/// A node is named the way the server names it.
#[test]
fn a_node_kind_travels_in_lower_case() {
    assert_eq!(serde_json::to_value(NodeKind::Folder).unwrap(), json!("folder"));
}
