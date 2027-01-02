//! The lists around the calls and the door they are asked through, against a
//! made-up server. Each test says the breakage it catches, checked by breaking
//! the code.

use std::sync::{Arc, Mutex};

use cac_core::{CallAsk, CallListsState, Config, Core, Listener, ServerEvent, Session, Storage};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[path = "support/gated.rs"]
mod gated;
use gated::{Gate, GatedProxy};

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

#[derive(Default)]
struct Screen(Mutex<Option<CallListsState>>);

impl Listener for Screen {
    fn session_changed(&self, _: Option<Session>) {}
    fn call_lists_changed(&self, state: CallListsState) {
        *self.0.lock().unwrap() = Some(state);
    }
}

struct Rig {
    server: MockServer,
    _proxy: GatedProxy,
    core: Core,
    screen: Arc<Screen>,
}

impl Rig {
    /// What the screen was last told, which is what it paints.
    fn told(&self) -> CallListsState {
        self.screen.0.lock().unwrap().clone().unwrap_or_default()
    }

    /// Asked the way the bridges do: as it comes out of the page.
    async fn ask(&self, ask: Value) -> Result<Value, cac_core::CallFailure> {
        self.core.ask_call(serde_json::from_value::<CallAsk>(ask).unwrap()).await
    }
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data }))
}

fn refused(status: u16, code: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "success": false, "error": code, "message": "no" }))
}

async fn rig() -> Rig {
    let server = MockServer::start().await;
    let proxy = GatedProxy::start(server.uri());
    let screen = Arc::new(Screen::default());
    let core = Core::new(Config::new(proxy.uri()), Arc::new(Nowhere), screen.clone()).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana", "name": "Ana" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    Rig { server, _proxy: proxy, core, screen }
}

fn recording(id: &str, status: &str) -> Value {
    json!({ "id": id, "spaceId": "a", "startedBy": "u2", "startedByName": "Luis", "status": status, "startedAt": "2026-12-05T10:00:00Z", "hasScreen": true })
}

fn meeting(id: &str, title: &str) -> Value {
    json!({ "id": id, "title": title, "wallTime": "09:00", "timezone": "America/Mexico_City", "freq": "weekly", "interval": 1 })
}

fn status_event(data: Value) -> ServerEvent {
    ServerEvent { event: "call:status".into(), data: data.to_string() }
}

/// What is being processed turns into something to play on its own, keeping
/// what the event does not say; a new one goes first. A channel nobody looked
/// at is not made up.
///
/// Breakages it catches: replacing the row with the half the event brings;
/// adding it twice; filling the list of a channel that was never asked for,
/// which would then show one recording as if it were all.
#[tokio::test]
async fn a_recording_that_moves_changes_its_row() {
    let rig = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/task-spaces/a/recordings")).respond_with(ok(json!([recording("r1", "finalizing")]))).mount(&rig.server).await;
    rig.ask(json!({ "ask": "loadRecordings", "spaceId": "a" })).await.unwrap();
    assert!(rig.told().loading_recordings.is_empty());

    rig.core.stream().deliver(status_event(json!({ "spaceId": "a", "recording": { "id": "r1", "status": "ready", "durationMs": 9000 } })));
    let list = rig.told().recordings["a"].clone();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].status.as_str(), list[0].duration_ms, list[0].started_by_name.as_deref(), list[0].has_screen), ("ready", Some(9000), Some("Luis"), true));

    // Where the stream is not the core's, the same one is handed to it.
    let data = json!({ "spaceId": "a", "inviteId": "m1", "recording": recording("r2", "recording") }).to_string();
    rig.ask(json!({ "ask": "heard", "event": "call:status", "data": data })).await.unwrap();
    assert_eq!(rig.told().recordings["a"].iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["r2", "r1"]);

    rig.core.stream().deliver(status_event(json!({ "spaceId": "b", "recording": recording("r3", "ready") })));
    assert!(!rig.told().recordings.contains_key("b"));
}

/// Deleting: the row goes when the server says so, and stays if it says no,
/// with its reason.
///
/// Breakages it catches: hiding it before the answer; answering that it went
/// well.
#[tokio::test]
async fn a_recording_the_server_did_not_delete_stays() {
    let rig = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/task-spaces/a/recordings")).respond_with(ok(json!([recording("r1", "ready")]))).mount(&rig.server).await;
    Mock::given(method("DELETE")).and(path("/api/v1/recordings/r1")).respond_with(refused(502, "recording-files-stuck")).up_to_n_times(1).mount(&rig.server).await;
    Mock::given(method("DELETE")).and(path("/api/v1/recordings/r1")).respond_with(ok(json!(null))).mount(&rig.server).await;
    rig.ask(json!({ "ask": "loadRecordings", "spaceId": "a" })).await.unwrap();

    let delete = json!({ "ask": "deleteRecording", "spaceId": "a", "recordingId": "r1" });
    let why = rig.ask(delete.clone()).await.unwrap_err();
    assert_eq!((why.code.as_str(), why.status), ("recording-files-stuck", 502));
    assert_eq!(rig.told().recordings["a"].len(), 1);
    rig.ask(delete).await.unwrap();
    assert!(rig.told().recordings["a"].is_empty());
}

/// Breakage it catches: a failed reading that leaves the list loading forever.
#[tokio::test]
async fn a_reading_that_fails_stops_loading_and_says_why() {
    let rig = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/task-spaces/a/recordings")).respond_with(refused(403, "forbidden")).mount(&rig.server).await;
    Mock::given(method("GET")).and(path("/api/v1/organizations/o1/meetings/")).respond_with(refused(500, "internal")).mount(&rig.server).await;
    assert_eq!(rig.ask(json!({ "ask": "loadRecordings", "spaceId": "a" })).await.unwrap_err().code, "forbidden");
    assert_eq!(rig.ask(json!({ "ask": "loadMeetings", "orgId": "o1" })).await.unwrap_err().code, "internal");
    assert!(rig.told().loading_recordings.is_empty() && !rig.told().loading_meetings);
}

/// Whether a channel has Recordings: no and a failure are the same.
///
/// Breakage it catches: taking a failure for a yes.
#[tokio::test]
async fn a_channel_has_recordings_only_if_the_server_says_so() {
    let rig = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/task-spaces/a/recordings/policy")).respond_with(ok(json!({ "enabled": true }))).mount(&rig.server).await;
    Mock::given(method("GET")).and(path("/api/v1/task-spaces/b/recordings/policy")).respond_with(refused(500, "internal")).mount(&rig.server).await;
    for space in ["a", "b"] {
        rig.ask(json!({ "ask": "loadCanRecord", "spaceId": space })).await.unwrap();
    }
    assert_eq!((rig.told().can_record["a"], rig.told().can_record["b"]), (true, false));
}

/// A call with guests opened from a channel goes first in its list, and
/// closing it takes it out once the server did.
///
/// Breakages it catches: putting it in another channel; taking it out although
/// the server refused.
#[tokio::test]
async fn the_open_calls_of_a_channel_follow_what_one_does() {
    let rig = rig().await;
    let invite = |id: &str| json!({ "id": id, "orgId": "o1", "spaceId": "a", "title": id, "link": format!("link-{id}") });
    Mock::given(method("GET")).and(path("/api/v1/call-invites")).and(query_param("spaceId", "a")).respond_with(ok(json!([invite("old")]))).mount(&rig.server).await;
    Mock::given(method("POST")).and(path("/api/v1/call-invites")).and(body_json(json!({ "orgId": "o1", "spaceId": "a", "title": "new", "ttlHours": 24 }))).respond_with(ok(invite("new"))).mount(&rig.server).await;
    Mock::given(method("DELETE")).and(path("/api/v1/call-invites/old")).respond_with(ok(json!(null))).mount(&rig.server).await;
    Mock::given(method("DELETE")).and(path("/api/v1/call-invites/new")).respond_with(refused(403, "forbidden")).mount(&rig.server).await;
    let ids = |rig: &Rig| rig.told().invites["a"].iter().map(|invite| invite.id.clone()).collect::<Vec<_>>();

    rig.ask(json!({ "ask": "loadInvites", "orgId": "o1", "spaceId": "a" })).await.unwrap();
    let made = rig.ask(json!({ "ask": "createInvite", "orgId": "o1", "spaceId": "a", "title": "new", "ttlHours": 24 })).await.unwrap();
    assert_eq!(made["link"], "link-new");
    assert_eq!(ids(&rig), ["new", "old"]);
    rig.ask(json!({ "ask": "closeInvite", "inviteId": "old" })).await.unwrap();
    assert!(rig.ask(json!({ "ask": "closeInvite", "inviteId": "new" })).await.is_err());
    assert_eq!(ids(&rig), ["new"]);
}

/// Every change of a meeting reads the list again, and pausing sends only the
/// flag.
///
/// Breakages it catches: keeping the list of before; sending the whole rule to
/// pause, which would move its hour.
#[tokio::test]
async fn changing_a_meeting_reads_them_again() {
    let rig = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/organizations/o1/meetings/")).respond_with(ok(json!([meeting("m1", "Before")]))).up_to_n_times(1).mount(&rig.server).await;
    Mock::given(method("GET")).and(path("/api/v1/organizations/o1/meetings/")).respond_with(ok(json!([meeting("m1", "After")]))).mount(&rig.server).await;
    Mock::given(method("PATCH")).and(path("/api/v1/meetings/m1/")).and(body_json(json!({ "paused": true }))).respond_with(ok(json!(null))).mount(&rig.server).await;
    Mock::given(method("PUT")).and(path("/api/v1/meetings/m1/recipients")).and(body_json(json!({ "excludedUserIds": ["u2"] }))).respond_with(ok(json!(null))).mount(&rig.server).await;
    rig.ask(json!({ "ask": "loadMeetings", "orgId": "o1" })).await.unwrap();
    assert_eq!(rig.told().meetings[0].title, "Before");
    rig.ask(json!({ "ask": "pauseMeeting", "orgId": "o1", "id": "m1", "paused": true })).await.unwrap();
    assert_eq!(rig.told().meetings[0].title, "After");
    rig.ask(json!({ "ask": "excludeFromMeeting", "orgId": "o1", "id": "m1", "userIds": ["u2"] })).await.unwrap();
    let reads = rig.server.received_requests().await.unwrap().iter().filter(|r| r.method.as_str() == "GET").count();
    assert_eq!(reads, 3);
}

/// Changing organization while its meetings are on their way: the late answer
/// of the one before does not show in the new one.
///
/// Breakage it catches: keeping whatever arrives last.
#[tokio::test(flavor = "multi_thread")]
async fn the_meetings_of_another_organization_arrive_late() {
    let rig = Arc::new(rig().await);
    let gate = Gate::default();
    Mock::given(method("GET")).and(path("/api/v1/organizations/o1/meetings/")).respond_with(gate.hold(ok(json!([meeting("m1", "Of o1")])))).mount(&rig.server).await;
    Mock::given(method("GET")).and(path("/api/v1/organizations/o2/meetings/")).respond_with(ok(json!([meeting("m2", "Of o2")]))).mount(&rig.server).await;
    let late = tokio::spawn({
        let rig = rig.clone();
        async move { rig.ask(json!({ "ask": "loadMeetings", "orgId": "o1" })).await }
    });
    while gate.held() == 0 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    rig.ask(json!({ "ask": "loadMeetings", "orgId": "o2" })).await.unwrap();
    gate.open();
    late.await.unwrap().unwrap();
    assert_eq!(rig.told().meetings.iter().map(|m| m.title.as_str()).collect::<Vec<_>>(), ["Of o2"]);
    assert!(!rig.told().loading_meetings);
}

/// The same list asked for twice, and the answers the other way round: the
/// last one asked for stays.
///
/// Breakage it catches: an old reading over the new one, in any of the lists.
#[tokio::test(flavor = "multi_thread")]
async fn an_old_reading_does_not_go_over_the_new_one() {
    let invite = |title: &str| json!({ "id": "i1", "orgId": "o1", "spaceId": "a", "title": title, "link": "l" });
    let occurrence = |title: &str| json!({ "meetingId": "m1", "title": title, "at": "2026-12-05T10:00:00Z" });
    let cases: [(Value, &str, Value, Value, fn(&CallListsState) -> Vec<String>); 4] = [
        (json!({ "ask": "loadRecordings", "spaceId": "a" }), "/api/v1/task-spaces/a/recordings", recording("r1", "old"), recording("r1", "new"), |told| told.recordings["a"].iter().map(|r| r.status.clone()).collect()),
        (json!({ "ask": "loadInvites", "orgId": "o1", "spaceId": "a" }), "/api/v1/call-invites", invite("old"), invite("new"), |told| told.invites["a"].iter().map(|i| i.title.clone()).collect()),
        (json!({ "ask": "loadMeetings", "orgId": "o1" }), "/api/v1/organizations/o1/meetings/", meeting("m1", "old"), meeting("m1", "new"), |told| told.meetings.iter().map(|m| m.title.clone()).collect()),
        (json!({ "ask": "loadAgenda", "orgId": "o1", "days": 7 }), "/api/v1/organizations/o1/meetings/agenda", occurrence("old"), occurrence("new"), |told| told.agenda.iter().map(|o| o.title.clone()).collect()),
    ];
    for (ask, route, old, new, shown) in cases {
        let rig = Arc::new(rig().await);
        let gate = Gate::default();
        Mock::given(method("GET")).and(path(route)).respond_with(gate.hold(ok(json!([old])))).up_to_n_times(1).mount(&rig.server).await;
        Mock::given(method("GET")).and(path(route)).respond_with(ok(json!([new]))).mount(&rig.server).await;
        let late = tokio::spawn({
            let (rig, ask) = (rig.clone(), ask.clone());
            async move { rig.ask(ask).await }
        });
        gated::until(route, || gate.held() == 1).await;
        rig.ask(ask).await.unwrap();
        gate.open();
        late.await.unwrap().unwrap();
        assert_eq!(shown(&rig.told()), ["new"], "{route}");
        assert!(rig.told().loading_recordings.is_empty() && !rig.told().loading_meetings, "{route}");
    }
}
