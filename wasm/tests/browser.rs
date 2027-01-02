//! The core inside a real browser, against `server.mjs`.
//!
//! What only fails here: a clock, a timer or a spawn that compiles for wasm
//! and panics; a stream that `fetch` hands over in pieces; a lock of the
//! browser. How to run it, in `run-tests.sh`.
#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use cac_core::{ApiError, Config, Connection, Core, NoListener, Storage, SESSION_KEY};
use cac_web::storage::LocalStorage;
use cac_web::CacCore;
use serde::Serialize;
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

const SERVER: &str = match option_env!("CAC_FAKE_SERVER") {
    Some(server) => server,
    None => "http://127.0.0.1:17725",
};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = setTimeout)]
    fn set_timeout(handler: &js_sys::Function, millis: i32) -> JsValue;
}

/// Not the core's: what is being tested cannot be what measures it.
async fn pause(millis: i32) {
    let waited = js_sys::Promise::new(&mut |done, _| {
        set_timeout(&done, millis);
    });
    JsFuture::from(waited).await.unwrap();
}

async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    for _ in 0..500 {
        if ready() {
            return;
        }
        pause(20).await;
    }
    panic!("never happened: {what}");
}

fn storage() -> web_sys::Storage {
    web_sys::window().unwrap().local_storage().unwrap().unwrap()
}

fn plain(value: JsValue) -> Value {
    serde_wasm_bindgen::from_value(value).unwrap()
}

/// A tab with its own scenario in the server, and everything it heard.
struct Tab {
    core: CacCore,
    heard: Rc<RefCell<Vec<Value>>>,
    _on_event: Closure<dyn FnMut(JsValue)>,
}

fn tab(scenario: &str) -> Tab {
    let heard: Rc<RefCell<Vec<Value>>> = Rc::default();
    let on_event = Closure::<dyn FnMut(JsValue)>::new({
        let heard = heard.clone();
        move |event: JsValue| heard.borrow_mut().push(plain(event))
    });
    let core = CacCore::new(format!("{SERVER}/{scenario}"), on_event.as_ref().clone().unchecked_into()).unwrap();
    Tab { core, heard, _on_event: on_event }
}

impl Tab {
    fn heard(&self, matches: impl Fn(&Value) -> bool) -> bool {
        self.heard.borrow().iter().any(matches)
    }

    async fn status(&self, path: &str) -> u64 {
        let reply = self.core.request("GET".into(), path.into(), None, true).await.unwrap();
        plain(reply)["status"].as_u64().unwrap()
    }
}

async fn signed_in(scenario: &str) -> Tab {
    storage().clear().unwrap();
    let tab = tab(scenario);
    tab.core.login("ana".into(), "made-up-password".into()).await.unwrap();
    tab
}

/// Asks the server how it went, or tells it to do something.
async fn server(scenario: &str, what: &str) -> Value {
    let core = Core::new(Config::new(format!("{SERVER}/{scenario}")), Arc::new(Nowhere), Arc::new(NoListener)).unwrap();
    let reply = core.request("GET", &format!("/_{what}"), None, false).await.unwrap();
    serde_json::from_str(&reply.body).unwrap()
}

struct Nowhere;

impl Storage for Nowhere {
    fn get(&self, _: &str) -> Option<String> {
        None
    }
    fn set(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn remove(&self, _: &str) {}
}

#[wasm_bindgen_test]
async fn someone_comes_in_and_sees_their_work() {
    let ana = signed_in("work").await;
    assert_eq!(plain(ana.core.session())["session"]["username"], "ana");

    ana.core.load_orgs().await;
    assert_eq!(plain(ana.core.orgs())["currentOrgId"], "o1");
    ana.core.load_my_work(Some("o1".into())).await;

    let work = plain(ana.core.my_work());
    assert_eq!(work["error"], Value::Null);
    assert_eq!(work["tasks"].as_array().unwrap().len(), 2);
    assert_eq!(work["tasks"][0]["dueDay"], "2026-12-30");
    until("the page hears its work", || ana.heard(|event| event["kind"] == "myWork" && event["state"]["tasks"][0]["title"] == "Task 1")).await;
}

/// Breakages it catches: a view that crosses as a `Map`, in which the page
/// finds nothing; a refusal that loses its code on the way.
#[wasm_bindgen_test]
async fn the_organizations_are_asked_by_one_door() {
    let ana = signed_in("org-door").await;
    let ask = |question: Value| ana.core.ask_org(question.serialize(&serde_wasm_bindgen::Serializer::json_compatible()).unwrap());

    ask(json!({ "ask": "loadOrgs" })).await.unwrap();
    let view = ana.core.orgs();
    let rights = js_sys::Reflect::get(&view, &"rights".into()).unwrap();
    let of_one = js_sys::Reflect::get(&rights, &"o1".into()).unwrap();
    assert_eq!(js_sys::Reflect::get(&of_one, &"manage".into()).unwrap(), true);
    until("the page hears them", || ana.heard(|event| event["kind"] == "orgs" && event["state"]["rights"]["o1"]["manage"] == true)).await;

    let input = json!({ "slug": "x y", "name": "", "description": "", "body": "" });
    let error = ask(json!({ "ask": "createSkill", "orgId": "o1", "input": input })).await.unwrap_err();
    let code = js_sys::Reflect::get(&error, &"code".into()).unwrap().as_string().unwrap();
    assert!(code.starts_with("org:skills.err"), "{code}");
}

/// The whole entrance: everything that is spawned, awaited and timed on the
/// way in runs in the browser.
#[wasm_bindgen_test]
async fn the_workspace_opens() {
    let ana = signed_in("workspace").await;
    ana.core.open_workspace().await;
    assert_eq!(plain(ana.core.my_work())["tasks"].as_array().unwrap().len(), 2);
    let asked = server("workspace", "stats").await["urls"].to_string();
    assert!(asked.contains("/api/v1/notifications/") && !asked.contains("/api/v1/servers"), "{asked}");
    until("the stream opens", || plain(ana.core.connection())["status"] == "open").await;
}

/// Catches: an action or a piece of state that does not cross as its type
/// says; an event of the stream that does not reach Communication; an error
/// that loses its code.
#[wasm_bindgen_test]
async fn communication_crosses_both_ways() {
    let ana = signed_in("comms").await;
    let act = |action: Value| ana.core.comms(js_sys::JSON::parse(&action.to_string()).unwrap());
    ana.core.load_orgs().await;
    act(json!({ "do": "followOrg", "orgId": "o1" })).await.unwrap();
    let unread = |event: &Value| (event["kind"] == "comms" && event["state"]["piece"] == "lists").then(|| event["state"]["state"]["conversations"][0]["unread"].as_i64()).flatten();
    assert!(ana.heard(|event| unread(event) == Some(1)));

    ana.core.start_stream();
    until("the stream opens", || ana.heard(|event| event["kind"] == "connection" && event["state"]["status"] == "open")).await;
    server("comms", "emit?event=dm:message&data=%7B%22conversationId%22%3A%22d1%22%2C%22messageId%22%3A%22m1%22%2C%22actorId%22%3A%22u2%22%7D").await;
    until("the direct is counted again", || ana.heard(|event| unread(event).is_some_and(|count| count > 1))).await;
    ana.core.stop_stream();

    let nowhere = json!({ "do": "look", "at": { "on": "conversation", "conversation": { "kind": "direct", "conversationId": "nope" }, "orgId": "o1" } });
    let refused = act(nowhere).await.unwrap_err();
    assert_eq!(js_sys::Reflect::get(&refused, &"code".into()).unwrap(), "not-found");
}

#[wasm_bindgen_test]
async fn a_wrong_password_says_why() {
    storage().clear().unwrap();
    let nobody = tab("wrong-password");
    let error = nobody.core.login("ana".into(), "another".into()).await.unwrap_err();
    assert_eq!(js_sys::Reflect::get(&error, &"code".into()).unwrap(), "invalid-credentials");
    assert_eq!(js_sys::Reflect::get(&error, &"status".into()).unwrap(), 401);
}

#[wasm_bindgen_test]
async fn an_expired_token_is_renewed_and_kept() {
    let ana = signed_in("expired").await;
    server("expired", "expire").await;

    assert_eq!(ana.status("/api/v1/tasks/").await, 200);
    assert_eq!(server("expired", "stats").await["refreshes"], 1);

    let next = tab("expired");
    assert_eq!(plain(next.core.session())["accessToken"], "access-2");
    assert_eq!(next.status("/api/v1/tasks/").await, 200);
}

/// Breakages it catches: a stream that never hands over what arrives; a
/// letter broken between two pieces; the token in the address.
#[wasm_bindgen_test]
async fn an_event_arrives_through_the_stream() {
    let ana = signed_in("stream").await;
    ana.core.start_stream();
    until("the stream opens", || plain(ana.core.connection())["status"] == "open").await;

    server("stream", "emit?event=task:move&data=%7B%22taskId%22%3A%22t1%22%2C%22title%22%3A%22revisi%C3%B3n%22%7D").await;
    until("the event arrives", || ana.heard(|event| event["kind"] == "server" && event["state"]["event"] == "task:move" && event["state"]["data"].as_str().unwrap().contains("revisión"))).await;

    let stats = server("stream", "stats").await;
    assert!(!stats["urls"].to_string().contains("access-"), "{}", stats["urls"]);

}

/// Breakage it catches: a stopped stream that keeps its connection until the
/// next ping. Here nothing else ever arrives.
#[wasm_bindgen_test]
async fn stopping_cuts_a_stream_with_no_traffic() {
    let ana = signed_in("stop").await;
    ana.core.start_stream();
    until("the stream opens", || plain(ana.core.connection())["status"] == "open").await;
    assert_eq!(server("stop", "stats").await["streams"], 1);
    // Sin esto, en Firefox sólo la primera pestaña recibe eventos.
    assert_eq!(server("stop", "stats").await["streamCache"], "no-cache", "the stream must not wait behind another tab's");

    ana.core.stop_stream();
    for _ in 0..100 {
        if server("stop", "stats").await["streams"] == 0 {
            return;
        }
        pause(20).await;
    }
    panic!("the connection is still open");
}

/// Breakage it catches: a stream asked of a server that accepts and never
/// answers, which `fetch` waits for forever.
#[wasm_bindgen_test]
async fn a_stream_that_is_never_answered_is_asked_again() {
    let ana = signed_in("no-headers").await;
    let mut config = Config::new(format!("{SERVER}/no-headers"));
    config.request_timeout = Duration::from_millis(200);
    config.stream_backoff = Duration::from_millis(20);
    let core = Core::new(config, Arc::new(LocalStorage), Arc::new(NoListener)).unwrap();

    core.stream().start();
    until("it says why", || core.stream().state().detail.as_deref() == Some("timed out")).await;
    for _ in 0..100 {
        if server("no-headers", "stats").await["hung"].as_u64().unwrap() >= 2 {
            core.stream().stop();
            drop(ana);
            return;
        }
        pause(20).await;
    }
    panic!("it was not asked again");
}

/// The page has no other way out of a server that accepts and says nothing.
#[wasm_bindgen_test]
async fn deadlines_exist_in_a_browser() {
    let ana = signed_in("deadlines").await;
    let mut config = Config::new(format!("{SERVER}/deadlines"));
    config.request_timeout = Duration::from_millis(200);
    config.stream_silence = Duration::from_millis(200);
    config.stream_backoff = Duration::from_millis(20);
    let core = Core::new(config, Arc::new(LocalStorage), Arc::new(NoListener)).unwrap();

    let answer = core.request("GET", "/api/v1/hang", None, true).await;
    assert_eq!(answer, Err(ApiError::Network("timed out".into())));
    assert_eq!(server("deadlines", "stats").await["hung"], 2, "one try and one more");

    core.stream().start();
    until("the stream opens", || core.stream().state().status == Connection::Open).await;
    pause(800).await;
    core.stream().stop();
    assert!(server("deadlines", "stats").await["opened"].as_u64().unwrap() >= 2, "a silent stream is opened again");
    drop(ana);
}

/// Breakage it catches: without the lock, or without reading again what is
/// stored, the second one spends a refresh that is gone and the server closes
/// the session. With real tabs, in `tabs.mjs`.
#[wasm_bindgen_test]
async fn two_cores_renew_once_between_them() {
    let first = signed_in("two-cores").await;
    let second = tab("two-cores");
    server("two-cores", "expire").await;

    let (one, other) = tokio::join!(first.status("/api/v1/tasks/"), second.status("/api/v1/tasks/"));

    assert_eq!((one, other), (200, 200));
    let stats = server("two-cores", "stats").await;
    assert_eq!((&stats["refreshes"], &stats["reused"]), (&json!(1), &json!(0)));
}

/// The lock of the browser held by hand: what a frozen tab does.
///
/// Breakage it catches: the tab being looked at waiting for it forever.
#[wasm_bindgen_test]
async fn a_frozen_tab_does_not_freeze_this_one() {
    let ana = signed_in("frozen").await;
    server("frozen", "expire").await;
    let frozen = LocalStorage.shared().unwrap().refresh_turn().await;
    let mut config = Config::new(format!("{SERVER}/frozen"));
    config.refresh_turn_wait = Duration::from_millis(100);
    let core = Core::new(config, Arc::new(LocalStorage), Arc::new(NoListener)).unwrap();

    assert_eq!(core.request("GET", "/api/v1/tasks/", None, true).await.unwrap().status, 200);
    let stats = server("frozen", "stats").await;
    assert_eq!((&stats["refreshes"], &stats["reused"]), (&json!(1), &json!(0)));
    assert_eq!(ana.status("/api/v1/tasks/").await, 200, "it takes the pair the other renewed");
    // Whoever gave up is still in the queue: its turn has to go back too, or
    // this waits forever.
    drop(frozen);
    drop(LocalStorage.shared().unwrap().refresh_turn().await);
}

/// What the web app before the core stores (`auth.store.ts`, with zustand).
fn stored_by_the_old_web(session: &Value, access: &str, refresh: &str) {
    let saved = json!({ "state": { "session": session, "accessToken": access, "refreshToken": refresh, "guest": false }, "version": 0 });
    storage().set_item("cac-auth", &saved.to_string()).unwrap();
    storage().set_item("access_token", access).unwrap();
}

fn read_by_the_old_web() -> Value {
    serde_json::from_str(&storage().get_item("cac-auth").unwrap().unwrap()).unwrap()
}

/// Published, taken back and published again, with the pair renewed in
/// between by each.
///
/// Breakages it catches: whoever updates, or goes back, finding the login
/// screen; a second copy of the pair, that sooner or later is a spent one.
#[wasm_bindgen_test]
async fn the_session_survives_publishing_going_back_and_publishing_again() {
    let session = plain(signed_in("versions").await.core.session())["session"].clone();
    storage().clear().unwrap();
    stored_by_the_old_web(&session, "access-1", "refresh-1");

    let new = tab("versions");
    assert_eq!(new.status("/api/v1/tasks/").await, 200);
    server("versions", "expire").await;
    assert_eq!(new.status("/api/v1/tasks/").await, 200);
    drop(new);

    let old = read_by_the_old_web();
    assert_eq!((&old["state"]["accessToken"], &old["state"]["refreshToken"]), (&json!("access-2"), &json!("refresh-2")));
    assert_eq!((&old["state"]["session"]["username"], &old["version"]), (&json!("ana"), &json!(0)));
    assert_eq!(storage().get_item("access_token").unwrap().as_deref(), Some("access-2"));
    // The old one renews on its own, and stores it its way.
    let renewing = Core::new(Config::new(format!("{SERVER}/versions")), Arc::new(Nowhere), Arc::new(NoListener)).unwrap();
    renewing.sign_in(serde_json::from_value(session.clone()).unwrap(), "access-2".into(), "refresh-2".into()).unwrap();
    assert_eq!(renewing.refresh_access_token().await.as_deref(), Some("access-3"));
    stored_by_the_old_web(&session, "access-3", "refresh-3");

    let again = tab("versions");
    assert_eq!(again.status("/api/v1/tasks/").await, 200);
    assert_eq!(server("versions", "stats").await["reused"], 0);
}

/// Breakages it catches: whoever updates, or goes back, looking at another
/// organization than the one they chose.
#[wasm_bindgen_test]
async fn the_chosen_organization_survives_publishing_and_going_back() {
    let ana = signed_in("two-orgs").await;
    storage().set_item("cac-orgs", r#"{"state":{"currentOrgId":"o2"},"version":0}"#).unwrap();
    drop(ana);

    let new = tab("two-orgs");
    assert!(!new.core.set_current_org("o1".into()), "nobody knows yet which ones are theirs");
    new.core.load_orgs().await;
    assert_eq!(plain(new.core.orgs())["currentOrgId"], "o2");

    assert!(new.core.set_current_org("o1".into()));
    let old: Value = serde_json::from_str(&storage().get_item("cac-orgs").unwrap().unwrap()).unwrap();
    assert_eq!((&old["state"]["currentOrgId"], &old["version"]), (&json!("o1"), &json!(0)));
}

/// Breakages it catches: leaving here and still being in for the old one;
/// forgetting what else it stores there; taking what it leaves when nobody is
/// in for a session.
#[wasm_bindgen_test]
async fn leaving_leaves_what_else_the_old_web_stores() {
    let ana = signed_in("leaving").await;
    let mut saved = read_by_the_old_web();
    saved["state"]["theirs"] = json!("kept");
    storage().set_item("cac-auth", &saved.to_string()).unwrap();

    ana.core.logout().await;

    let left = read_by_the_old_web();
    assert_eq!((&left["state"]["session"], &left["state"]["refreshToken"], &left["state"]["theirs"]), (&Value::Null, &Value::Null, &json!("kept")));
    assert_eq!(storage().get_item("access_token").unwrap(), None);
    assert_eq!(LocalStorage.get(SESSION_KEY), None);
    assert_eq!(plain(tab("leaving").core.session())["session"], Value::Null);

    // Someone browsing as a guest is not in either.
    storage().set_item("cac-auth", r#"{"state":{"session":null,"accessToken":null,"refreshToken":null,"guest":true},"version":0}"#).unwrap();
    assert_eq!(plain(tab("leaving").core.session())["session"], Value::Null);
    assert_eq!(read_by_the_old_web()["state"]["guest"], true);
}

/// Breakage it catches: a token given to whoever was refused someone else's.
#[wasm_bindgen_test]
async fn a_refused_token_is_renewed_for_whose_it_was() {
    let ana = signed_in("refused").await;
    assert_eq!(ana.core.refresh("access-1".into()).await.as_deref(), Some("access-2"));
    assert_eq!(ana.core.refresh("access-1".into()).await.as_deref(), Some("access-2"), "already renewed");
    assert_eq!(ana.core.refresh("of-someone-else".into()).await, None);
    assert_eq!(server("refused", "stats").await["refreshes"], 1);
}

/// What was written with no network in an earlier version is sent by this one,
/// and what waits in this one can be sent by the earlier one: same place, same
/// shape.
#[wasm_bindgen_test]
async fn the_notes_that_wait_survive_publishing_and_going_back() {
    drop(signed_in("notes").await);
    let waiting = json!({ "a": { "body": "offline", "baseHash": "h1", "queuedAt": 1_767_000_000_000_i64 } });
    let tree = json!([{ "id": "a", "title": "Alpha", "position": 0 }]);
    let old = json!({ "state": { "tree": tree, "activeId": null, "detail": { "note": { "id": "a" } }, "pendingWrites": waiting }, "version": 1 });
    storage().set_item("cac-notes", &old.to_string()).unwrap();

    let ana = tab("notes");
    let notes = plain(ana.core.library()).as_array().unwrap().iter().find(|piece| piece["part"] == "notes").unwrap()["state"].clone();
    assert_eq!((&notes["pendingWrites"]["a"]["body"], &notes["tree"][0]["title"], &notes["detail"]), (&json!("offline"), &json!("Alpha"), &Value::Null));

    let close = js_sys::JSON::parse(r#"{"ask":"closeNote","turn":1767000000001}"#).unwrap();
    assert_eq!(plain(ana.core.library_ask(close).await.unwrap())["error"], Value::Null);
    let kept: Value = serde_json::from_str(&storage().get_item("cac-notes").unwrap().unwrap()).unwrap();
    assert_eq!((&kept["version"], &kept["state"]["pendingWrites"], &kept["state"]["owner"]), (&json!(2), &waiting, &json!("id-ana")));
}
