//! Entrar con el navegador, contra un servidor de mentira: lo que viaja en
//! cada paso y que la sesión que nace es la misma que la de `login`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{challenge_of, ApiError, BrowserDevice, Config, Core, Listener, Locale, Session, Storage};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Default)]
struct MemoryStorage {
    values: Mutex<HashMap<String, String>>,
}

impl Storage for MemoryStorage {
    fn get(&self, key: &str) -> Option<String> {
        self.values.lock().unwrap().get(key).cloned()
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.values.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }
    fn remove(&self, key: &str) {
        self.values.lock().unwrap().remove(key);
    }
}

#[derive(Default)]
struct Recorder {
    seen: Mutex<Vec<Option<String>>>,
}

impl Listener for Recorder {
    fn session_changed(&self, session: Option<Session>) {
        self.seen.lock().unwrap().push(session.map(|s| s.username));
    }
}

struct Rig {
    server: MockServer,
    core: Core,
    storage: Arc<MemoryStorage>,
    recorder: Arc<Recorder>,
}

async fn rig(token: ResponseTemplate) -> Rig {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/auth/desktop/requests"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "success": true,
            "data": {
                "requestId": "r1",
                "authorizeUrl": format!("{}/app/desktop-authorize#r1", server.uri()),
                "expiresAt": "2026-12-04T10:10:00Z",
            },
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST")).and(path("/api/v1/auth/desktop/token")).respond_with(token).mount(&server).await;
    let storage = Arc::new(MemoryStorage::default());
    let recorder = Arc::new(Recorder::default());
    let mut config = Config::new(server.uri());
    config.client = Some("desktop".into());
    let core = Core::new(config, storage.clone(), recorder.clone()).unwrap();
    Rig { server, core, storage, recorder }
}

fn signed_in() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "success": true,
        "data": {
            "accessToken": "browser-access",
            "refreshToken": "browser-refresh",
            "session": { "id": "u1", "username": "ana" },
        },
    }))
}

fn device() -> BrowserDevice {
    BrowserDevice { name: "ana-laptop".into(), os: "linux".into(), app_version: "0.1.13".into(), locale: Locale::Es }
}

async fn body_of(server: &MockServer, route: &str) -> Value {
    let requests = server.received_requests().await.unwrap();
    let request = requests.iter().find(|r| r.url.path() == route).unwrap_or_else(|| panic!("nadie llamó {route}"));
    serde_json::from_slice(&request.body).unwrap()
}

/// Hace de navegador: vuelve al loopback con el `state` que la app mandó.
async fn come_back(server: &MockServer, code: &str) {
    let started = body_of(server, "/api/v1/auth/desktop/requests").await;
    let port = started["port"].as_u64().unwrap() as u16;
    let state = started["state"].as_str().unwrap().to_string();
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream
        .write_all(format!("GET /callback?code={code}&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
}

/// El challenge viaja al empezar y el verifier sólo en el canje.
///
/// Roturas que atrapa: mandar el verifier al empezar (quien vea el pedido
/// podría canjear el código); mandar al canje un verifier que no es el del
/// challenge; olvidar el método S256 o el equipo.
#[tokio::test]
async fn the_verifier_travels_only_in_the_exchange() {
    let rig = rig(signed_in()).await;
    let attempt = rig.core.begin_browser_sign_in(device()).await.unwrap();
    assert_eq!(attempt.authorize_url, format!("{}/app/desktop-authorize#r1", rig.server.uri()));

    let started = body_of(&rig.server, "/api/v1/auth/desktop/requests").await;
    assert_eq!(started["codeChallengeMethod"], "S256");
    assert_eq!(started["port"].as_u64(), Some(u64::from(attempt.port())));
    assert_eq!(started["deviceName"], "ana-laptop");
    assert_eq!(started["deviceOs"], "linux");
    assert_eq!(started["appVersion"], "0.1.13");
    assert!(started.get("codeVerifier").is_none());

    let core = rig.core.clone();
    let finishing = tokio::spawn(async move { core.finish_browser_sign_in(attempt).await });
    come_back(&rig.server, "the-code").await;
    finishing.await.unwrap().unwrap();

    let exchanged = body_of(&rig.server, "/api/v1/auth/desktop/token").await;
    assert_eq!(exchanged["code"], "the-code");
    let verifier = exchanged["codeVerifier"].as_str().unwrap();
    assert_eq!(challenge_of(verifier), started["codeChallenge"].as_str().unwrap());
    assert!(exchanged.get("codeChallenge").is_none());
    let start_raw = serde_json::to_string(&started).unwrap();
    assert!(!start_raw.contains(verifier), "el verifier salió al empezar");
}

/// La sesión que nace es la de `login`: guardada, en la mano y anunciada.
///
/// Roturas que atrapa: canjear sin guardar (la app vuelve a pedir entrar al
/// reiniciar); no avisar a la pantalla (se queda en la de entrar).
#[tokio::test]
async fn a_browser_sign_in_keeps_the_same_session_as_login() {
    let rig = rig(signed_in()).await;
    let attempt = rig.core.begin_browser_sign_in(device()).await.unwrap();
    let core = rig.core.clone();
    let finishing = tokio::spawn(async move { core.finish_browser_sign_in(attempt).await });
    come_back(&rig.server, "c").await;
    let session = finishing.await.unwrap().unwrap();

    assert_eq!(session.username, "ana");
    assert_eq!(rig.core.session(), Some(session));
    assert_eq!(rig.core.access_token().as_deref(), Some("browser-access"));
    let stored = rig.storage.get("session").expect("no se guardó");
    assert!(stored.contains("browser-refresh"));
    assert_eq!(*rig.recorder.seen.lock().unwrap(), vec![Some("ana".to_string())]);
}

/// Un canje rechazado no deja sesión y dice por qué.
///
/// Rotura que atrapa: guardar algo (o anunciar una sesión) antes de saber
/// que el servidor aceptó el código.
#[tokio::test]
async fn a_refused_exchange_keeps_no_session() {
    let refusal = ResponseTemplate::new(400).set_body_json(json!({ "success": false, "error": "code-invalid", "message": "Code invalid" }));
    let rig = rig(refusal).await;
    let attempt = rig.core.begin_browser_sign_in(device()).await.unwrap();
    let core = rig.core.clone();
    let finishing = tokio::spawn(async move { core.finish_browser_sign_in(attempt).await });
    come_back(&rig.server, "c").await;

    let error = finishing.await.unwrap().unwrap_err();
    assert!(matches!(&error, ApiError::Server { code, .. } if code == "code-invalid"), "{error:?}");
    assert_eq!(rig.core.session(), None);
    assert!(rig.storage.get("session").is_none());
    assert!(rig.recorder.seen.lock().unwrap().is_empty());
}

/// Un pedido cuyo enlace no es de fiar no se abre.
///
/// Rotura que atrapa: abrir lo que diga el servidor (un `http://` a otra
/// máquina, un `javascript:`).
#[tokio::test]
async fn an_untrusted_authorize_url_is_not_offered() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/auth/desktop/requests"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "success": true,
            "data": { "requestId": "r1", "authorizeUrl": "http://evil.example/app#r1", "expiresAt": "" },
        })))
        .mount(&server)
        .await;
    let core = Core::new(Config::new(server.uri()), Arc::new(MemoryStorage::default()), Arc::new(Recorder::default())).unwrap();
    let error = core.begin_browser_sign_in(device()).await.unwrap_err();
    assert!(matches!(&error, ApiError::Server { code, .. } if code == "authorize-url"), "{error:?}");
}
