//! A call through the facade, with a pretend engine and a fake server.

#[path = "../../core/tests/support/envelope.rs"]
mod envelope;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cac_core::{ConnectionState, Locale, MyWorkState, OrgsState, ServerEvent, Session, TreeState, VoiceEvent, VoicePhase};
use cac_mobile::{CacCore, CallEngine, CallEngineError, Changed, CoreListener, HostError, MobileConfig, SecureStorage};
use pollster::block_on;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Clone, Default)]
struct Phone {
    changes: Arc<Mutex<Vec<Changed>>>,
}

impl SecureStorage for Phone {
    fn get(&self, key: String) -> Result<Option<String>, HostError> {
        let held = json!({ "session": { "id": "u1", "username": "ana" }, "accessToken": "access-1", "refreshToken": "refresh-1" });
        Ok((key == "session").then(|| held.to_string()))
    }
    fn set(&self, _key: String, _value: String) -> Result<(), HostError> {
        Ok(())
    }
    fn remove(&self, _key: String) -> Result<(), HostError> {
        Ok(())
    }
}

impl CoreListener for Phone {
    fn session_changed(&self, _session: Option<Session>) -> Result<(), HostError> {
        Ok(())
    }
    fn orgs_changed(&self, _state: OrgsState) -> Result<(), HostError> {
        Ok(())
    }
    fn tree_changed(&self, _state: TreeState) -> Result<(), HostError> {
        Ok(())
    }
    fn my_work_changed(&self, _state: MyWorkState) -> Result<(), HostError> {
        Ok(())
    }
    fn connection_changed(&self, _state: ConnectionState) -> Result<(), HostError> {
        Ok(())
    }
    fn changed(&self, what: Changed) -> Result<(), HostError> {
        self.changes.lock().unwrap().push(what);
        Ok(())
    }
    fn server_event(&self, _event: ServerEvent) -> Result<(), HostError> {
        Ok(())
    }
}

#[derive(Default)]
struct Engine {
    log: Mutex<Vec<String>>,
    refuses: Option<&'static str>,
}

impl Engine {
    fn note(&self, what: String) -> Result<(), HostError> {
        self.log.lock().unwrap().push(what);
        Ok(())
    }
    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl CallEngine for Engine {
    async fn join(&self, url: String, token: String) -> Result<String, CallEngineError> {
        let _ = self.note(format!("join {url} {token}"));
        match self.refuses {
            Some(code) => Err(CallEngineError::Failed { code: code.into() }),
            None => Ok("u1".into()),
        }
    }
    async fn leave(&self) -> Result<(), CallEngineError> {
        let _ = self.note("leave".into());
        Ok(())
    }
    fn set_mic(&self, on: bool) -> Result<(), HostError> {
        self.note(format!("mic {on}"))
    }
    fn set_deaf(&self, on: bool) -> Result<(), HostError> {
        self.note(format!("deaf {on}"))
    }
    fn set_camera(&self, on: bool) -> Result<(), HostError> {
        self.note(format!("camera {on}"))
    }
}

/// A core signed in as `ana`, with a server that hands out a pass for one channel.
fn in_a_phone(engine: Arc<Engine>) -> (tokio::runtime::Runtime, MockServer, Phone, Arc<CacCore>) {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let server = runtime.block_on(MockServer::start());
    let pass = json!({ "url": "wss://rtc.test", "token": "pass-1", "room": "voice:s1", "orgId": "o1", "spaceName": "Product", "sessionId": "cs1" });
    runtime.block_on(
        Mock::given(method("POST"))
            .and(path("/api/v1/task-spaces/s1/voice/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(envelope::envelope(&pass)))
            .mount(&server),
    );
    let phone = Phone::default();
    let config = MobileConfig { base_url: server.uri(), allow_plain_http: true };
    let core = CacCore::new(config, Box::new(phone.clone()), Box::new(phone.clone())).unwrap();
    core.set_call_engine(engine);
    (runtime, server, phone, core)
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(20), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Catches: the engine not being set, a button that does not reach it, the
/// phone not told that the call changed, and signing out leaving the
/// microphone open.
#[test]
fn a_call_follows_the_room_and_ends_with_the_session() {
    let engine = Arc::new(Engine::default());
    let (_runtime, _server, phone, core) = in_a_phone(engine.clone());
    block_on(core.join_channel_call("s1".into()));
    let call = core.call(Locale::En);
    assert_eq!(call.state.phase, VoicePhase::In);
    assert_eq!(call.room_name, "Product");
    assert_eq!(engine.log(), ["join wss://rtc.test pass-1", "deaf false", "mic true"]);
    assert!(phone.changes.lock().unwrap().contains(&Changed::Call));

    core.call_engine_event(VoiceEvent::Joined { identity: "u2".into(), name: "Bob".into() });
    core.call_room_metadata(r#"{"recording":{"id":"r1","by":"u2"}}"#.into());
    core.toggle_call_mic();
    core.toggle_call_camera();
    let call = core.call(Locale::En);
    assert_eq!(call.state.people.len(), 1);
    let cac_core::VoiceLayout::Grid { tiles } = call.layout else { panic!("expected the grid") };
    // My tile says «You», and its initials are still mine.
    assert_eq!(tiles.iter().map(|tile| tile.initials.as_str()).collect::<Vec<_>>(), ["AN", "BO"]);
    assert_eq!(call.state.recording.map(|recording| recording.by), Some("u2".into()));
    assert_eq!(engine.log()[3..], ["deaf false", "mic false", "camera true"]);

    core.pause_call_camera();
    assert!(core.call(Locale::En).state.camera_paused);
    assert_eq!(engine.log().last(), Some(&"camera false".to_string()));

    block_on(core.logout());
    until("the engine is told to leave", || engine.log().contains(&"leave".to_string()));
    assert_eq!(core.call(Locale::En).state.phase, VoicePhase::Out);
}

/// Catches: the button joining the room of a ring that came in after the one
/// on screen.
#[test]
fn a_ring_is_answered_with_the_card_that_was_on_screen() {
    let engine = Arc::new(Engine::default());
    let (_runtime, _server, _phone, core) = in_a_phone(engine);
    let seen = cac_core::IncomingRing { ring_id: "r1".into(), space_id: "s1".into(), space_name: "Product".into(), ..Default::default() };
    block_on(core.accept_call_ring(seen));
    assert_eq!(core.call(Locale::En).state.space_id.as_deref(), Some("s1"));
}

/// Catches: an engine that cannot connect leaving the call open, or its reason
/// shown as a tag.
#[test]
fn a_room_that_cannot_be_reached_says_why() {
    let engine = Arc::new(Engine { refuses: Some("voice-connect"), ..Engine::default() });
    let (_runtime, _server, _phone, core) = in_a_phone(engine.clone());
    block_on(core.join_channel_call("s1".into()));
    let call = core.call(Locale::En);
    assert_eq!(call.state.phase, VoicePhase::Out);
    assert_eq!(call.error, Some(cac_core::text(Locale::En, "errors:voice-connect")));
    assert_eq!(engine.log().last(), Some(&"leave".to_string()));
}

/// Catches: the list offering whoever is calling or already in, the ring not
/// reaching the server, and «cancel» leaving the other phone ringing.
#[test]
fn a_colleague_is_rung_into_the_room_and_can_be_left_alone() {
    let engine = Arc::new(Engine::default());
    let (runtime, server, _phone, core) = in_a_phone(engine);
    let ok = |data: serde_json::Value| ResponseTemplate::new(200).set_body_json(envelope::envelope(&data));
    let people = json!([{ "id": "u1", "username": "ana" }, { "id": "u2", "username": "bob", "name": "Bob Lane" }, { "id": "u3", "username": "cleo" }]);
    let org = json!({ "id": "o1", "name": "Acme", "slug": "acme", "role": "admin", "createdAt": "2026-06-09T12:00:00Z" });
    for (verb, route, data) in [
        ("GET", "/api/v1/organizations/", json!([org])),
        ("GET", "/api/v1/users/search", people),
        ("POST", "/api/v1/task-spaces/s1/voice/ring", json!({})),
        ("DELETE", "/api/v1/task-spaces/s1/voice/ring/u2", json!({})),
    ] {
        runtime.block_on(Mock::given(method(verb)).and(path(route)).respond_with(ok(data)).mount(&server));
    }
    block_on(core.open_workspace());
    block_on(core.join_channel_call("s1".into()));
    core.call_engine_event(VoiceEvent::Joined { identity: "u3".into(), name: "Cleo".into() });

    let callees = block_on(core.callees());
    assert_eq!(callees.iter().map(|one| (one.id.as_str(), one.name.as_str())).collect::<Vec<_>>(), [("u2", "Bob Lane")]);

    block_on(core.ring_colleague("u2".into(), "Bob Lane".into()));
    assert_eq!(core.call(Locale::En).state.outgoing.map(|ring| ring.user_id), Some("u2".into()));
    block_on(core.cancel_outgoing_ring());
    assert!(core.call(Locale::En).state.outgoing.is_none());
    let sent: Vec<String> = runtime.block_on(server.received_requests()).unwrap().iter().filter(|request| request.url.path().contains("/voice/ring")).map(|request| format!("{} {}", request.method, request.url.path())).collect();
    assert_eq!(sent, ["POST /api/v1/task-spaces/s1/voice/ring", "DELETE /api/v1/task-spaces/s1/voice/ring/u2"]);
}

/// Catches: what is typed in the call chat never leaving the phone.
#[test]
fn what_is_said_in_the_call_chat_reaches_the_server() {
    let (runtime, server, _phone, core) = in_a_phone(Arc::new(Engine::default()));
    runtime.block_on(
        Mock::given(method("POST"))
            .and(path("/api/v1/call-sessions/cs1/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": {} })))
            .mount(&server),
    );
    block_on(core.join_channel_call("s1".into()));

    block_on(core.send_call_chat("  From the phone ".into())).unwrap();

    let sent: Vec<serde_json::Value> = runtime.block_on(server.received_requests()).unwrap().iter().filter(|request| request.url.path().ends_with("/messages") && request.method.as_str() == "POST").map(|request| request.body_json().unwrap()).collect();
    assert_eq!(sent, [json!({ "body": "From the phone" })]);
}
