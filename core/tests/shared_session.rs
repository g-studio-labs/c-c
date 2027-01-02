//! Two cores over one storage: what two tabs of the web are.
//!
//! The server rotates the refresh each time it is used, and takes one that
//! comes back later for a stolen one: it ends the session everywhere. So the
//! tabs renew one at a time, and each looks at what is stored before asking.
//! Here the storage and its lock are made up; the browser's are in `wasm/`.

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cac_core::{ApiError, Config, Core, Listener, RefreshTurn, RefreshTurnFuture, Session, SharedStorage, Storage, SESSION_KEY};
use serde_json::{json, Value};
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
    tab_waiting(server, disk, Duration::from_secs(600))
}

fn tab_waiting(server: &MockServer, disk: &Arc<Disk>, turn_wait: Duration) -> Tab {
    let heard = Arc::new(Recorder::default());
    let mut config = Config::new(front(&server.uri()));
    // Never by the clock: the tests that want it to run out say so.
    config.refresh_turn_wait = turn_wait;
    let core = Core::new(config, disk.clone(), heard.clone()).unwrap();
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

/// A tab the browser froze while it held the turn: the one being looked at
/// goes on without it, and more than once.
///
/// Breakages it catches: waiting for the turn with no deadline; or giving up
/// at the deadline without a token.
#[tokio::test]
async fn a_frozen_tab_does_not_freeze_the_others() {
    let (server, disk, _first, _second) = two_tabs().await;
    let seen = tab_waiting(&server, &disk, Duration::from_millis(50));
    mount_tasks(&server, "new-access").await;
    mount_refresh(&server, "old-refresh", pair("new-access", "new-refresh"), 1).await;
    mount_refresh(&server, "new-refresh", pair("newest-access", "newest-refresh"), 1).await;
    let _frozen = disk.turn.clone().lock_owned().await;

    let answered = tokio::time::timeout(Duration::from_secs(60), load(&seen.core)).await;
    assert_eq!(answered.expect("still waiting for the frozen tab"), Ok(200));
    let again = tokio::time::timeout(Duration::from_secs(60), seen.core.refresh_access_token()).await;
    assert_eq!(again.expect("its own turn stayed taken").as_deref(), Some("newest-access"));
}

/// Breakage it catches: when the turn does not come, spending the refresh in
/// hand without looking at what the one that held it left stored.
#[tokio::test]
async fn without_the_turn_what_is_stored_still_counts() {
    let (server, disk, first, _second) = two_tabs().await;
    let seen = tab_waiting(&server, &disk, Duration::from_millis(50));
    first.core.sign_in(person("ana"), "new-access".into(), "new-refresh".into()).unwrap();
    let _frozen = disk.turn.clone().lock_owned().await;

    assert_eq!(seen.core.refresh_access_token().await.as_deref(), Some("new-access"));
    assert!(server.received_requests().await.unwrap().is_empty());
}

/// The first try fails on its way, and by then another tab has renewed.
///
/// Breakage it catches: insisting with a refresh that is already spent, which
/// the server takes for a stolen one.
#[tokio::test]
async fn a_renewal_is_not_insisted_on_with_a_spent_refresh() {
    let server = MockServer::start().await;
    let disk = Arc::new(Disk::default());
    let other = tab(&server, &disk);
    // Cuts the connection once the other tab has renewed.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (count, renewed) = (asked.clone(), other.core.clone());
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            socket.readable().await.unwrap();
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                renewed.sign_in(person("ana"), "new-access".into(), "new-refresh".into()).unwrap();
            }
        }
    });
    let core = Core::new(Config::new(format!("http://{address}")), disk.clone(), Arc::new(Recorder::default())).unwrap();
    core.sign_in(person("ana"), "old-access".into(), "old-refresh".into()).unwrap();

    assert_eq!(core.refresh_access_token().await.as_deref(), Some("new-access"));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

async fn mount_logout(server: &MockServer, answer: ResponseTemplate) {
    Mock::given(method("POST")).and(path("/api/v1/auth/logout")).respond_with(answer).mount(server).await;
}

/// Breakage it catches: Ana leaving here taking away the session of whoever
/// came in in another tab while the server was being told.
#[tokio::test(flavor = "multi_thread")]
async fn leaving_does_not_take_away_who_came_in_in_another_tab() {
    for newcomer in ["bob", "ana"] {
        let (server, disk, first, second) = two_tabs().await;
        let told = Gate::default();
        mount_logout(&server, told.hold(ResponseTemplate::new(200))).await;

        let core = first.core.clone();
        let leaving = tokio::spawn(async move { core.logout().await });
        gated::until("the server is being told", || told.held() == 1).await;
        second.core.sign_in(person(newcomer), "their-access".into(), "their-refresh".into()).unwrap();
        told.open();
        leaving.await.unwrap();

        assert!(disk.get(SESSION_KEY).expect("their session was deleted").contains("their-refresh"));
        assert_eq!(first.core.access_token().as_deref(), Some("their-access"), "{newcomer}");
    }
}

/// Breakage it catches: a renewal that lands after leaving storing its pair
/// and putting the person back in.
#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_on_its_way_does_not_bring_back_who_left() {
    let (server, disk, first, _second) = two_tabs().await;
    mount_logout(&server, ResponseTemplate::new(200)).await;
    let renewal = Gate::default();
    mount_refresh(&server, "old-refresh", renewal.hold(pair("new-access", "new-refresh")), 1).await;

    let core = first.core.clone();
    let refreshing = tokio::spawn(async move { core.refresh_access_token().await });
    gated::until("the renewal is on its way", || renewal.held() == 1).await;
    first.core.logout().await;
    renewal.open();

    assert_eq!(refreshing.await.unwrap(), None);
    assert_eq!(first.core.session(), None);
    assert_eq!(disk.get(SESSION_KEY), None);
    assert_eq!(first.heard.seen(), [Some("ana".to_string()), None]);
}

/// Breakage it catches: with the storage full, leaving and finding the pair
/// from before still stored.
#[tokio::test]
async fn leaving_takes_the_older_pair_that_stayed_stored() {
    let (server, disk, first, _second) = two_tabs().await;
    mount_refresh(&server, "old-refresh", pair("new-access", "new-refresh"), 1).await;
    let refused = ResponseTemplate::new(401).set_body_string(r#"{"success":false,"error":"invalid-token"}"#);
    mount_refresh(&server, "new-refresh", refused, 1).await;
    disk.full.store(true, Ordering::SeqCst);

    first.core.refresh_access_token().await.unwrap();
    assert_eq!(first.core.refresh_access_token().await, None);
    assert_eq!((first.core.session(), disk.get(SESSION_KEY)), (None, None));
}

/// Breakages it catches: giving Bob's token to who was refused Ana's; and
/// giving nothing for one of hers that is not the latest.
#[tokio::test]
async fn a_refused_token_is_only_renewed_for_whose_it_was() {
    let (server, _disk, first, second) = two_tabs().await;
    mount_refresh(&server, "old-refresh", pair("new-access", "new-refresh"), 1).await;

    assert_eq!(first.core.refresh_refused_token("old-access").await.as_deref(), Some("new-access"));
    assert_eq!(first.core.refresh_refused_token("old-access").await.as_deref(), Some("new-access"));
    second.core.sign_in(person("bob"), "bob-access".into(), "bob-refresh".into()).unwrap();
    first.core.follow_storage();
    assert_eq!(first.core.refresh_refused_token("new-access").await, None);
}

fn fine(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

/// Everything Ana has on the server, each answer kept back by `gate`. Bob's
/// token gets nothing but refusals: what he sees can only be hers.
async fn mount_world_of_ana(server: &MockServer, gate: &Gate) {
    let org = json!({ "id": "o1", "name": "Ana's", "slug": "o1", "role": "admin", "memberCount": 1, "createdAt": "2026-01-01T00:00:00Z", "timezone": "" });
    let space = json!({ "id": "a", "orgId": "o1", "name": "Ana's space", "color": "#888", "people": [], "folders": [],
        "lists": [{ "id": "l1", "name": "tasks", "openCount": 1, "taskCount": 1 }] });
    let row = json!({ "id": "t1", "seq": 1, "title": "Ana's task", "priority": "medium", "status": "pending", "statusName": "Open", "statusKind": "open",
        "listId": "l1", "listName": "tasks", "spaceId": "a", "spaceName": "Ana's space", "updatedAt": "2026-01-01T00:00:00Z" });
    let detail = json!({ "task": { "id": "t1", "orgId": "o1", "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z", "listId": "l1", "seq": 1, "title": "Ana's task", "status": "pending", "priority": "medium", "visibility": "internal" },
        "listName": "tasks", "spaceName": "Ana's space", "status": { "id": "s1", "listId": "l1", "name": "Open", "kind": "open", "status": "pending" } });
    for (route, data) in [
        ("/api/v1/organizations/", json!([org])),
        ("/api/v1/task-spaces/", json!([space])),
        ("/api/v1/tasks/", json!([row])),
        ("/api/v1/tasks/t1", detail),
        ("/api/v1/docs/", json!({ "space:a": { "written": true } })),
        ("/api/v1/docs/space/a", json!({ "doc": null, "tabs": [{ "key": "overview", "body": "Ana's words" }], "decisions": [] })),
        ("/api/v1/docs/space/a/pages", json!([])),
        ("/api/v1/notifications/", json!({ "items": [], "unread": 3 })),
        ("/api/v1/invitations/", json!([])),
    ] {
        Mock::given(method("GET")).and(path(route)).and(header("authorization", "Bearer old-access")).respond_with(gate.hold(fine(data))).mount(server).await;
    }
    mount_logout(server, ResponseTemplate::new(200)).await;
}

/// All there is to see, as text: also what was last told of it.
fn seen(core: &Core) -> Vec<(&'static str, String)> {
    let mut all = vec![
        ("orgs", format!("{:?}", core.orgs().state())),
        ("tree", format!("{:?}", core.tree().state())),
        ("my work", format!("{:?}", core.my_work().state())),
        ("task", format!("{:?}", core.tasks().state())),
        ("docs", format!("{:?}", core.docs().state())),
        ("notes", format!("{:?}", core.notes().state())),
        ("counters", format!("{:?}", core.counters().state())),
        ("comms", format!("{:?}", core.comms().state())),
        ("thread", format!("{:?}", core.chat().state())),
        ("inbox", format!("{:?}", core.inbox().state())),
        ("requests", format!("{:?}", core.requests().state())),
        ("wall", format!("{:?}", core.wall().state())),
        ("overview", format!("{:?}", core.overview().state())),
        ("org skills", format!("{:?}", core.org_skills().state())),
        ("voice", format!("{:?}", core.voice().state())),
    ];
    #[cfg(feature = "servers")]
    all.push(("platform", format!("{:?}", core.platform().state())));
    all
}

/// Remembers the last thing it was told of the pieces a screen paints.
#[derive(Default)]
struct Screen(Mutex<HashMap<&'static str, String>>);

macro_rules! paints {
    ($($event:ident $name:literal $state:ty;)*) => {
        impl Listener for Screen {
            fn session_changed(&self, _: Option<Session>) {}
            $(fn $event(&self, state: $state) {
                self.0.lock().unwrap().insert($name, format!("{state:?}"));
            })*
        }
    };
}
paints! {
    orgs_changed "orgs" cac_core::OrgsState;
    tree_changed "tree" cac_core::TreeState;
    my_work_changed "my work" cac_core::MyWorkState;
    task_changed "task" cac_core::TaskState;
    docs_changed "docs" cac_core::DocsState;
    counters_changed "counters" cac_core::CountersState;
}

async fn everything(core: Core) {
    core.orgs().load().await;
    core.tree().load("o1").await;
    core.my_work().load(Some("o1".into())).await;
    core.tasks().open("t1").await;
    core.counters().load(Some("o1".into())).await;
    core.docs().open("a").await;
}

/// How someone stops being in this tab. The last word is who is in after.
#[derive(Debug, Clone, Copy)]
enum Change {
    BobInAnotherTab,
    BobHere,
    AnaLeavesInAnotherTab,
    AnaLeaves,
    AnaExpires,
}

impl Change {
    const ALL: [Change; 5] = [Change::BobInAnotherTab, Change::BobHere, Change::AnaLeavesInAnotherTab, Change::AnaLeaves, Change::AnaExpires];

    async fn happen(self, here: &Core, there: &Core) {
        let bob = |core: &Core| core.sign_in(person("bob"), "bob-access".into(), "bob-refresh".into()).unwrap();
        match self {
            Change::BobInAnotherTab => bob(there),
            Change::BobHere => bob(here),
            Change::AnaLeavesInAnotherTab => there.logout().await,
            Change::AnaLeaves => here.logout().await,
            Change::AnaExpires => assert_eq!(here.refresh_access_token().await, None),
        }
        here.follow_storage();
    }

    async fn rig(self) -> (MockServer, Gate, Core, Arc<Screen>, Core, Arc<Disk>) {
        let server = MockServer::start().await;
        let disk = Arc::new(Disk::default());
        let gate = Gate::default();
        mount_world_of_ana(&server, &gate).await;
        Mock::given(method("POST")).and(path("/api/v1/auth/refresh")).respond_with(ResponseTemplate::new(401)).mount(&server).await;
        let there = tab(&server, &disk).core;
        there.sign_in(person("ana"), "old-access".into(), "old-refresh".into()).unwrap();
        let screen = Arc::new(Screen::default());
        let here = Core::new(Config::new(front(&server.uri())), disk.clone(), screen.clone()).unwrap();
        (server, gate, here, screen, there, disk)
    }

    /// What someone who has just come in, or nobody, sees.
    fn assert_clean(self, here: &Core, screen: &Screen) {
        let new = Core::new(Config::new(here.base_url()), Arc::new(Disk::default()), Arc::new(Recorder::default())).unwrap();
        let clean = seen(&new);
        assert_eq!(seen(here), clean, "{self:?}");
        for (name, told) in screen.0.lock().unwrap().iter() {
            let (_, clean) = clean.iter().find(|(clean, _)| clean == name).unwrap();
            assert_eq!(told, clean, "{self:?}: what was last told of {name}");
        }
    }
}

/// Breakage it catches: anything of Ana's staying for Bob, or for nobody:
/// her organizations, her tree, the task and the document she had open.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_of_who_left_stays() {
    for change in Change::ALL {
        let (_server, gate, here, screen, there, _disk) = change.rig().await;
        gate.open();
        everything(here.clone()).await;
        for (name, state) in seen(&here).iter().filter(|(name, _)| ["orgs", "tree", "my work", "task", "docs"].contains(name)) {
            assert!(state.contains("Ana's"), "{name} was not there to begin with: {state}");
        }

        change.happen(&here, &there).await;

        change.assert_clean(&here, &screen);
    }
}

/// Breakage it catches: an answer asked for Ana arriving after she left and
/// being painted for whoever is in by then.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_asked_for_who_left_arrives_later() {
    for change in Change::ALL {
        let (_server, gate, here, screen, there, disk) = change.rig().await;
        let loads = [
            tokio::spawn({ let core = here.clone(); async move { core.orgs().load().await } }),
            tokio::spawn({ let core = here.clone(); async move { core.tree().load("o1").await } }),
            tokio::spawn({ let core = here.clone(); async move { core.my_work().load(Some("o1".into())).await } }),
            tokio::spawn({ let core = here.clone(); async move { core.tasks().open("t1").await } }),
        ];
        gated::until("all of it is on its way", || gate.held() >= 4).await;

        change.happen(&here, &there).await;
        gate.open();
        for load in loads {
            load.await.unwrap();
        }

        change.assert_clean(&here, &screen);
        assert_eq!(disk.get("orgs"), None, "{change:?}: her organization would be the next one's");
    }
}

/// Breakage it catches: Bob starting in the organization Ana was looking at.
#[tokio::test]
async fn the_organization_remembered_is_of_who_was_looking_at_it() {
    let (_server, gate, here, _screen, _there, _disk) = Change::AnaLeaves.rig().await;
    gate.open();
    here.orgs().load().await;
    assert_eq!(here.orgs().state().current_org_id.as_deref(), Some("o1"));
    here.logout().await;

    here.sign_in(person("bob"), "bob-access".into(), "bob-refresh".into()).unwrap();
    assert_eq!(here.orgs().state().current_org_id, None);
    here.logout().await;
    here.sign_in(person("ana"), "old-access".into(), "old-refresh".into()).unwrap();
    assert_eq!(here.orgs().state().current_org_id.as_deref(), Some("o1"));
}

/// Breakage it catches: something still running for Ana when she left storing
/// her preferences for the next one.
#[tokio::test]
async fn who_left_stores_nothing_more() {
    let (_server, gate, here, _screen, _there, _disk) = Change::AnaLeaves.rig().await;
    gate.open();
    let hers = here.my_work();
    here.logout().await;
    hers.set_lens(cac_core::WorkLens::Watching);

    here.sign_in(person("bob"), "bob-access".into(), "bob-refresh".into()).unwrap();
    assert_eq!(here.my_work().state().lens, cac_core::MyWorkState::default().lens);
}

/// Breakage it catches: sending Ana's file again with Bob's token.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_never_sent_again_as_someone_else() {
    for heard_before_renewing in [true, false] {
        let (server, gate, here, _screen, there, _disk) = Change::BobInAnotherTab.rig().await;
        gate.open();
        here.tasks().open("t1").await;
        let refused = Gate::default();
        let expired = ResponseTemplate::new(401).set_body_string(r#"{"success":false,"error":"expired-token"}"#);
        Mock::given(method("POST")).and(path("/api/v1/tasks/t1/attachments")).respond_with(refused.hold(expired)).expect(1).mount(&server).await;

        let core = here.clone();
        let sending = tokio::spawn(async move { core.tasks().attach("plan.pdf", b"%PDF-1.7".to_vec()).await });
        gated::until("the file is on its way", || refused.held() == 1).await;
        there.sign_in(person("bob"), "bob-access".into(), "bob-refresh".into()).unwrap();
        if heard_before_renewing {
            here.follow_storage();
        }
        refused.open();

        assert_eq!(sending.await.unwrap().unwrap_err(), ApiError::SessionExpired);
    }
}

/// Breakage it catches: a core with no servers in it asking for them, which
/// the web may not. Only says something without the feature.
#[cfg(not(feature = "servers"))]
#[tokio::test]
async fn without_the_servers_nobody_asks_for_them() {
    let (server, gate, here, _screen, _there, _disk) = Change::AnaLeaves.rig().await;
    gate.open();
    here.counters().load(Some("o1".into())).await;

    let asked = server.received_requests().await.unwrap();
    assert!(asked.iter().any(|request| request.url.path() == "/api/v1/notifications/"));
    assert!(!asked.iter().any(|request| request.url.path().starts_with("/api/v1/servers")));
}

/// Breakage it catches: a screen painted with the session of one and the
/// organizations of the next, because someone came in between two reads.
#[tokio::test]
async fn what_is_read_at_once_is_of_one_person() {
    let (_server, _disk, tab, _other) = two_tabs().await;
    let core = tab.core;
    let (before, _) = core.at_once(|core| core.session());
    let reads = std::cell::Cell::new(0);
    let (visit, (first, last)) = core.at_once(|now| {
        let first = now.session();
        reads.set(reads.get() + 1);
        if reads.get() == 1 {
            core.sign_in(person("bob"), "bob-access".into(), "bob-refresh".into()).unwrap();
        }
        (first, now.session())
    });
    assert_eq!((first, last), (Some(person("bob")), Some(person("bob"))));
    assert_ne!(visit, before);
    core.sign_in(person("bob"), "newer-access".into(), "newer-refresh".into()).unwrap();
    assert_eq!(core.at_once(|_| ()).0, visit, "nobody left");
}
