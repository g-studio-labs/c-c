//! Signed-in devices: the list, closing, how each one is said, and what this
//! client tells the server about itself.

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{
    device_details, device_times, device_title, Config, Core, Device, DeviceSession, Locale, NoListener, Storage,
};
use chrono::FixedOffset;
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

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

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

fn core(server: &MockServer, device: Option<Device>) -> Core {
    let mut config = Config::new(server.uri());
    config.device = device;
    Core::new(config, Arc::new(MemoryStorage::default()), Arc::new(NoListener)).unwrap()
}

fn laptop() -> Device {
    Device { kind: "desktop".into(), name: "laptop".into(), os: "linux".into(), version: "0.2.0".into() }
}

async fn auth_server() -> MockServer {
    let server = MockServer::start().await;
    let pair = json!({ "accessToken": "a", "refreshToken": "r", "session": { "id": "u1", "username": "ana" } });
    for route in ["/api/v1/auth/login", "/api/v1/auth/refresh", "/api/v1/auth/change-password"] {
        Mock::given(method("POST")).and(path(route)).respond_with(ok(pair.clone())).mount(&server).await;
    }
    Mock::given(method("GET"))
        .and(path("/api/v1/auth/me"))
        .respond_with(ok(json!({ "id": "u1", "username": "ana" })))
        .mount(&server)
        .await;
    server
}

/// The body of every POST to `route`.
async fn sent(server: &MockServer, route: &str) -> Vec<Value> {
    let requests = server.received_requests().await.unwrap();
    requests
        .iter()
        .filter(|request| request.url.path() == route)
        .map(|request| serde_json::from_slice(&request.body).unwrap_or(Value::Null))
        .collect()
}

#[tokio::test]
async fn signing_in_and_renewing_say_which_device_it_is() {
    let server = auth_server().await;
    let core = core(&server, Some(laptop()));
    core.login("ana", "a-good-password").await.unwrap();
    core.refresh_access_token().await.unwrap();
    core.change_password("a-good-password", "another-good-one").await.unwrap();

    let expected = json!({ "kind": "desktop", "name": "laptop", "os": "linux", "version": "0.2.0" });
    for route in ["/api/v1/auth/login", "/api/v1/auth/refresh", "/api/v1/auth/change-password"] {
        assert_eq!(sent(&server, route).await[0]["device"], expected, "{route}");
    }
    assert_eq!(sent(&server, "/api/v1/auth/login").await[0]["username"], "ana");
}

#[tokio::test]
async fn a_client_that_says_nothing_sends_nothing_extra() {
    let server = auth_server().await;
    let core = core(&server, None);
    core.login("ana", "a-good-password").await.unwrap();
    core.refresh_access_token().await.unwrap();
    assert_eq!(sent(&server, "/api/v1/auth/login").await[0].get("device"), None);
    assert_eq!(sent(&server, "/api/v1/auth/refresh").await, [Value::Null]);
}

#[tokio::test]
async fn the_devices_are_listed_and_closed_on_the_server() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/auth/sessions"))
        .respond_with(ok(json!([
            { "id": "f1", "kind": "web", "deviceName": "Firefox", "deviceOs": "linux", "version": "152",
              "signedInAt": "2026-12-20T10:00:00Z", "lastUsedAt": "2026-12-22T10:00:00Z", "current": true },
        ])))
        .mount(&server)
        .await;
    Mock::given(method("DELETE")).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "success": true }))).mount(&server).await;
    let core = core(&server, None);

    let list = core.device_sessions().await.unwrap();
    assert_eq!((list[0].id.as_str(), list[0].device_name.as_str(), list[0].current), ("f1", "Firefox", true));
    core.close_device_session("f2").await.unwrap();
    core.close_other_device_sessions().await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let deleted: Vec<&str> = requests.iter().filter(|r| r.method.as_str() == "DELETE").map(|r| r.url.path()).collect();
    assert_eq!(deleted, ["/api/v1/auth/sessions/f2", "/api/v1/auth/sessions"]);
}

#[tokio::test]
async fn a_device_that_is_not_mine_is_an_error_and_not_a_success() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({ "success": false, "error": "session-not-found" })))
        .mount(&server)
        .await;
    assert!(core(&server, None).close_device_session("other").await.is_err());
}

fn session(kind: &str, name: &str, os: &str, version: &str) -> DeviceSession {
    DeviceSession {
        id: "f".into(),
        kind: kind.into(),
        device_name: name.into(),
        device_os: os.into(),
        version: version.into(),
        signed_in_at: "2026-12-21T02:00:00Z".into(),
        last_used_at: "2026-12-22T15:30:05Z".into(),
        current: false,
    }
}

#[test]
fn each_device_is_said_by_what_is_known_of_it() {
    let named = session("desktop", "laptop", "macos", "0.2.0");
    assert_eq!(device_title(Locale::En, &named), "laptop");
    assert_eq!(device_details(Locale::En, &named), "Desktop app · macOS · 0.2.0");
    let unnamed = session("desktop", "", "linux", "");
    assert_eq!(device_title(Locale::Es, &unnamed), "App de escritorio");
    assert_eq!(device_details(Locale::Es, &unnamed), "Linux");
    let phone = session("android", "Pixel", "android", "0.3.0");
    assert_eq!(device_details(Locale::En, &phone), "Android · 0.3.0");
    let old = session("", "", "", "");
    assert_eq!(device_title(Locale::Es, &old), "Dispositivo desconocido");
    assert_eq!(device_title(Locale::En, &old), "Unknown device");
    assert_eq!(device_details(Locale::En, &old), "");
}

#[test]
fn the_dates_are_on_the_readers_clock() {
    // 02:00 UTC on the 21st is still the 20th six hours west.
    let mexico = FixedOffset::west_opt(6 * 3600).unwrap();
    assert_eq!(
        device_times(Locale::Es, &session("web", "Firefox", "linux", "1"), &mexico),
        "Entró el 20/12/26 · Último uso: 22/12/26, 9:30:05"
    );
}
