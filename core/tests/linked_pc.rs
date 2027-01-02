//! «Mi PC» from the computer, against a fake server.

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{Config, Core, Listener, Session, Storage};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Default)]
struct Memory(Mutex<HashMap<String, String>>);

impl Storage for Memory {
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

struct Silent;
impl Listener for Silent {
    fn session_changed(&self, _: Option<Session>) {}
}

fn computer(url: &str) -> Core {
    Core::new(Config::new(url), Arc::new(Memory::default()), Arc::new(Silent)).expect("core")
}

async fn answer(server: &MockServer, verb: &str, route: &str, data: Value) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope::envelope(&data)))
        .mount(server)
        .await;
}

async fn sent(server: &MockServer) -> Vec<String> {
    let requests = server.received_requests().await.unwrap();
    requests.iter().map(|r| format!("{} {} {}", r.method, r.url.path(), String::from_utf8_lossy(&r.body))).collect()
}

/// The apps ship before the server does: without the route, no «Mi PC».
#[tokio::test]
async fn my_pc_is_offered_only_when_the_server_has_it() {
    for (status, offered) in [(404, Some(false)), (401, Some(true)), (200, Some(true)), (502, None)] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/linked-pc"))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({ "success": false })))
            .mount(&server)
            .await;
        assert_eq!(computer(&server.uri()).has_linked_pc().await.ok(), offered, "{status}");
        let requests = server.received_requests().await.unwrap();
        assert!(requests.iter().all(|r| !r.headers.contains_key("authorization")));
    }
    assert!(computer("http://127.0.0.1:1").has_linked_pc().await.is_err(), "no network is not a «no»");
}

#[tokio::test]
async fn the_computer_connects_shows_a_qr_decides_and_takes_it_back() {
    let server = MockServer::start().await;
    let pc = json!({ "id": "pc-1", "name": "portatil", "os": "linux", "listening": false, "sessions": [], "waiting": 0 });
    answer(&server, "GET", "/api/v1/linked-pc", json!([pc.clone()])).await;
    answer(&server, "POST", "/api/v1/linked-pc", json!({ "pc": pc, "token": "cac_pc_invented" })).await;
    answer(&server, "POST", "/api/v1/linked-pc/pc-1/links", json!({ "linkId": "k-1", "code": "abc", "qr": "cac-link:pc-1:abc" })).await;
    answer(&server, "GET", "/api/v1/linked-pc/pc-1/links/k-1", json!({ "linkId": "k-1", "status": "claimed", "deviceName": "Pixel", "check": "0412" })).await;
    answer(&server, "POST", "/api/v1/linked-pc/pc-1/links/k-1/confirm", json!(true)).await;
    answer(&server, "POST", "/api/v1/linked-pc/pc-1/links/k-1/reject", json!(true)).await;
    answer(&server, "GET", "/api/v1/linked-pc/pc-1/phones", json!([{ "id": "k-1", "deviceName": "Pixel", "deviceOs": "android", "linkedAt": "2026-01-02T03:04:05Z" }])).await;
    answer(&server, "DELETE", "/api/v1/linked-pc/pc-1/phones/k-1", json!(true)).await;
    answer(&server, "DELETE", "/api/v1/linked-pc/pc-1", json!(true)).await;

    let core = computer(&server.uri());
    assert_eq!(core.linked_pcs().await.unwrap()[0].id, "pc-1");
    let access = core.connect_pc("portatil", "linux").await.unwrap();
    assert_eq!((access.pc.id.as_str(), access.token.as_str()), ("pc-1", "cac_pc_invented"));
    let ticket = core.create_pc_link("pc-1").await.unwrap();
    assert_eq!((ticket.link_id.as_str(), ticket.qr.as_str()), ("k-1", "cac-link:pc-1:abc"));
    let state = core.pc_link_state("pc-1", "k-1").await.unwrap();
    assert_eq!((state.status.as_str(), state.device_name.as_str(), state.check.as_str()), ("claimed", "Pixel", "0412"));
    core.decide_pc_link("pc-1", "k-1", true).await.unwrap();
    core.decide_pc_link("pc-1", "k-1", false).await.unwrap();
    let phone = core.pc_phones("pc-1").await.unwrap().remove(0);
    assert_eq!((phone.device_name.as_str(), phone.linked_at.as_str()), ("Pixel", "2026-01-02T03:04:05Z"));
    core.revoke_pc_phone("pc-1", "k-1").await.unwrap();
    core.disconnect_pc("pc-1").await.unwrap();

    let calls = sent(&server).await;
    assert!(calls[1].contains(r#""name":"portatil""#) && calls[1].contains(r#""os":"linux""#), "{}", calls[1]);
    let decided: Vec<&str> = calls.iter().filter(|c| c.contains("/links/k-1/")).map(|c| c.trim()).collect();
    assert_eq!(decided, ["POST /api/v1/linked-pc/pc-1/links/k-1/confirm", "POST /api/v1/linked-pc/pc-1/links/k-1/reject"]);
}

#[tokio::test]
async fn an_id_cannot_walk_to_another_route() {
    let server = MockServer::start().await;
    let core = computer(&server.uri());
    assert!(core.disconnect_pc("../auth/tokens").await.is_err());
    assert!(core.revoke_pc_phone("pc-1", "").await.is_err());
    assert!(core.create_pc_link("a/b").await.is_err());
    assert_eq!(sent(&server).await, Vec::<String>::new());
}
