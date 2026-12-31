//! El teléfono y el servidor de mentira que comparten las pruebas.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_mobile::{CacCore, Changed, CoreListener, HostError, MobileConfig, SecureStorage};
use pollster::block_on;
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Default)]
struct Phone(Mutex<HashMap<String, String>>);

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
    fn session_changed(&self, _session: Option<cac_core::Session>) -> Result<(), HostError> {
        Ok(())
    }
    fn orgs_changed(&self, _state: cac_core::OrgsState) -> Result<(), HostError> {
        Ok(())
    }
    fn tree_changed(&self, _state: cac_core::TreeState) -> Result<(), HostError> {
        Ok(())
    }
    fn my_work_changed(&self, _state: cac_core::MyWorkState) -> Result<(), HostError> {
        Ok(())
    }
    fn connection_changed(&self, _state: cac_core::ConnectionState) -> Result<(), HostError> {
        Ok(())
    }
    fn changed(&self, _what: Changed) -> Result<(), HostError> {
        Ok(())
    }
    fn server_event(&self, _event: cac_core::ServerEvent) -> Result<(), HostError> {
        Ok(())
    }
}

pub fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data }))
}

pub const WHEN: &str = "2026-12-18T16:30:00Z";

fn server(runtime: &tokio::runtime::Runtime) -> MockServer {
    let server = runtime.block_on(MockServer::start());
    let org = json!({ "id": "o1", "name": "Demo", "slug": "demo", "role": "admin", "createdAt": WHEN });
    let space = json!({ "id": "s1", "orgId": "o1", "name": "Product", "color": "", "folders": [], "people": [],
        "lists": [{ "id": "l1", "name": "Backlog", "openCount": 0, "taskCount": 0 }] });
    let marks = json!({
        "space:s1": { "written": true, "maintainerId": "u1", "maintainerName": "Ana", "reviewedAt": WHEN },
        "list:l1": { "written": true, "stale": true, "reviewedAt": "2026-07-01T12:00:00Z" },
    });
    let decision = |id: &str, title: &str, extra: Value| {
        let mut base = json!({ "id": id, "title": title, "body": "Because.", "decidedAt": WHEN, "origin": "message", "originTitle": "product", "links": [] });
        base.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        base
    };
    let tab = |key: &str, body: &str| json!({ "key": key, "body": body, "bodyHash": "h", "updatedAt": WHEN, "sections": [] });
    let document = json!({
        "doc": { "id": "d1", "updatedAt": WHEN },
        "tabs": [tab("overview", "## What this is\n\nA shop."), tab("links", "")],
        "decisions": [
            decision("dec2", "One provider", json!({ "supersedesId": "dec1" })),
            decision("dec1", "Two providers", json!({ "supersededById": "dec2", "decidedAt": "2025-10-30T12:00:00Z" })),
        ],
    });
    let page = json!({
        "page": { "id": "p1", "title": "How we ship", "body": "Branches.", "bodyHash": "h", "updatedAt": WHEN, "sections": [] },
        "breadcrumb": [], "children": [], "referencedFrom": [],
    });
    let pages = json!([{ "id": "p1", "rank": "1", "title": "How we ship", "hasBody": true, "updatedAt": WHEN }]);
    let routes = [
        ("/api/v1/organizations/", json!([org])),
        ("/api/v1/task-spaces/", json!([space])),
        ("/api/v1/tasks/", json!([])),
        ("/api/v1/docs/", marks),
        ("/api/v1/docs/space/s1", document),
        ("/api/v1/docs/space/s1/pages", pages),
        ("/api/v1/docs/space/s1/pages/p1", page),
    ];
    for (route, body) in routes {
        runtime.block_on(Mock::given(method("GET")).and(path(route)).respond_with(ok(body)).mount(&server));
    }
    let session = json!({ "accessToken": "a", "refreshToken": "r", "session": { "id": "u1", "username": "ana" } });
    runtime.block_on(Mock::given(method("POST")).and(path("/api/v1/auth/login")).respond_with(ok(session)).mount(&server));
    server
}

pub fn signed_in() -> (tokio::runtime::Runtime, MockServer, Arc<CacCore>) {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let server = server(&runtime);
    let config = MobileConfig { base_url: server.uri(), allow_plain_http: true };
    let core = CacCore::new(config, Box::new(Phone::default()), Box::new(Phone::default())).unwrap();
    block_on(core.login("ana".into(), "password-1".into())).unwrap();
    block_on(core.open_workspace());
    (runtime, server, core)
}
