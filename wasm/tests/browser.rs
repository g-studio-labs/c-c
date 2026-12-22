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

/// The whole entrance: everything that is spawned, awaited and timed on the
/// way in runs in the browser.
#[wasm_bindgen_test]
async fn the_workspace_opens() {
    let ana = signed_in("workspace").await;
    ana.core.open_workspace().await;
    assert_eq!(plain(ana.core.my_work())["tasks"].as_array().unwrap().len(), 2);
    until("the stream opens", || plain(ana.core.connection())["status"] == "open").await;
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

    ana.core.stop_stream();
    server("stream", "emit?event=ping&data=1").await;
    pause(200).await;
    assert_eq!(server("stream", "stats").await["streams"], 0, "stopping lets the connection go");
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

/// Breakages it catches: whoever updates finding the login screen; the old
/// copy staying behind and bringing back, spent, someone who logged out.
#[wasm_bindgen_test]
async fn the_session_of_the_old_web_is_taken_over_once() {
    let before = signed_in("legacy").await;
    let session = plain(before.core.session());
    drop(before);
    storage().clear().unwrap();
    let saved = json!({ "state": { "session": session["session"], "accessToken": "access-1", "refreshToken": "refresh-1", "guest": true }, "version": 0 });
    storage().set_item("cac-auth", &saved.to_string()).unwrap();
    storage().set_item("access_token", "access-1").unwrap();

    let ana = tab("legacy");
    assert_eq!(plain(ana.core.session())["session"], Value::Null);
    assert!(ana.core.adopt_legacy_session().await.unwrap());
    assert_eq!(ana.status("/api/v1/tasks/").await, 200);

    let left = storage().get_item("cac-auth").unwrap().unwrap();
    assert!(!left.contains("refresh-1") && !left.contains("access-1"), "the old copy stayed");
    assert!(left.contains("\"guest\":true"));
    assert_eq!(storage().get_item("access_token").unwrap(), None);

    ana.core.logout().await;
    assert_eq!(LocalStorage.get(SESSION_KEY), None);
    assert!(!ana.core.adopt_legacy_session().await.unwrap());
    assert_eq!(plain(ana.core.session())["session"], Value::Null);
}
