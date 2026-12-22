//! «Mi PC» contra un servidor de mentira: entrar por QR no pisa una sesión ni
//! entra antes de que la computadora confirme.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{parse_pc_qr, ApiError, Config, Core, Listener, Session, Storage};
use serde_json::json;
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

fn phone(server: &MockServer) -> Core {
    Core::new(Config::new(server.uri()), Arc::new(Memory::default()), Arc::new(Silent)).expect("core")
}

async fn answer(server: &MockServer, verb: &str, route: &str, status: u16, body: serde_json::Value) {
    Mock::given(method(verb)).and(path(route)).respond_with(ResponseTemplate::new(status).set_body_json(body)).mount(server).await;
}

#[tokio::test]
async fn a_phone_waits_for_the_computer_and_then_is_in() {
    let server = MockServer::start().await;
    answer(&server, "POST", "/api/v1/auth/pc-link/claim", 200,
        json!({"success": true, "data": {"pcId": "pc-1", "pcName": "portatil", "account": "ana", "check": "0412"}})).await;
    Mock::given(method("POST")).and(path("/api/v1/auth/pc-link/token"))
        .respond_with(ResponseTemplate::new(202).set_body_json(json!({"success": false, "error": "link-pending"})))
        .up_to_n_times(1).mount(&server).await;
    answer(&server, "POST", "/api/v1/auth/pc-link/token", 200, json!({"success": true, "data": {
        "accessToken": "acceso", "refreshToken": "refresco", "expiresIn": 0,
        "session": {"id": "u-ana", "username": "ana", "superadmin": false, "mustChangePassword": false}}})).await;

    let core = phone(&server);
    let qr = parse_pc_qr("cac-link:pc-1:codigo").unwrap();
    let attempt = core.claim_pc_link(&qr, "Pixel", "android").await.expect("claim");
    assert_eq!((attempt.claim.account.as_str(), attempt.claim.check.as_str()), ("ana", "0412"));
    assert_eq!(core.finish_pc_link(&attempt).await.expect("waiting"), None);
    assert!(core.session().is_none(), "it got in before the computer said so");
    assert!(core.finish_pc_link(&attempt).await.expect("confirmed").is_some());
    assert_eq!(core.session().unwrap().username, "ana");

    // Ya dentro, un QR no cambia de cuenta.
    let refused = core.claim_pc_link(&qr, "Pixel", "android").await.map(|_| ());
    assert!(matches!(refused, Err(ApiError::Server { status: 409, .. })), "{refused:?}");
    let sent = server.received_requests().await.unwrap();
    assert_eq!(sent.iter().filter(|r| r.url.path().ends_with("/claim")).count(), 1);
    // Sólo viaja el reto al reclamar; el verificador, al canjear.
    let claimed: serde_json::Value = serde_json::from_slice(&sent[0].body).unwrap();
    let exchanged: serde_json::Value = serde_json::from_slice(&sent[1].body).unwrap();
    assert!(claimed.get("codeVerifier").is_none());
    assert_eq!(cac_core::challenge_of(exchanged["codeVerifier"].as_str().unwrap()), claimed["codeChallenge"]);
}

#[tokio::test]
async fn a_rejected_phone_stays_out() {
    let server = MockServer::start().await;
    answer(&server, "POST", "/api/v1/auth/pc-link/claim", 200,
        json!({"success": true, "data": {"pcId": "pc-1", "pcName": "portatil", "account": "ana", "check": "0412"}})).await;
    answer(&server, "POST", "/api/v1/auth/pc-link/token", 403, json!({"success": false, "error": "link-rejected"})).await;
    let core = phone(&server);
    let attempt = core.claim_pc_link(&parse_pc_qr("cac-link:pc-1:codigo").unwrap(), "Pixel", "android").await.unwrap();
    assert!(core.finish_pc_link(&attempt).await.is_err());
    assert!(core.session().is_none());
}

/// Las apps salen antes que el servidor: sin la ruta no enseñan «Mi PC».
#[tokio::test]
async fn my_pc_is_offered_only_when_the_server_has_it() {
    // Se pregunta sin sesión: 401 ya dice que la ruta está.
    for (status, offered) in [(404, Some(false)), (401, Some(true)), (200, Some(true)), (502, None)] {
        let server = MockServer::start().await;
        answer(&server, "GET", "/api/v1/linked-pc", status, json!({"success": false})).await;
        assert_eq!(phone(&server).has_linked_pc().await.ok(), offered, "{status}");
        let sent = server.received_requests().await.unwrap();
        assert!(sent.iter().all(|r| !r.headers.contains_key("authorization")));
    }
    let nobody = Core::new(Config::new("http://127.0.0.1:1"), Arc::new(Memory::default()), Arc::new(Silent)).expect("core");
    assert!(nobody.has_linked_pc().await.is_err(), "no network is not a «no»");
}
