//! Lo que se repite solo cuando no hay respuesta, y lo que no.
//!
//! El servidor de estas pruebas recibe la petición y contesta tarde: para el
//! teléfono es «sin respuesta», aunque el servidor ya se quedó con ella.

use std::sync::Arc;
use std::time::Duration;

use cac_core::{ApiError, Config, Core, Listener, Session, Storage};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Nothing;

impl Storage for Nothing {
    fn get(&self, _: &str) -> Option<String> {
        None
    }
    fn set(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn remove(&self, _: &str) {}
}

struct Quiet;

impl Listener for Quiet {
    fn session_changed(&self, _: Option<Session>) {}
}

async fn signed_in(server: &MockServer) -> Core {
    let mut config = Config::new(server.uri());
    config.request_timeout = Duration::from_secs(1);
    let core = Core::new(config, Arc::new(Nothing), Arc::new(Quiet)).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    core
}

fn ok() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": {} }))
}

/// Guarda y no contesta a tiempo.
fn lost() -> ResponseTemplate {
    ok().set_delay(Duration::from_secs(30))
}

async fn hits(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

async fn send(core: &Core, verb: &str, route: &str) -> Result<u16, ApiError> {
    send_body(core, verb, route, Value::Null).await
}

async fn send_body(core: &Core, verb: &str, route: &str, body: Value) -> Result<u16, ApiError> {
    let body: Option<String> = Some(body.to_string());
    core.request(verb, route, body, true).await.map(|reply| reply.status)
}

/// Rotura que atrapa: repetir lo que crea, y dejarlo doble.
#[tokio::test]
async fn what_creates_something_is_sent_once() {
    for route in [
        "/api/v1/tasks/t1/comments",
        "/api/v1/task-spaces/a/chat",
        "/api/v1/task-lists/l1/tasks",
        "/api/v1/dm/c1/messages?x=/read",
        "/api/v1/organizations/o1/invitations/i1/resend",
        "/api/v1/task-folders/f1/move?dir=up",
        "/api/v1/notes/",
        "/api/v1/requests/REQ-1/answer",
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST")).respond_with(lost()).mount(&server).await;
        let core = signed_in(&server).await;

        assert!(matches!(send(&core, "POST", route).await, Err(ApiError::Network(_))), "{route}");
        assert_eq!(hits(&server).await, 1, "{route}");
    }
}

/// Roturas que atrapa: dejar de curar un socket muerto en lo que se puede
/// repetir sin efecto.
#[tokio::test]
async fn what_leaves_the_same_twice_is_tried_again() {
    for (verb, route) in [
        ("GET", "/api/v1/tasks/t1"),
        ("PUT", "/api/v1/notes/n1"),
        ("DELETE", "/api/v1/tasks/t1"),
        ("POST", "/api/v1/posts/p1/reactions"),
        ("POST", "/api/v1/dm/c1/read"),
        ("POST", "/api/v1/auth/url-ticket?scope=media"),
    ] {
        let server = MockServer::start().await;
        let at = route.split('?').next().unwrap();
        Mock::given(method(verb)).and(path(at)).respond_with(lost()).up_to_n_times(1).mount(&server).await;
        Mock::given(method(verb)).and(path(at)).respond_with(ok()).mount(&server).await;
        let core = signed_in(&server).await;

        assert_eq!(send(&core, verb, route).await.unwrap(), 200, "{verb} {route}");
        assert_eq!(hits(&server).await, 2, "{verb} {route}");
    }
}

/// Un token caducado sí se vuelve a mandar: el servidor no hizo nada.
///
/// Rotura que atrapa: perder el comentario de quien tenía la sesión vencida.
#[tokio::test]
async fn a_refused_token_is_sent_again_after_renewing() {
    let server = MockServer::start().await;
    let route = "/api/v1/tasks/t1/comments";
    Mock::given(method("POST"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({ "success": false, "error": "expired-token", "message": "No" })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST")).and(path(route)).respond_with(ok()).mount(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/auth/refresh"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": { "accessToken": "new", "refreshToken": "next" } })))
        .mount(&server)
        .await;
    let core = signed_in(&server).await;

    assert_eq!(send(&core, "POST", route).await.unwrap(), 200);
    assert_eq!(hits(&server).await, 3);
}

/// Rotura que atrapa: repetir un guardado que dice de qué versión salió (la
/// segunda vez choca contra la primera).
#[tokio::test]
async fn a_save_that_names_its_version_is_sent_once() {
    for verb in ["PATCH", "PUT"] {
        let server = MockServer::start().await;
        Mock::given(method(verb)).respond_with(lost()).mount(&server).await;
        let core = signed_in(&server).await;

        let body = json!({ "body": "x", "baseHash": "h1" });
        assert!(matches!(send_body(&core, verb, "/api/v1/notes/n1", body).await, Err(ApiError::Network(_))));
        assert_eq!(hits(&server).await, 1, "{verb}");
    }
}

/// Rotura que atrapa: repetir solo un texto de nota o documento que aún no
/// tiene versión; o dejar de curar el socket muerto en lo que no lleva texto.
#[tokio::test]
async fn a_text_without_a_version_is_sent_once_and_a_title_is_not() {
    for (verb, route) in [("PATCH", "/api/v1/notes/n1"), ("PUT", "/api/v1/docs/space/a/pages/p1")] {
        for (body, times) in [(json!({ "body": "x" }), 1), (json!({ "title": "x" }), 2)] {
            let server = MockServer::start().await;
            Mock::given(method(verb)).respond_with(lost()).mount(&server).await;
            let core = signed_in(&server).await;

            assert!(send_body(&core, verb, route, body.clone()).await.is_err());
            assert_eq!(hits(&server).await, times, "{verb} {route} {body}");
        }
    }
}
