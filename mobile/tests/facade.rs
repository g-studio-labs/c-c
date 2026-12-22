//! The facade as a phone uses it: from plain threads, with no tokio runtime
//! of the caller's (`pollster` only polls), against a fake server.

use std::collections::HashMap;
use std::future::Future;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::task::{Context, Waker};
use std::time::{Duration, Instant};

use cac_core::{ConnectionState, Gate, Locale, MyWorkState, OrgsState, ServerEvent, Session, TaskFilter, TreeState, WorkLens};
use cac_mobile::{CacCore, CacError, CoreListener, HostError, MobileConfig, SecureStorage};
use pollster::block_on;
use serde_json::{json, Value};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Clone, Default)]
struct Phone {
    stored: Arc<Mutex<HashMap<String, String>>>,
    events: Arc<Mutex<Vec<String>>>,
    sessions: Arc<Mutex<Vec<Option<String>>>>,
    /// What a listener or a storage that throws looks like from Rust.
    listener_throws: bool,
    reads_throw: bool,
}

impl Phone {
    fn answer(&self) -> Result<(), HostError> {
        if self.listener_throws {
            return Err(HostError::Failed { reason: "thrown".into() });
        }
        Ok(())
    }
    fn stored_session(&self) -> Option<Value> {
        self.stored.lock().unwrap().get("session").map(|raw| serde_json::from_str(raw).unwrap())
    }
}

impl SecureStorage for Phone {
    fn get(&self, key: String) -> Result<Option<String>, HostError> {
        if self.reads_throw {
            return Err(HostError::Failed { reason: "locked".into() });
        }
        Ok(self.stored.lock().unwrap().get(&key).cloned())
    }
    fn set(&self, key: String, value: String) -> Result<(), HostError> {
        self.stored.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn remove(&self, key: String) -> Result<(), HostError> {
        self.stored.lock().unwrap().remove(&key);
        Ok(())
    }
}

impl CoreListener for Phone {
    fn session_changed(&self, session: Option<Session>) -> Result<(), HostError> {
        self.sessions.lock().unwrap().push(session.map(|session| session.username));
        self.answer()
    }
    fn orgs_changed(&self, _state: OrgsState) -> Result<(), HostError> {
        self.answer()
    }
    fn tree_changed(&self, _state: TreeState) -> Result<(), HostError> {
        self.answer()
    }
    fn my_work_changed(&self, _state: MyWorkState) -> Result<(), HostError> {
        self.answer()
    }
    fn connection_changed(&self, _state: ConnectionState) -> Result<(), HostError> {
        self.answer()
    }
    fn server_event(&self, event: ServerEvent) -> Result<(), HostError> {
        self.events.lock().unwrap().push(event.event);
        self.answer()
    }
}

fn core_at(uri: &str, phone: &Phone) -> Arc<CacCore> {
    let config = MobileConfig { base_url: uri.into(), allow_plain_http: true };
    CacCore::new(config, Box::new(phone.clone()), Box::new(phone.clone())).unwrap()
}

fn signed_in(phone: &Phone) {
    let held = json!({ "session": { "id": "u1", "username": "ana" }, "accessToken": "access-1", "refreshToken": "refresh-1" });
    phone.stored.lock().unwrap().insert("session".into(), held.to_string());
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(20), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The fake server, on a runtime of its own: the test thread has none.
struct Backend {
    runtime: tokio::runtime::Runtime,
    server: MockServer,
}

impl Backend {
    fn start() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let server = runtime.block_on(MockServer::start());
        Self { runtime, server }
    }
    fn mount(&self, mock: Mock) {
        self.runtime.block_on(mock.mount(&self.server));
    }
    fn paths(&self) -> Vec<String> {
        let requests = self.runtime.block_on(self.server.received_requests()).unwrap();
        requests.iter().map(|request| request.url.path().to_string()).collect()
    }
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data }))
}

fn workspace(backend: &Backend) {
    let org = json!({ "id": "o1", "name": "Demo", "slug": "demo", "role": "admin", "createdAt": "2026-06-09T12:00:00Z" });
    let mut task: Value = serde_json::from_str(include_str!("../../core/tests/fixtures/open_task.json")).unwrap();
    task["title"] = json!("Followed");
    backend.mount(Mock::given(method("POST")).and(path("/api/v1/auth/login")).respond_with(ok(json!({
        "accessToken": "access-1", "refreshToken": "refresh-1", "session": { "id": "u1", "username": "ana" }
    }))));
    backend.mount(Mock::given(method("GET")).and(path("/api/v1/organizations/")).respond_with(ok(json!([org]))));
    backend.mount(Mock::given(method("GET")).and(path("/api/v1/tasks/")).and(query_param("watcher", "me")).respond_with(ok(json!([task]))));
    backend.mount(Mock::given(method("GET")).and(path("/api/v1/tasks/")).respond_with(ok(json!([]))).with_priority(9));
}

/// Catches: calling the core outside the runtime (`start_stream` panics with
/// «there is no reactor running»), and events that never reach the phone.
#[test]
fn a_plain_thread_can_start_the_stream() {
    let backend = Backend::start();
    let frames = "event: task:move\ndata: {}\n\n";
    backend.mount(
        Mock::given(method("GET"))
            .and(path("/api/v1/events"))
            .and(header("authorization", "Bearer access-1"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(frames, "text/event-stream")),
    );
    let phone = Phone::default();
    signed_in(&phone);
    let core = core_at(&backend.server.uri(), &phone);
    core.start_stream();
    until("the event arrives", || phone.events.lock().unwrap().contains(&"task:move".to_string()));
    core.stop_stream();
}

/// Sign in, see «My work», close the app, come back, sign out.
///
/// Catches: a session that is not stored or not read back; a lens that does
/// not ask the server; a sign out that leaves the tokens on the phone or
/// does not reach the server.
#[test]
fn a_session_lasts_until_signing_out() {
    let backend = Backend::start();
    workspace(&backend);
    let phone = Phone::default();
    let core = core_at(&backend.server.uri(), &phone);
    assert_eq!(core.gate(), Gate::SignIn);
    block_on(core.login("ana".into(), "password-1".into())).unwrap();
    block_on(core.open_workspace());
    assert!(core.my_work_groups(TaskFilter::default(), Locale::En).is_empty());
    assert_eq!(core.my_work_empty_reason(), "work:myWork.nothingHere");
    drop(core);

    let core = core_at(&backend.server.uri(), &phone);
    assert_eq!(core.session().unwrap().username, "ana");
    block_on(core.open_workspace());
    block_on(core.show_lens(WorkLens::Watching));
    let groups = core.my_work_groups(TaskFilter::default(), Locale::En);
    assert_eq!(groups[0].rows[0].title, "Followed");

    block_on(core.logout());
    assert_eq!(core.gate(), Gate::SignIn);
    assert_eq!(phone.stored_session(), None);
    assert!(backend.paths().contains(&"/api/v1/auth/logout".to_string()));
    assert_eq!(phone.sessions.lock().unwrap().last(), Some(&None));
}

/// Catches: a listener that throws cutting short what the core was doing.
#[test]
fn a_listener_that_throws_only_loses_its_notice() {
    let backend = Backend::start();
    workspace(&backend);
    let phone = Phone { listener_throws: true, ..Phone::default() };
    let core = core_at(&backend.server.uri(), &phone);
    block_on(core.login("ana".into(), "password-1".into())).unwrap();
    block_on(core.open_workspace());
    block_on(core.show_lens(WorkLens::Watching));
    assert_eq!(core.my_work().tasks.len(), 1);
}

/// Catches: an unreadable store closing the app at start.
#[test]
fn a_store_that_cannot_be_read_is_nobody_signed_in() {
    let phone = Phone { reads_throw: true, ..Phone::default() };
    signed_in(&phone);
    assert_eq!(core_at("http://127.0.0.1:9", &phone).gate(), Gate::SignIn);
}

/// Answers `expired-token` first and holds the refresh until told.
fn server_that_holds_the_refresh() -> (String, Receiver<()>, Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let uri = format!("http://{}", listener.local_addr().unwrap());
    let (arrived, refresh_arrived) = channel();
    let (release, released) = channel::<()>();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && socket.read_exact(&mut byte).is_ok() {
                head.push(byte[0]);
            }
            let refreshing = String::from_utf8_lossy(&head).contains("/auth/refresh");
            let (status, body) = if refreshing {
                arrived.send(()).unwrap();
                let _ = released.recv();
                ("200 OK", json!({ "success": true, "data": { "accessToken": "access-2", "refreshToken": "refresh-2" } }))
            } else {
                ("401 Unauthorized", json!({ "success": false, "error": "expired-token" }))
            };
            let body = body.to_string();
            let _ = write!(socket, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (uri, refresh_arrived, release)
}

/// A screen that goes away cancels its call halfway through a refresh. The
/// new token is stored anyway: the old one is already spent.
///
/// Catches: running the core's work inside the caller's future.
#[test]
fn a_cancelled_call_still_stores_the_renewed_token() {
    let (uri, refresh_arrived, release) = server_that_holds_the_refresh();
    let phone = Phone::default();
    signed_in(&phone);
    let core = core_at(&uri, &phone);
    {
        let mut call = Box::pin(core.me());
        let _ = call.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        refresh_arrived.recv_timeout(Duration::from_secs(20)).expect("the refresh was asked for");
    }
    release.send(()).unwrap();
    until("the renewed token is stored", || phone.stored_session().unwrap()["refreshToken"] == "refresh-2");
}

/// Catches: a release build that sends a password in the clear.
#[test]
fn plain_http_has_to_be_asked_for() {
    let config = MobileConfig { base_url: "http://127.0.0.1:9".into(), allow_plain_http: false };
    let refused = CacCore::new(config, Box::new(Phone::default()), Box::new(Phone::default())).err();
    assert_eq!(refused, Some(CacError::InsecureUrl));
}

/// Catches: losing the server's code on the way out, and with it the phrase in
/// the reader's language.
#[test]
fn a_refusal_keeps_its_code_and_is_said_in_the_readers_language() {
    let backend = Backend::start();
    backend.mount(Mock::given(method("POST")).and(path("/api/v1/auth/login")).respond_with(
        ResponseTemplate::new(409).set_body_json(json!({ "success": false, "error": "subtasks-open", "message": "Raw" })),
    ));
    let core = core_at(&backend.server.uri(), &Phone::default());
    let error = block_on(core.login("ana".into(), "password-1".into())).unwrap_err();
    assert!(matches!(&error, CacError::Server { status: 409, code, .. } if code == "subtasks-open"));
    let said = cac_mobile::error_phrase(Locale::Es, error, None);
    assert_eq!(said, cac_core::text(Locale::Es, "errors:subtasks-open"));
    assert_ne!(said, "Raw");
}
