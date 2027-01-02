//! «Resumen» contra un servidor de mentira. Cada prueba dice la rotura que
//! atrapa, comprobada rompiendo el código (`/mutar`).

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{AlertText, Config, Core, Listener, NoListener, ServerEvent, Session, Storage};
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[path = "support/gated.rs"]
mod gated;
use gated::{front, until, Gate};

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

struct Rig {
    server: MockServer,
    core: Core,
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

fn get(route: &str) -> wiremock::MockBuilder {
    Mock::given(method("GET")).and(path(route.to_string()))
}

fn org(id: &str) -> Value {
    json!({ "id": id, "name": format!("Org {id}"), "slug": id, "role": "member", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z" })
}

fn report(id: &str, status: &str) -> Value {
    json!({ "id": id, "title": format!("r-{id}"), "folio": "", "projectName": "Portal", "status": status, "priority": "high" })
}

fn task(id: &str) -> Value {
    json!({
        "id": id, "seq": 1, "title": format!("t-{id}"), "priority": "normal", "status": "in_progress", "statusName": "En curso", "statusKind": "active",
        "listId": "l1", "listName": "Sprint", "spaceId": "s1", "spaceName": "App", "updatedAt": "2026-11-25T10:00:00Z"
    })
}

/// Dos organizaciones; la que se mira es `o1`.
async fn rig() -> Rig {
    let server = MockServer::start().await;
    get("/api/v1/organizations/").respond_with(ok(json!([org("o1"), org("o2")]))).mount(&server).await;
    get("/api/v1/servers/").respond_with(ok(json!([]))).mount(&server).await;
    get("/api/v1/reports/")
        .and(query_param("orgId", "o1"))
        .respond_with(ok(json!({ "items": [report("r1", "open"), report("r2", "done"), report("r3", "resolved"), report("r4", "closed"), report("r5", "in_progress")], "total": 5 })))
        .mount(&server)
        .await;
    get("/api/v1/tasks/").and(query_param("orgId", "o1")).respond_with(ok(json!([task("t1"), task("t2")]))).mount(&server).await;
    let core = Core::new(Config::new(front(&server.uri())), Arc::new(MemoryStorage::default()), Arc::new(NoListener)).unwrap();
    core.sign_in(serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap(), "access".into(), "refresh".into()).unwrap();
    core.orgs().load().await;
    Rig { server, core }
}

async fn asked(server: &MockServer, route: &str) -> Vec<String> {
    server.received_requests().await.unwrap().iter().filter(|r| r.url.path() == route).map(|r| r.url.query().unwrap_or_default().to_string()).collect()
}

/// Lo que se pide y lo que se cuenta.
///
/// Roturas que atrapa: pedir sin `orgId` (el servidor contesta con todas tus
/// organizaciones y la tarjeta se sale del selector); contar como abierto un
/// reporte hecho o cerrado; no entender el nombre viejo `resolved`.
#[tokio::test]
async fn it_asks_for_this_organization_and_counts_only_open_reports() {
    let rig = rig().await;
    rig.core.overview().load().await;

    let state = rig.core.overview().state();
    assert_eq!(state.reports.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["r1", "r5"]);
    assert_eq!(state.tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t1", "t2"]);
    assert_eq!(asked(&rig.server, "/api/v1/reports/").await, ["limit=50&orgId=o1"]);
    assert_eq!(asked(&rig.server, "/api/v1/tasks/").await, ["limit=50&orgId=o1"]);
    assert_eq!(asked(&rig.server, "/api/v1/servers/").await.len(), 1, "los servidores también se leen");
}

/// Lo que llega de otra organización no se pinta.
///
/// Roturas que atrapa: poner lo que contestó el servidor sin mirar si la
/// organización sigue siendo la misma (al volver a ella saldría lo de una
/// lectura vieja, o lo de otra organización en la nueva).
#[tokio::test]
async fn an_answer_that_arrives_after_switching_organization_is_dropped() {
    let rig = rig().await;
    let gate = Gate::default();
    get("/api/v1/tasks/")
        .and(query_param("orgId", "o1"))
        .respond_with(gate.hold(ok(json!([task("viejo")]))))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&rig.server)
        .await;
    let overview = rig.core.overview();
    let reading = tokio::spawn(async move { overview.load().await });
    until("la lectura de o1, retenida", || gate.held() == 1).await;

    assert!(rig.core.orgs().set_current("o2"));
    gate.open();
    reading.await.unwrap();
    assert!(rig.core.orgs().set_current("o1"));
    let state = rig.core.overview().state();
    assert!(state.tasks.is_empty() && state.reports.is_empty(), "{state:?}");
}

/// Un solo módulo a la vez dentro de «Trabajo».
///
/// Roturas que atrapa: dejar «Por atender» o comunicación delante al abrir el
/// resumen; dejar el resumen delante al abrir lo otro.
#[tokio::test]
async fn it_shares_the_screen_with_the_others() {
    let rig = rig().await;
    rig.core.comms().enter();
    assert!(rig.core.overview().show());
    assert!(rig.core.overview().state().on_screen && !rig.core.comms().state().on_screen);

    assert!(rig.core.requests().show(None));
    assert!(!rig.core.overview().state().on_screen && rig.core.requests().state().on_screen);

    assert!(rig.core.overview().show());
    assert!(!rig.core.requests().state().on_screen);
    rig.core.comms().enter();
    assert!(!rig.core.overview().state().on_screen, "comunicación lo deja atrás");

    rig.core.overview().show();
    rig.core.platform().enter();
    assert!(!rig.core.overview().state().on_screen, "Plataforma también");

    rig.core.overview().show();
    rig.core.show_all_work();
    assert!(!rig.core.overview().state().on_screen, "«Mi trabajo» también");
}

/// Mirando el resumen, lo que cambia fuera lo cambia a él, y una ráfaga es una
/// sola lectura de reportes y tareas, sin volver a preguntar por los
/// servidores.
///
/// Roturas que atrapa: no releer estando delante; una lectura por cada evento
/// de una ráfaga; preguntar por los servidores con cada evento de tarea.
#[tokio::test]
async fn it_rereads_on_task_events_while_in_front_once_and_without_servers() {
    let rig = rig().await;
    rig.core.overview().show();
    rig.core.stream().deliver(ServerEvent { event: "report:new".into(), data: "{}".into() });
    rig.core.stream().deliver(ServerEvent { event: "task:new".into(), data: json!({ "taskId": "t9" }).to_string() });
    until("se vuelve a leer", || rig.core.overview().state().reports.len() == 2).await;
    // Pasada la ventana en que se agrupan, lo que iba a pedirse ya se pidió.
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    assert_eq!(asked(&rig.server, "/api/v1/reports/").await.len(), 1, "una ráfaga es una lectura");
    assert!(asked(&rig.server, "/api/v1/servers/").await.is_empty(), "un evento de tarea no pregunta por los servidores");
}

/// Hasta que el servidor contesta, lo de esa organización está «sin cargar».
///
/// Roturas que atrapa: dar por cargado lo que no ha llegado (el resumen diría
/// «no entró nada» en la organización recién elegida); no marcar lo que sí
/// llegó.
#[tokio::test]
async fn what_is_not_read_yet_is_not_loaded() {
    let rig = rig().await;
    let before = rig.core.overview().state();
    assert!(!before.reports_loaded && !before.tasks_loaded);
    rig.core.overview().load().await;
    let after = rig.core.overview().state();
    assert!(after.reports_loaded && after.tasks_loaded);
    assert!(rig.core.orgs().set_current("o2"));
    let other = rig.core.overview().state();
    assert!(!other.reports_loaded && !other.tasks_loaded, "lo cargado es de la otra organización");
}

/// Abrir una tarea o un documento desde la campana deja atrás el resumen y
/// «Por atender».
///
/// Roturas que atrapa: que el resumen (o «Por atender») siga encendido en el
/// panel debajo de la tarea o del documento abiertos.
#[tokio::test]
async fn opening_a_task_or_a_doc_from_the_bell_leaves_overview_and_requests() {
    let rig = rig().await;
    // `open` de un documento dice si llegó a él: el documento tiene que existir.
    let doc = json!({ "doc": null, "orgId": "o1", "decisions": [], "attachments": [], "tabs": [{ "key": "overview", "body": "", "bodyHash": "h1" }] });
    get("/api/v1/docs/list/l1").respond_with(ok(doc)).mount(&rig.server).await;
    get("/api/v1/docs/list/l1/pages").respond_with(ok(json!([]))).mount(&rig.server).await;
    let space = json!({ "id": "s1", "orgId": "o1", "name": "App", "color": "#888", "people": [], "folders": [], "lists": [{ "id": "l1", "name": "Sprint", "openCount": 1, "taskCount": 2 }] });
    get("/api/v1/task-spaces/").respond_with(ok(json!([space]))).mount(&rig.server).await;
    rig.core.tree().load("o1").await;
    for link in ["/tasks?task=t1", "/tasks?doc=list:l1"] {
        rig.core.overview().show();
        assert!(rig.core.overview().state().on_screen);
        assert!(rig.core.inbox().open(link, "o1").await);
        assert!(!rig.core.overview().state().on_screen, "{link}: el resumen sigue delante");

        rig.core.requests().show(None);
        assert!(rig.core.requests().state().on_screen);
        assert!(rig.core.inbox().open(link, "o1").await);
        assert!(!rig.core.requests().state().on_screen, "{link}: «Por atender» sigue delante");
    }
}

/// Si se deja el resumen dentro del respiro en que se agrupan los eventos, ya
/// no se lee.
///
/// Roturas que atrapa: leer para una pantalla que ya no está delante.
#[tokio::test]
async fn a_read_that_was_waiting_is_dropped_if_the_overview_is_left() {
    let rig = rig().await;
    rig.core.overview().show();
    rig.core.stream().deliver(ServerEvent { event: "task:new".into(), data: json!({ "taskId": "t9" }).to_string() });
    tokio::task::yield_now().await;
    rig.core.overview().leave();
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    assert!(asked(&rig.server, "/api/v1/reports/").await.is_empty());
}

#[derive(Default)]
struct Told(Mutex<Vec<String>>);

impl Listener for Told {
    fn session_changed(&self, _session: Option<Session>) {}
    fn toast(&self, line: AlertText) {
        self.0.lock().unwrap().push(line.key);
    }
}

/// Si el servidor no deja quitar un fijado, la fila vuelve y se dice por qué.
///
/// Roturas que atrapa: tirar el error del DELETE (la fila desaparece, vuelve
/// y nadie dice nada); decirlo dos veces al pasar por el gesto del menú.
#[tokio::test]
async fn a_pin_the_server_will_not_remove_is_told() {
    let told = Arc::new(Told::default());
    let server = MockServer::start().await;
    Mock::given(method("DELETE")).and(path("/api/v1/pins/p1")).respond_with(ResponseTemplate::new(500).set_body_json(json!({ "success": false, "error": { "code": "boom", "message": "x" } }))).expect(1).mount(&server).await;
    let core = Core::new(Config::new(front(&server.uri())), Arc::new(MemoryStorage::default()), told.clone()).unwrap();
    core.sign_in(serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap(), "access".into(), "refresh".into()).unwrap();
    assert!(core.overview().unpin("p1").await.is_err());
    assert_eq!(*told.0.lock().unwrap(), ["common:admin.live.unpinFailed"]);
}
