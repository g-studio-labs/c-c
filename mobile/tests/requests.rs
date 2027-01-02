//! «Por atender» as a phone uses it, against a fake server.

#[path = "../../core/tests/support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{AnswerDraft, ConnectionState, Locale, MyWorkState, OrgsState, ServerEvent, Session, TreeState};
use cac_mobile::{CacCore, CoreListener, HostError, MobileConfig, SecureStorage};
use pollster::block_on;
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Clone, Default)]
struct Phone(Arc<Mutex<HashMap<String, String>>>);

impl SecureStorage for Phone {
    fn get(&self, key: String) -> Result<Option<String>, HostError> {
        Ok(self.0.lock().unwrap().get(&key).cloned())
    }
    fn set(&self, key: String, value: String) -> Result<(), HostError> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn remove(&self, key: String) -> Result<(), HostError> {
        self.0.lock().unwrap().remove(&key);
        Ok(())
    }
}

impl CoreListener for Phone {
    fn session_changed(&self, _: Option<Session>) -> Result<(), HostError> {
        Ok(())
    }
    fn orgs_changed(&self, _: OrgsState) -> Result<(), HostError> {
        Ok(())
    }
    fn tree_changed(&self, _: TreeState) -> Result<(), HostError> {
        Ok(())
    }
    fn my_work_changed(&self, _: MyWorkState) -> Result<(), HostError> {
        Ok(())
    }
    fn connection_changed(&self, _: ConnectionState) -> Result<(), HostError> {
        Ok(())
    }
    fn changed(&self, _: cac_mobile::Changed) -> Result<(), HostError> {
        Ok(())
    }
    fn server_event(&self, _: ServerEvent) -> Result<(), HostError> {
        Ok(())
    }
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

fn request(status: &str) -> Value {
    json!({
        "id": "r1", "code": "req-1", "orgId": "o1", "kind": "test", "summary": "Look at the sign-in screen",
        "task": { "id": "t1", "ref": "demo-1", "title": "Sign-in" }, "body": { "steps": ["Open it"], "expected": "It opens" },
        "status": status, "canAnswer": status == "open", "createdAt": "2026-06-09T12:00:00Z",
        "requestedOf": { "id": "u1", "name": "Ana" }, "requestedBy": { "id": "u2", "name": "Luis" },
    })
}

struct Rig {
    runtime: tokio::runtime::Runtime,
    server: MockServer,
}

impl Rig {
    fn start() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let server = runtime.block_on(MockServer::start());
        let org = json!({ "id": "o1", "name": "Demo", "slug": "demo", "role": "member", "createdAt": "2026-06-09T12:00:00Z" });
        let mocks = vec![
            Mock::given(method("POST")).and(path("/api/v1/auth/login")).respond_with(ok(json!({ "accessToken": "access-1", "refreshToken": "refresh-1", "session": { "id": "u1", "username": "ana" } }))),
            Mock::given(method("GET")).and(path("/api/v1/organizations/")).respond_with(ok(json!([org]))),
            Mock::given(method("GET")).and(path("/api/v1/requests")).and(query_param("status", "open")).respond_with(ok(json!({ "requests": [request("open")], "next": "" }))),
            Mock::given(method("POST")).and(path("/api/v1/requests/req-1/answer")).respond_with(ok(request("answered"))),
        ];
        runtime.block_on(async {
            for mock in mocks {
                mock.mount(&server).await;
            }
        });
        Self { runtime, server }
    }

    fn signed_in(&self) -> Arc<CacCore> {
        let phone = Phone::default();
        let config = MobileConfig { base_url: self.server.uri(), allow_plain_http: true };
        let core = CacCore::new(config, Box::new(phone.clone()), Box::new(phone)).unwrap();
        block_on(core.login("ana".into(), "password-1".into())).unwrap();
        block_on(core.open_workspace());
        assert!(core.show_requests());
        block_on(core.load_requests());
        core
    }

    fn answers(&self) -> Vec<Value> {
        let requests = self.runtime.block_on(self.server.received_requests()).unwrap();
        requests.iter().filter(|request| request.url.path().ends_with("/answer")).map(|request| request.body_json().unwrap()).collect()
    }
}

/// Breakages it catches: a card without its kind, task or hour, an open one
/// that claims to have ended, and another person reading the list of who left.
#[test]
fn the_view_says_what_each_card_needs_and_forgets_who_left() {
    let rig = Rig::start();
    let core = rig.signed_in();
    let view = core.requests_view(Locale::En);
    let line = &view.lines["req-1"];
    assert_eq!(view.state.open.len(), 1);
    assert_eq!(line.task, "demo-1 · Sign-in");
    assert_eq!(line.kind, "Test");
    assert_eq!(line.created_at, Some(1_781_006_400_000));
    assert_eq!(line.outcome, None);

    block_on(core.logout());
    let after = core.requests_view(Locale::En);
    assert_ne!(after.visit, view.visit);
    assert!(after.state.open.is_empty() && after.lines.is_empty());
}

/// Breakages it catches: an answer sent without the note its kind asks for,
/// one that never leaves, and an answered card that does not say how it ended.
#[test]
fn an_answer_goes_once_it_has_what_its_kind_asks() {
    let rig = Rig::start();
    let core = rig.signed_in();
    let refused = block_on(core.answer_request("req-1".into(), AnswerDraft::Fails { note: "  ".into(), screenshot_url: String::new() }));
    assert!(refused.is_err());
    assert!(rig.answers().is_empty());

    block_on(core.answer_request("req-1".into(), AnswerDraft::Works { note: "fine".into(), screenshot_url: String::new() })).unwrap();
    assert_eq!(rig.answers(), [json!({ "works": true, "note": "fine" })]);
    block_on(core.set_requests_resolved_open(true));
    let view = core.requests_view(Locale::En);
    assert!(view.state.open.is_empty());
    assert!(view.lines["req-1"].outcome.is_some());
}
