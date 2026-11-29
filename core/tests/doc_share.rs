//! Los enlaces públicos de una página de documentación contra un servidor
//! de mentira: qué se pide y qué se manda, tal como dice el contrato de
//! command-and-control-496. Cada prueba dice la rotura que atrapa.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{Config, Core, NodeKind, Session, Storage, MAX_ATTACHMENT_BYTES};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path, query_param};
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

struct Quiet;

impl cac_core::Listener for Quiet {
    fn session_changed(&self, _session: Option<Session>) {}
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data }))
}

async fn rig() -> (MockServer, Core) {
    let server = MockServer::start().await;
    let core = Core::new(Config::new(server.uri()), Arc::new(MemoryStorage::default()), Arc::new(Quiet)).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana", "name": "Ana Ruiz" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    (server, core)
}

/// Crear manda la duración elegida a esa página del documento del nodo, listar
/// lee los de esa página, el enlace es el de la web, y revocar es un DELETE
/// del enlace que contesta 204.
///
/// Roturas que atrapa: crear en la ruta de otra página o de otra clase de
/// nodo; mandar la duración con otro nombre o en días; leer un
/// `DocShareResponse` con otros nombres de campo; el enlace sin el token
/// detrás del `#`; revocar por otra ruta, o tomar un 204 sin cuerpo como
/// fallo.
#[tokio::test]
async fn a_page_share_is_created_listed_and_revoked() {
    let (server, core) = rig().await;
    let share = json!({ "id": "s1", "pageId": "p1", "expiresAt": "2026-12-24T15:00:00Z", "createdBy": "u1", "createdByName": "Ana Ruiz", "link": "s1.firma" });
    Mock::given(method("POST"))
        .and(path("/api/v1/docs/list/l1/pages/p1/shares"))
        .and(body_json(json!({ "ttlHours": 720 })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "success": true, "data": share.clone() })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET")).and(path("/api/v1/docs/list/l1/pages/p1/shares")).respond_with(ok(json!([share]))).mount(&server).await;
    Mock::given(method("DELETE")).and(path("/api/v1/doc-shares/s1")).respond_with(ResponseTemplate::new(204)).expect(1).mount(&server).await;

    let shares = core.doc_shares();
    let created = shares.create_share(NodeKind::List, "l1", "p1", 720).await.unwrap();
    assert_eq!((created.page_id.as_str(), created.created_by_name.as_str(), created.expires_at.as_str()), ("p1", "Ana Ruiz", "2026-12-24T15:00:00Z"));
    assert_eq!(shares.link(&created), format!("{}/app/shared#s1.firma", server.uri()));
    assert_eq!(shares.list_shares(NodeKind::List, "l1", "p1").await.unwrap(), [created]);
    shares.revoke_share("s1").await.unwrap();
}

/// La lista de la organización lee los campos que contesta el servidor, pide
/// sólo un espacio cuando se le dice, y su enlace es el de la web.
///
/// Roturas que atrapa: pedir a `/orgs/` en vez de `/organizations/`; no mandar
/// `space` al filtrar; mandarlo cuando no se filtra; leer la clase del nodo o
/// el espacio con otro nombre de campo; el enlace sin el token tras el `#`.
#[tokio::test]
async fn the_org_shares_are_listed_whole_or_by_space() {
    let (server, core) = rig().await;
    let share = json!({
        "id": "s1", "pageId": "p1", "pageTitle": "Propuesta SEO", "docKind": "list", "ownerId": "l1", "ownerName": "Sitio",
        "spaceId": "sp1", "spaceName": "Galena", "expiresAt": "2026-12-28T15:00:00Z", "createdBy": "u1", "createdByName": "Ana Ruiz",
        "mode": "read", "responseCount": 0, "link": "s1.firma",
    });
    Mock::given(method("GET")).and(path("/api/v1/organizations/o1/doc-shares")).and(query_param("space", "sp1")).respond_with(ok(json!([share.clone()]))).expect(1).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/organizations/o1/doc-shares")).respond_with(ok(json!([share]))).expect(1).mount(&server).await;

    let shares = core.doc_shares();
    let all = shares.list_org_shares("o1", None).await.unwrap();
    let galena = shares.list_org_shares("o1", Some("sp1")).await.unwrap();
    assert_eq!(all, galena);
    let first = &all[0];
    assert_eq!((first.page_title.as_str(), first.doc_kind.as_str(), first.owner_id.as_str(), first.space_name.as_str(), first.mode.as_str()), ("Propuesta SEO", "list", "l1", "Galena", "read"));
    assert_eq!(shares.org_link(first), format!("{}/app/shared#s1.firma", server.uri()));
}

fn point_json(id: &str) -> Value {
    json!({
        "id": id, "kind": "aprobar", "options": [], "text": "Texto", "target": null, "status": "open", "statusNote": "", "appliedSha": "",
        "statusAt": null, "retired": false, "stale": false, "pending": true,
        "consensus": { "state": "approved", "votes": [] }, "messages": [],
    })
}

fn points_json(cursor: i64) -> Value {
    json!({ "points": [point_json("1.1")], "general": [], "cursor": cursor })
}

/// Un enlace de responder manda todo lo que se le puso, con los nombres del
/// servidor; sin opciones manda lo de siempre; y los topes se miran antes del
/// viaje (el servidor no recibe nada).
///
/// Roturas que atrapa: perder el modo, la audiencia, la lista, qué ve o la
/// tarea al mandar; mandar un cuerpo distinto en un enlace de leer; no mirar
/// los topes (un POST de más).
#[tokio::test]
async fn a_responding_share_sends_its_options_and_checks_its_caps_first() {
    let (server, core) = rig().await;
    let share = json!({ "id": "s1", "pageId": "p1", "expiresAt": "2026-12-24T15:00:00Z", "createdBy": "u1", "createdByName": "Ana Ruiz", "link": "s1.firma", "mode": "respond", "roster": ["Ana"], "audience": "Equipo", "sees": "page", "taskId": "t1" });
    Mock::given(method("POST"))
        .and(path("/api/v1/docs/list/l1/pages/p1/shares"))
        .and(body_json(json!({ "ttlHours": 168, "mode": "respond", "roster": ["Ana"], "audience": "Equipo", "sees": "page", "taskId": "t1" })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "success": true, "data": share })))
        .expect(1)
        .mount(&server)
        .await;
    let shares = core.doc_shares();
    let options = cac_core::ShareOptions { mode: cac_core::ShareMode::Respond, roster: vec!["Ana".into()], audience: "Equipo".into(), sees: cac_core::ShareSees::Page, task_id: Some("t1".into()) };
    let made = shares.create_share_with(NodeKind::List, "l1", "p1", 168, &options).await.unwrap();
    assert!(made.accepts_answers());
    assert_eq!((made.audience.as_str(), made.sees.as_str(), made.task_id.as_deref()), ("Equipo", "page", Some("t1")));
    let too_many = cac_core::ShareOptions { roster: (0..31).map(|n| format!("n{n}")).collect(), ..options };
    assert!(shares.create_share_with(NodeKind::List, "l1", "p1", 168, &too_many).await.is_err());
    assert_eq!(server.received_requests().await.unwrap().len(), 1, "the refused share never left");
}

/// Leer los puntos manda el cursor, `pending` sólo si se pide, y el enlace
/// codificado; sin enlace no manda `share`.
///
/// Roturas que atrapa: `since` perdido (se relee todo cada vez); `pending=1`
/// mandado siempre o nunca; el `share` sin codificar o mandado vacío.
#[tokio::test]
async fn the_points_are_listed_from_a_cursor_pending_only_when_asked() {
    let (server, core) = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/docs/list/l1/pages/p1/points")).and(query_param("since", "5")).and(query_param("pending", "1")).and(query_param("share", "a b"))
        .respond_with(ok(points_json(9))).expect(1).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/docs/list/l1/pages/p1/points")).and(query_param("since", "0"))
        .respond_with(ok(points_json(4))).expect(1).mount(&server).await;
    let shares = core.doc_shares();
    let pending = shares.list_points(NodeKind::List, "l1", "p1", 5, true, Some("a b")).await.unwrap();
    assert_eq!((pending.cursor, pending.unapplied()), (9, 1));
    let all = shares.list_points(NodeKind::List, "l1", "p1", -3, false, Some("")).await.unwrap();
    assert_eq!(all.cursor, 4);
    let requests = server.received_requests().await.unwrap();
    let plain = requests.iter().find(|r| r.url.query() == Some("since=0")).expect("a plain read with since=0 only");
    assert_eq!(plain.url.query(), Some("since=0"));
}

/// Esperar repite esperas cortas hasta que llega algo o se acaba el tiempo
/// pedido, descontando lo que pidió cada una, y vuelve con lo nuevo.
///
/// Roturas que atrapa: una sola espera larga (la red de 12 s la cortaría);
/// parar tras la primera aunque no haya nada; seguir tras llegar algo; no
/// parar nunca (cada espera sin descontar); pedir más de 10 s por viaje.
#[tokio::test]
async fn waiting_repeats_short_waits_until_something_arrives_or_time_is_up() {
    let (server, core) = rig().await;
    let quiet = json!({ "new": false, "points": null });
    let news = json!({ "new": true, "points": points_json(12) });
    Mock::given(method("GET")).and(path("/api/v1/docs/list/l1/pages/p1/points/wait")).and(query_param("since", "3")).and(query_param("timeout", "10"))
        .respond_with(ok(quiet.clone())).up_to_n_times(1).expect(1).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/docs/list/l1/pages/p1/points/wait")).and(query_param("since", "3")).and(query_param("timeout", "5"))
        .respond_with(ok(news)).expect(1).mount(&server).await;
    let shares = core.doc_shares();
    let wait = shares.wait_points(NodeKind::List, "l1", "p1", 3, 15).await.unwrap();
    assert!(wait.new);
    assert_eq!(wait.points.unwrap().cursor, 12);
    server.reset().await;

    Mock::given(method("GET")).and(path("/api/v1/docs/list/l1/pages/p1/points/wait")).respond_with(ok(quiet)).expect(3).mount(&server).await;
    let wait = shares.wait_points(NodeKind::List, "l1", "p1", 0, 25).await.unwrap();
    assert!(!wait.new);
    let asked: Vec<String> = server.received_requests().await.unwrap().iter().map(|r| r.url.query().unwrap().to_string()).collect();
    assert_eq!(asked, ["since=0&timeout=10", "since=0&timeout=10", "since=0&timeout=5"]);
    server.reset().await;

    let news = json!({ "new": true, "points": points_json(8) });
    Mock::given(method("GET")).and(path("/api/v1/docs/list/l1/pages/p1/points/wait")).respond_with(ok(news)).expect(1).mount(&server).await;
    assert!(shares.wait_points(NodeKind::List, "l1", "p1", 0, 25).await.unwrap().new);
    assert_eq!(server.received_requests().await.unwrap().len(), 1, "it stopped at the first news");
}

/// Contestar manda `{body}` por JSON, a `_` si es la página entera, y con
/// fichero va como formulario con el `body` y el `file`; una respuesta vacía
/// no sale.
///
/// Roturas que atrapa: el punto sin nombre en la ruta de la página entera;
/// perder el `body` al mandar con fichero; mandar un `verdict` (el equipo no
/// vota); un POST con la respuesta vacía.
#[tokio::test]
async fn a_member_reply_goes_to_the_point_or_to_the_whole_page_with_or_without_a_file() {
    let (server, core) = rig().await;
    let message = json!({ "id": "m1", "seq": 3, "kind": "message", "author": { "name": "Ana Ruiz", "external": false, "verified": true, "viaAgent": false }, "body": "ok", "baseHashStale": false, "stale": false, "createdAt": "2026-11-29T10:00:00Z" });
    Mock::given(method("POST")).and(path("/api/v1/docs/list/l1/pages/p1/points/1.1/messages")).and(body_json(json!({ "body": "ok" })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "success": true, "data": message.clone() }))).expect(1).mount(&server).await;
    Mock::given(method("POST")).and(path("/api/v1/docs/list/l1/pages/p1/points/_/messages")).and(wiremock::matchers::header_regex("content-type", "^multipart/form-data; boundary="))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "success": true, "data": message }))).expect(1).mount(&server).await;
    let shares = core.doc_shares();
    let sent = shares.reply_point(NodeKind::List, "l1", "p1", "1.1", "ok", None).await.unwrap();
    assert!(!sent.author.external && sent.author.verified);
    shares.reply_point(NodeKind::List, "l1", "p1", "", "mira esto", Some(("captura.png", vec![1, 2, 3]))).await.unwrap();
    assert!(shares.reply_point(NodeKind::List, "l1", "p1", "1.1", "  ", None).await.is_err());
    assert_eq!(server.received_requests().await.unwrap().len(), 2, "the empty reply never left");
    let form = server.received_requests().await.unwrap().into_iter().find(|r| r.url.path().ends_with("/_/messages")).unwrap();
    let text = String::from_utf8_lossy(&form.body).into_owned();
    assert!(text.contains("name=\"body\"\r\n\r\nmira esto") && text.contains("name=\"file\"; filename=\"captura.png\""));
}

/// Un fichero mayor que el tope no sale: se rechaza antes del viaje.
///
/// Roturas que atrapa: quitar la comprobación de `reply_point` y mandar al
/// servidor un fichero de más para que sea él quien diga que no.
#[tokio::test]
async fn a_reply_file_over_the_cap_is_refused_before_any_request() {
    let (server, core) = rig().await;
    let huge = vec![0u8; MAX_ATTACHMENT_BYTES + 1];
    let error = core.doc_shares().reply_point(NodeKind::List, "l1", "p1", "1.1", "mira", Some(("enorme.bin", huge))).await.unwrap_err();
    assert!(matches!(&error, cac_core::ApiError::Server { code, .. } if code == "too-large"), "{error:?}");
    assert!(server.received_requests().await.unwrap().is_empty(), "el fichero salió al servidor");
}

/// Un `body` que contiene la frontera que se usaría de entrada no corta el
/// formulario: la frontera elegida es otra y el cuerpo se lee entero.
///
/// Roturas que atrapa: elegir la frontera mirando sólo el fichero, de modo que
/// el texto de quien contesta (un agente que cita un multipart) parta el
/// formulario antes de tiempo.
#[tokio::test]
async fn a_body_that_contains_the_boundary_does_not_cut_the_form() {
    let (server, core) = rig().await;
    let message = json!({ "id": "m1", "seq": 3, "kind": "message", "author": { "name": "Ana Ruiz", "external": false, "verified": true, "viaAgent": false }, "body": "x", "baseHashStale": false, "stale": false, "createdAt": "2026-11-29T10:00:00Z" });
    Mock::given(method("POST")).and(path("/api/v1/docs/list/l1/pages/p1/points/1.1/messages"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "success": true, "data": message }))).expect(1).mount(&server).await;
    let body = "cito un formulario:\r\n------cac-file-00000000\r\nContent-Disposition: form-data; name=\"x\"";
    core.doc_shares().reply_point(NodeKind::List, "l1", "p1", "1.1", body, Some(("a.png", vec![1, 2, 3]))).await.unwrap();
    let request = server.received_requests().await.unwrap().remove(0);
    let content_type = request.headers.get("content-type").unwrap().to_str().unwrap().to_string();
    let boundary = content_type.strip_prefix("multipart/form-data; boundary=").expect("dice su frontera");
    assert_ne!(boundary, "----cac-file-00000000", "la frontera está dentro del body");
    let text = String::from_utf8_lossy(&request.body).into_owned();
    assert_eq!(text.matches(&format!("--{boundary}\r\n")).count(), 2, "{text}");
    assert!(text.contains(&format!("name=\"body\"\r\n\r\n{body}\r\n--{boundary}\r\n")), "{text}");
    assert!(text.ends_with(&format!("\r\n--{boundary}--\r\n")));
}

/// Marcar un punto es un PATCH a ese punto con sólo lo que se dijo (lo demás,
/// `null`), y un sha con un estado que no es aplicado no sale.
///
/// Roturas que atrapa: otra ruta o verbo; mandar el sha con `discarded`; el
/// destino perdido; leer el punto devuelto con otros nombres.
#[tokio::test]
async fn marking_a_point_patches_it_and_refuses_a_sha_without_applied() {
    let (server, core) = rig().await;
    let mut applied = point_json("1.1");
    applied["status"] = json!("applied");
    applied["appliedSha"] = json!("abc123");
    Mock::given(method("PATCH")).and(path("/api/v1/docs/list/l1/pages/p1/points/1.1")).and(body_json(json!({ "status": "applied", "note": "listo", "sha": "abc123", "target": null })))
        .respond_with(ok(applied)).expect(1).mount(&server).await;
    let shares = core.doc_shares();
    let change = cac_core::SetPoint { status: Some("applied".into()), note: Some("listo".into()), sha: Some("abc123".into()), target: None };
    let point = shares.set_point(NodeKind::List, "l1", "p1", "1.1", &change).await.unwrap();
    assert_eq!((point.status.as_str(), point.applied_sha.as_str()), ("applied", "abc123"));
    let bad = cac_core::SetPoint { status: Some("discarded".into()), sha: Some("abc123".into()), ..Default::default() };
    assert!(shares.set_point(NodeKind::List, "l1", "p1", "1.1", &bad).await.is_err());
    assert_eq!(server.received_requests().await.unwrap().len(), 1, "the refused change never left");
}

/// El fichero de un mensaje se baja de su ruta, con la sesión.
///
/// Roturas que atrapa: la ruta de otro adjunto; bajar sin sesión (el servidor
/// contesta 404).
#[tokio::test]
async fn a_message_attachment_is_downloaded_from_its_route() {
    let (server, core) = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/doc-point-messages/m1/attachment")).and(wiremock::matchers::header("authorization", "Bearer access"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![7u8, 8, 9])).expect(1).mount(&server).await;
    assert_eq!(core.doc_shares().point_message_attachment("m1").await.unwrap(), [7, 8, 9]);
}
