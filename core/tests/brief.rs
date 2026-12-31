//! «Hoy», the morning brief, against a fake server (command-and-control-601).
//!
//! Each test names the breakage it catches, checked by breaking the code on
//! purpose (`/mutar`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{Config, Core, Listener, Locale, ServerEvent, Session, Storage, TodayOpened, TodayPhase, TodayTarget, WorkLens, TODAY_ORG_GONE};
use serde_json::{json, Value};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

#[path = "support/gated.rs"]
mod gated;
use gated::{front, until};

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

struct Quiet;

impl Listener for Quiet {
    fn session_changed(&self, _session: Option<Session>) {}
}

fn person(id: &str, username: &str) -> Session {
    serde_json::from_value(json!({ "id": id, "username": username })).unwrap()
}

fn brief(id: &str, day: &str) -> Value {
    let mut brief: Value = serde_json::from_str(include_str!("fixtures/day_brief.json")).unwrap();
    brief["id"] = json!(id);
    brief["day"] = json!(day);
    brief["seenAt"] = Value::Null;
    brief
}

fn answer(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data }))
}

async fn signed_in_as_ana() -> (MockServer, Core) {
    let server = MockServer::start().await;
    let core = Core::new(Config::new(front(&server.uri())), Arc::new(MemoryStorage::default()), Arc::new(Quiet)).unwrap();
    core.sign_in(person("u-ana", "ana"), "access-ana".into(), "refresh-ana".into()).unwrap();
    (server, core)
}

async fn brief_reads(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().iter().filter(|r: &&Request| r.url.path() == "/api/v1/me/brief").count()
}

async fn seen_posts(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r: &&Request| r.url.path() == "/api/v1/me/brief/seen")
        .map(|r| r.url.query().unwrap_or("").to_string())
        .collect()
}

/// Logging out leaves no brief behind, and keeps the lens, which is this
/// machine's preference. Breakage it catches: leaving not clearing «Mi
/// trabajo», so the next person to sign in sees the previous one's brief
/// (titles, request codes, Basecamp threads of organizations they don't
/// have) until theirs arrives.
#[tokio::test]
async fn logging_out_forgets_the_brief() {
    let (server, core) = signed_in_as_ana().await;
    Mock::given(method("GET")).and(path("/api/v1/me/brief")).respond_with(answer(brief("b-ana", "2026-12-14"))).mount(&server).await;
    core.my_work().set_lens(WorkLens::Watching);
    core.my_work().load_brief().await;
    assert_eq!(core.my_work().state().brief.map(|b| b.id).as_deref(), Some("b-ana"));

    core.logout().await;

    let state = core.my_work().state();
    assert_eq!(state.brief, None);
    assert_eq!(state.lens, WorkLens::Watching);
}

/// Bea comes in after Ana without Ana logging out, and her brief does not
/// load: Ana's is not on screen, neither while Bea's is asked for nor after
/// it fails. Breakage it catches: `sign_in` keeping «Mi trabajo» across
/// people.
#[tokio::test]
async fn a_failed_load_never_keeps_someone_elses_brief() {
    let (server, core) = signed_in_as_ana().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/me/brief"))
        .and(header("authorization", "Bearer access-ana"))
        .respond_with(answer(brief("b-ana", "2026-12-14")))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/me/brief"))
        .and(header("authorization", "Bearer access-bea"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({ "success": false, "error": "boom", "message": "boom" })))
        .mount(&server)
        .await;
    core.my_work().load_brief().await;
    assert!(core.my_work().state().brief.is_some());

    core.sign_in(person("u-bea", "bea"), "access-bea".into(), "refresh-bea".into()).unwrap();
    assert_eq!(core.my_work().state().brief, None, "Bea sees Ana's brief before hers arrives");
    core.my_work().load_brief().await;

    assert_eq!(core.my_work().state().brief, None);
}

/// The same person's brief survives a failed reload: it is still theirs.
/// Breakage it catches: dropping the brief on every hiccup of the network.
#[tokio::test]
async fn a_failed_reload_keeps_your_own_brief() {
    let (server, core) = signed_in_as_ana().await;
    Mock::given(method("GET")).and(path("/api/v1/me/brief")).respond_with(answer(brief("b-ana", "2026-12-14"))).up_to_n_times(1).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/me/brief")).respond_with(ResponseTemplate::new(503)).mount(&server).await;
    core.my_work().load_brief().await;
    core.my_work().load_brief().await;

    assert_eq!(core.my_work().state().brief.map(|b| b.id).as_deref(), Some("b-ana"));
}

/// `brief:ready` from the stream reads the brief again. Breakage it catches:
/// the stream ignoring the event, so an app opened before 08:00 (or open
/// since yesterday) never shows today's brief.
#[tokio::test(flavor = "multi_thread")]
async fn a_brief_ready_event_reloads_the_brief() {
    let (server, core) = signed_in_as_ana().await;
    Mock::given(method("GET")).and(path("/api/v1/me/brief")).respond_with(answer(Value::Null)).up_to_n_times(1).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/me/brief")).respond_with(answer(brief("b-today", "2026-12-14"))).mount(&server).await;
    core.my_work().load_brief().await;
    assert_eq!(core.my_work().state().brief, None);

    core.stream().deliver(ServerEvent { event: "brief:ready".into(), data: json!({ "type": "brief:ready", "data": { "day": "2026-12-14" } }).to_string() });

    let work = core.my_work();
    until("the brief reloads", || work.state().brief.is_some()).await;
    assert_eq!(work.state().brief.map(|b| b.id).as_deref(), Some("b-today"));
}

/// When the local day turns, the brief is read again; on the same day it
/// is not. Breakage it catches: never asking again (yesterday's brief stays
/// as «Hoy») or asking on every ping.
#[tokio::test]
async fn a_new_local_day_reads_the_brief_again() {
    let (server, core) = signed_in_as_ana().await;
    Mock::given(method("GET")).and(path("/api/v1/me/brief")).respond_with(answer(brief("b1", "2026-12-14"))).mount(&server).await;
    let today = chrono::Local::now().date_naive();
    core.my_work().new_day(today).await;
    assert_eq!(brief_reads(&server).await, 0, "a brief nobody asked for is not followed");

    core.my_work().load_brief().await;
    core.my_work().new_day(today).await;
    assert_eq!(brief_reads(&server).await, 1);

    core.my_work().new_day(today.succ_opt().unwrap()).await;
    assert_eq!(brief_reads(&server).await, 2);
    core.my_work().new_day(today.succ_opt().unwrap()).await;
    assert_eq!(brief_reads(&server).await, 2);
}

/// «Visto» marks the day of the brief on screen, never another. Breakage it
/// catches: marking whatever brief is in the state when the click lands,
/// or sending another day.
#[tokio::test]
async fn seen_marks_the_day_on_screen() {
    let (server, core) = signed_in_as_ana().await;
    Mock::given(method("GET")).and(path("/api/v1/me/brief")).respond_with(answer(brief("b2", "2026-12-15"))).mount(&server).await;
    Mock::given(method("POST")).and(path("/api/v1/me/brief/seen")).respond_with(answer(json!({ "seen": true }))).mount(&server).await;
    core.my_work().load_brief().await;

    core.my_work().mark_brief_seen("2026-12-14").await.unwrap();
    assert!(seen_posts(&server).await.is_empty());
    assert_eq!(core.my_work().state().brief.unwrap().seen_at, None);

    core.my_work().mark_brief_seen("2026-12-15").await.unwrap();
    assert_eq!(seen_posts(&server).await, vec!["day=2026-12-15".to_string()]);
    assert!(core.my_work().state().brief.unwrap().seen_at.is_some());
}

/// A task line from an organization this person is no longer in says why it
/// does not open. Breakage it catches: a mute click (the old `None`).
#[tokio::test]
async fn a_task_line_that_cannot_open_says_why() {
    let (_server, core) = signed_in_as_ana().await;

    let opened = core.my_work().open_today(TodayTarget::Task { task_id: "t1".into(), org_id: "o-gone".into() }).await;

    assert_eq!(opened, TodayOpened::Refused { code: TODAY_ORG_GONE.into() });
}

#[test]
fn every_refusal_has_its_own_phrase() {
    use cac_core::{today_refusal_phrase, Locale, TODAY_DOC_UNSAVED};
    for locale in [Locale::Es, Locale::En] {
        let gone = today_refusal_phrase(locale, TODAY_ORG_GONE);
        let unsaved = today_refusal_phrase(locale, TODAY_DOC_UNSAVED);
        assert!(!gone.contains("brief.refused") && !unsaved.contains("brief.refused"), "{gone} / {unsaved}");
        assert_ne!(gone, unsaved);
    }
}

/// Records that «Mi trabajo» was announced.
#[derive(Default)]
struct Counting(Mutex<usize>);

impl Listener for Counting {
    fn session_changed(&self, _session: Option<Session>) {}
    fn my_work_changed(&self, _state: cac_core::MyWorkState) {
        *self.0.lock().unwrap() += 1;
    }
}

/// Breakage it catches: a first load that fails saying nothing, so the screen
/// waits for ever; or reading it as «nothing for today».
#[tokio::test]
async fn a_first_load_that_fails_is_announced_and_said() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/api/v1/me/brief")).respond_with(ResponseTemplate::new(503)).mount(&server).await;
    let heard = Arc::new(Counting::default());
    let core = Core::new(Config::new(front(&server.uri())), Arc::new(MemoryStorage::default()), heard.clone()).unwrap();
    core.sign_in(person("u-ana", "ana"), "access-ana".into(), "refresh-ana".into()).unwrap();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    assert_eq!(core.my_work().today_brief(Locale::En, today).phase, TodayPhase::Loading);
    let before = *heard.0.lock().unwrap();

    core.my_work().load_brief().await;

    assert_eq!(core.my_work().today_brief(Locale::En, today).phase, TodayPhase::Failed);
    assert!(*heard.0.lock().unwrap() > before);
}
