//! Two cores over one storage: what two tabs of the web are.
//!
//! The server rotates the refresh each time it is used, and takes one that
//! comes back later for a stolen one: it ends the session everywhere. So the
//! tabs renew one at a time, and each looks at what is stored before asking.
//! Here the storage and its lock are made up; the browser's are in `wasm/`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cac_core::{ApiError, Config, Core, Listener, RefreshTurn, RefreshTurnFuture, Session, SharedStorage, Storage, SESSION_KEY};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

#[path = "support/gated.rs"]
mod gated;
use gated::{front, Gate};

#[derive(Default)]
struct Disk {
    values: Mutex<HashMap<String, String>>,
    turn: Arc<tokio::sync::Mutex<()>>,
    full: AtomicBool,
}

impl Storage for Disk {
    fn get(&self, key: &str) -> Option<String> {
        self.values.lock().unwrap().get(key).cloned()
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        if self.full.load(Ordering::SeqCst) {
            return Err("full".into());
        }
        self.values.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }
    fn remove(&self, key: &str) {
        self.values.lock().unwrap().remove(key);
    }
    fn shared(&self) -> Option<&dyn SharedStorage> {
        Some(self)
    }
}

impl SharedStorage for Disk {
    fn refresh_turn(&self) -> RefreshTurnFuture {
        let turn = self.turn.clone();
        Box::pin(async move { Box::new(turn.lock_owned().await) as RefreshTurn })
    }
}

#[derive(Default)]
struct Recorder(Mutex<Vec<Option<String>>>);

impl Recorder {
    fn seen(&self) -> Vec<Option<String>> {
        self.0.lock().unwrap().clone()
    }
}

impl Listener for Recorder {
    fn session_changed(&self, session: Option<Session>) {
        self.0.lock().unwrap().push(session.map(|session| session.username));
    }
}

fn person(id: &str) -> Session {
    serde_json::from_value(serde_json::json!({ "id": id, "username": id })).unwrap()
}

struct Tab {
    core: Core,
    heard: Arc<Recorder>,
}

fn tab(server: &MockServer, disk: &Arc<Disk>) -> Tab {
    let heard = Arc::new(Recorder::default());
    let core = Core::new(Config::new(front(&server.uri())), disk.clone(), heard.clone()).unwrap();
    Tab { core, heard }
}

/// Two tabs with Ana inside, both with the pair `old-access` / `old-refresh`.
async fn two_tabs() -> (MockServer, Arc<Disk>, Tab, Tab) {
    let server = MockServer::start().await;
    let disk = Arc::new(Disk::default());
    let first = tab(&server, &disk);
    first.core.sign_in(person("ana"), "old-access".into(), "old-refresh".into()).unwrap();
    let second = tab(&server, &disk);
    assert_eq!(second.core.session(), Some(person("ana")));
    (server, disk, first, second)
}

/// `/api/v1/tasks/`: fine with `good`, expired with anything else.
async fn mount_tasks(server: &MockServer, good: &'static str) {
    Mock::given(method("GET"))
        .and(path("/api/v1/tasks/"))
        .respond_with(move |request: &Request| {
            let bearer = request.headers.get("authorization").and_then(|v| v.to_str().ok());
            if bearer == Some(format!("Bearer {good}").as_str()) {
                ResponseTemplate::new(200).set_body_string(r#"{"success":true,"data":[]}"#)
            } else {
                ResponseTemplate::new(401).set_body_string(r#"{"success":false,"error":"expired-token","message":"Unauthorized"}"#)
            }
        })
        .mount(server)
        .await;
}

fn pair(access: &str, refresh: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_string(serde_json::json!({ "success": true, "data": { "accessToken": access, "refreshToken": refresh } }).to_string())
}

/// `POST /auth/refresh` with exactly this refresh, exactly this many times.
async fn mount_refresh(server: &MockServer, refresh: &str, answer: ResponseTemplate, times: u64) {
    Mock::given(method("POST"))
        .and(path("/api/v1/auth/refresh"))
        .and(header("authorization", format!("Bearer {refresh}").as_str()))
        .respond_with(answer)
        .expect(times)
        .mount(server)
        .await;
}

async fn load(core: &Core) -> Result<u16, ApiError> {
    core.request("GET", "/api/v1/tasks/", None, true).await.map(|reply| reply.status)
}

fn token_that_ended_in_2020() -> &'static str {
    // {"alg":"none"} . {"exp":1577836800} . x
    "eyJhbGciOiJub25lIn0.eyJleHAiOjE1Nzc4MzY4MDB9.x"
}

/// Breakages it catches: no lock between tabs; or a lock that does not read
/// the storage again once it has the turn.
#[tokio::test(flavor = "multi_thread")]
async fn two_tabs_that_expire_together_refresh_once() {
    let (server, disk, first, second) = two_tabs().await;
    mount_tasks(&server, "new-access").await;
    let renewal = Gate::default();
    mount_refresh(&server, "old-refresh", renewal.hold(pair("new-access", "new-refresh")), 1).await;

    let calls = [first.core.clone(), second.core.clone()].map(|core| tokio::spawn(async move { load(&core).await }));
    gated::until("a refresh is on its way", || renewal.held() >= 1).await;
    loop {
        let asked = server.received_requests().await.unwrap_or_default();
        if asked.iter().filter(|request| request.url.path() == "/api/v1/tasks/").count() >= 2 {
            break;
        }
        tokio::task::yield_now().await;
    }
    renewal.open();

    for call in calls {
        assert_eq!(call.await.unwrap(), Ok(200));
    }
    assert!(disk.get(SESSION_KEY).unwrap().contains("new-refresh"));
}

/// Breakage it catches: a tab that comes back after a while presenting the
/// refresh another one already spent.
#[tokio::test]
async fn a_tab_left_behind_takes_the_pair_another_renewed() {
    let (server, _disk, first, second) = two_tabs().await;
    mount_tasks(&server, "new-access").await;
    mount_refresh(&server, "old-refresh", pair("new-access", "new-refresh"), 1).await;

    assert_eq!(load(&first.core).await, Ok(200));
    assert_eq!(load(&second.core).await, Ok(200));

    assert_eq!(second.core.access_token().as_deref(), Some("new-access"));
    assert_eq!(second.heard.seen(), [Some("ana".to_string())], "whoever copies the token hears of it");
}

/// Both tabs slept: what is stored is newer, and expired too.
///
/// Breakages it catches: answering with that token, which fails in front of
/// the person; renewing with the refresh in hand and not with the stored one.
#[tokio::test]
async fn a_stored_pair_that_expired_too_is_renewed() {
    let (server, _disk, first, second) = two_tabs().await;
    mount_tasks(&server, "newest-access").await;
    mount_refresh(&server, "old-refresh", pair(token_that_ended_in_2020(), "new-refresh"), 1).await;
    mount_refresh(&server, "new-refresh", pair("newest-access", "newest-refresh"), 1).await;

    first.core.refresh_access_token().await.unwrap();
    assert_eq!(load(&second.core).await, Ok(200));
}

/// Breakage it catches: a refusal of the old pair closing, for every tab, the
/// session another has just opened.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_refusal_does_not_close_what_another_tab_opened() {
    let (server, disk, first, second) = two_tabs().await;
    let late = Gate::default();
    let refused = ResponseTemplate::new(401).set_body_string(r#"{"success":false,"error":"invalid-token"}"#);
    mount_refresh(&server, "old-refresh", late.hold(refused), 1).await;

    let core = first.core.clone();
    let refreshing = tokio::spawn(async move { core.refresh_access_token().await });
    gated::until("the old refresh is on its way", || late.held() == 1).await;
    second.core.sign_in(person("ana"), "fresh-access".into(), "fresh-refresh".into()).unwrap();
    late.open();

    assert_eq!(refreshing.await.unwrap().as_deref(), Some("fresh-access"));
    assert!(disk.get(SESSION_KEY).expect("the session was closed").contains("fresh-refresh"));
}

/// Breakages it catches: not hearing that the other tab left or came in; and
/// telling the page again of a session it already has.
#[tokio::test]
async fn a_tab_follows_the_others_in_and_out() {
    let (server, disk, first, second) = two_tabs().await;
    Mock::given(method("POST")).and(path("/api/v1/auth/logout")).respond_with(ResponseTemplate::new(200)).mount(&server).await;

    first.core.logout().await;
    second.core.follow_storage();
    assert_eq!(second.core.session(), None);

    first.core.sign_in(person("bob"), "bob-access".into(), "bob-refresh".into()).unwrap();
    second.core.follow_storage();
    assert_eq!(second.core.session(), Some(person("bob")));
    second.core.follow_storage();
    assert_eq!(second.heard.seen(), [None, Some("bob".to_string())], "once each");
    assert!(disk.get(SESSION_KEY).unwrap().contains("bob-refresh"));
}

/// Breakage it catches: repeating Ana's request with Bob's token, because Bob
/// came in from another tab while it was failing.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_is_never_repeated_as_someone_else() {
    for heard_before_renewing in [true, false] {
        let (server, _disk, first, second) = two_tabs().await;
        let expired = Gate::default();
        let answer = ResponseTemplate::new(401).set_body_string(r#"{"success":false,"error":"expired-token"}"#);
        Mock::given(method("POST")).and(path("/api/v1/tasks/")).respond_with(expired.hold(answer)).expect(1).mount(&server).await;

        let core = first.core.clone();
        let creating = tokio::spawn(async move { core.request("POST", "/api/v1/tasks/", Some("{}".into()), true).await });
        gated::until("the request is on its way", || expired.held() == 1).await;
        second.core.sign_in(person("bob"), "bob-access".into(), "bob-refresh".into()).unwrap();
        if heard_before_renewing {
            first.core.follow_storage();
        }
        expired.open();

        assert_eq!(creating.await.unwrap(), Err(ApiError::SessionExpired));
        assert_eq!(first.core.session(), Some(person("bob")));
    }
}

/// Whoever asks for the token alone (an upload outside the core) has no other
/// guard: Ana's file would go up as Bob's.
#[tokio::test]
async fn a_refresh_never_answers_with_the_token_of_someone_else() {
    let (server, _disk, first, second) = two_tabs().await;
    second.core.sign_in(person("bob"), "bob-access".into(), "bob-refresh".into()).unwrap();

    assert_eq!(first.core.refresh_access_token().await, None);
    assert_eq!(first.core.session(), Some(person("bob")));
    assert!(server.received_requests().await.unwrap().is_empty(), "nothing to renew for Ana");
}

/// Breakage it catches: with the storage full, going back to the stored pair,
/// which is the spent one.
#[tokio::test]
async fn a_pair_that_could_not_be_stored_is_not_traded_for_the_spent_one() {
    let (server, disk, first, _) = two_tabs().await;
    mount_refresh(&server, "old-refresh", pair("new-access", "new-refresh"), 1).await;
    mount_refresh(&server, "new-refresh", pair("newest-access", "newest-refresh"), 1).await;
    disk.full.store(true, Ordering::SeqCst);

    assert_eq!(first.core.refresh_access_token().await.as_deref(), Some("new-access"));
    assert_eq!(first.core.refresh_access_token().await.as_deref(), Some("newest-access"));
}

/// Breakages it catches: `/auth/me` storing the old pair over the renewed one;
/// logging out with a refresh that is already spent.
#[tokio::test]
async fn a_tab_left_behind_never_writes_or_sends_its_old_pair() {
    let (server, disk, first, second) = two_tabs().await;
    first.core.sign_in(person("ana"), "new-access".into(), "new-refresh".into()).unwrap();

    second.core.update_session(Session { name: Some("Ana".into()), ..person("ana") }).unwrap();
    let stored = disk.get(SESSION_KEY).unwrap();
    assert!(stored.contains("new-refresh") && stored.contains("Ana"), "{stored}");
    second.core.update_session(person("bob")).unwrap();
    assert_eq!(second.core.session().unwrap().id, "ana", "a late `/auth/me` of whoever was in before");

    Mock::given(method("POST"))
        .and(path("/api/v1/auth/logout"))
        .and(header("authorization", "Bearer newest-refresh"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    first.core.sign_in(person("ana"), "newest-access".into(), "newest-refresh".into()).unwrap();
    second.core.logout().await;
}

/// Breakages it catches: the second tab storing the pair of the old version
/// over the one the first has already renewed; reading it before its turn.
#[tokio::test]
async fn only_one_tab_adopts_the_session_of_the_old_version() {
    let server = MockServer::start().await;
    let disk = Arc::new(Disk::default());
    let (first, second) = (tab(&server, &disk), tab(&server, &disk));
    let legacy = || Some((person("ana"), "old-access".to_string(), "old-refresh".to_string()));
    mount_refresh(&server, "old-refresh", pair("new-access", "new-refresh"), 1).await;

    assert_eq!(first.core.adopt_legacy_session_with(legacy).await, Ok(true));
    first.core.refresh_access_token().await.unwrap();
    assert_eq!(second.core.adopt_legacy_session_with(|| panic!("someone is already in")).await, Ok(false));

    assert_eq!(second.core.access_token().as_deref(), Some("new-access"));
    assert!(disk.get(SESSION_KEY).unwrap().contains("new-refresh"));
}
