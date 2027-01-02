//! Cuidar un documento contra un servidor de mentira: qué ruta y qué cuerpo
//! lleva cada gesto (historial, papelera, línea fijada), y qué queda a la
//! vista después. Cada prueba dice la rotura que atrapa.

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{AlertText, Config, Core, Listener, NoListener, Session, Storage};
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

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

/// Ana dentro y abierta la documentación del espacio `a`, con dos páginas:
/// `p1` y, colgando de ella, `p2`. Se lee `p1`.
#[derive(Default)]
struct Told(Mutex<Vec<String>>);

impl Listener for Told {
    fn session_changed(&self, _session: Option<Session>) {}
    fn toast(&self, line: AlertText) {
        self.0.lock().unwrap().push(line.key);
    }
}

async fn rig() -> (MockServer, Core) {
    rig_with(Arc::new(NoListener)).await
}

async fn rig_with(listener: Arc<dyn Listener>) -> (MockServer, Core) {
    let server = MockServer::start().await;
    let org = json!({ "id": "o1", "name": "Org", "slug": "o1", "role": "member", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z", "timezone": "" });
    let space = json!({ "id": "a", "orgId": "o1", "name": "Espacio", "color": "#888", "people": [], "folders": [], "lists": [{ "id": "l-a", "name": "Lista", "openCount": 1, "taskCount": 2 }] });
    Mock::given(method("GET")).and(path("/api/v1/organizations/")).respond_with(ok(json!([org]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/task-spaces/")).respond_with(ok(json!([space]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/docs/")).respond_with(ok(json!({}))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/tasks/")).respond_with(ok(json!([]))).mount(&server).await;
    let doc = json!({ "doc": { "id": "d1" }, "orgId": "o1", "tabs": [], "decisions": [], "attachments": [] });
    Mock::given(method("GET")).and(path("/api/v1/docs/space/a")).respond_with(ok(doc)).mount(&server).await;
    let tree = json!([{ "id": "p1", "title": "Arquitectura" }, { "id": "p2", "parentId": "p1", "title": "Capas" }]);
    Mock::given(method("GET")).and(path("/api/v1/docs/space/a/pages")).and(query_param("trashed", "1")).respond_with(ok(json!([{ "id": "p9", "title": "Vieja", "deletedAt": "2026-06-01T12:00:00Z", "subpages": 2 }]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/docs/space/a/pages")).respond_with(ok(tree)).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/docs/space/a/pages/p1")).respond_with(ok(json!({ "page": { "id": "p1", "title": "Arquitectura", "body": "ahora" }, "breadcrumb": [], "children": [] }))).mount(&server).await;

    let core = Core::new(Config::new(server.uri()), Arc::new(MemoryStorage::default()), listener).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    core.orgs().load().await;
    core.tree().load("o1").await;
    core.docs().open("a").await;
    core.docs().open_page("p1").await;
    (server, core)
}

/// El historial es el de la página que se lee y volver a una versión la
/// pide por su id; la papelera lista lo tirado, y sacar algo de ella es un
/// POST a su restauración.
///
/// Roturas que atrapa: pedir las versiones del documento y no las de la
/// página; restaurar con otro id; listar la papelera sin `trashed=1` (saldría
/// el árbol vivo); no volver a pedir el árbol tras restaurar.
#[tokio::test]
async fn history_and_trash_go_to_the_routes_of_the_page() {
    let (server, core) = rig().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/space/a/pages/p1/versions"))
        .respond_with(ok(json!([{ "id": "v2", "title": "Arquitectura", "body": "antes", "authorName": "Luis", "createdAt": "2026-06-02T12:00:00Z" }])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST")).and(path("/api/v1/docs/space/a/pages/p1/versions/v2/restore")).respond_with(ok(json!({ "id": "p1" }))).expect(1).mount(&server).await;
    Mock::given(method("POST")).and(path("/api/v1/docs/space/a/pages/p9/restore")).respond_with(ResponseTemplate::new(204)).expect(1).mount(&server).await;

    let docs = core.docs();
    let versions = docs.page_versions().await.unwrap();
    assert_eq!((versions[0].id.as_str(), versions[0].body.as_str(), versions[0].author_name.as_deref()), ("v2", "antes", Some("Luis")));
    docs.restore_page_version("v2").await.unwrap();

    let trashed = docs.trashed_pages().await.unwrap();
    assert_eq!((trashed[0].id.as_str(), trashed[0].subpages), ("p9", 2));
    docs.restore_trashed_page("p9").await.unwrap();
}

/// Tirar la página que se lee es un DELETE a ella, y cuenta con ella lo que
/// cuelga; con el árbol ya sin ella, se vuelve a la portada.
///
/// Roturas que atrapa: contar sólo la página y no sus hijas (el aviso diría
/// que no se va nada con ella); seguir leyendo una página que ya no existe.
#[tokio::test]
async fn trashing_the_page_counts_what_hangs_from_it_and_goes_home() {
    let (server, core) = rig().await;
    let docs = core.docs();
    assert_eq!(docs.pages_going_with_current(), 2);

    server.reset().await;
    Mock::given(method("DELETE")).and(path("/api/v1/docs/space/a/pages/p1")).respond_with(ok(json!({ "pages": 2 }))).expect(1).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/docs/space/a/pages")).respond_with(ok(json!([]))).mount(&server).await;
    docs.trash_current_page().await.unwrap();
    assert_eq!(docs.state().page_id, None);
}

/// La línea fijada y quien responde van en un PATCH al documento; quitar la
/// línea manda la cadena vacía, y lo que contesta el servidor es lo que se
/// lee después.
///
/// Roturas que atrapa: omitir `pinnedLine` al quitarla; mandar el
/// responsable en otro campo; no actualizar la cabecera con la respuesta.
#[tokio::test]
async fn the_pinned_line_and_the_owner_patch_the_doc() {
    let (server, core) = rig().await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/docs/space/a"))
        .and(body_json(json!({ "pinnedLine": "Backend antes" })))
        .respond_with(ok(json!({ "id": "d1", "pinnedLine": "Backend antes" })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH")).and(path("/api/v1/docs/space/a")).and(body_json(json!({ "maintainerId": "" }))).respond_with(ok(json!({ "id": "d1" }))).expect(1).mount(&server).await;

    let docs = core.docs();
    docs.set_pinned_line(" Backend antes ").await.unwrap();
    assert_eq!(docs.state().info.unwrap().pinned_line.as_deref(), Some("Backend antes"));
    docs.set_maintainer(None).await.unwrap();
}

/// Mover es un POST a la página con la madre y tras quién va; la portada es
/// madre nula. Y la historia de una pestaña pide la pestaña que se lee.
///
/// Roturas que atrapa: mandar `parentId` ausente en vez de nulo (el servidor
/// la dejaría donde estaba); pedir las versiones sin `tab=`; restaurar una
/// pestaña por la ruta de las páginas.
#[tokio::test]
async fn moving_a_page_and_a_tab_history_use_their_own_routes() {
    let (server, core) = rig().await;
    Mock::given(method("POST")).and(path("/api/v1/docs/space/a/pages/p2/move")).and(body_json(json!({ "parentId": null, "afterId": "p1" }))).respond_with(ok(json!({ "id": "p2" }))).expect(1).mount(&server).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/space/a/versions"))
        .and(query_param("tab", "overview"))
        .respond_with(ok(json!([{ "id": "t1", "body": "antes", "createdAt": "2026-06-02T12:00:00Z" }])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST")).and(path("/api/v1/docs/space/a/versions/t1/restore")).respond_with(ok(json!({}))).expect(1).mount(&server).await;

    let docs = core.docs();
    docs.move_page("p2", None).await.unwrap();
    let versions = docs.tab_versions().await.unwrap();
    assert_eq!(versions[0].id, "t1");
    docs.restore_tab_version("t1").await.unwrap();
}

/// Soltar una página donde el servidor dice que no se dice por qué: con su
/// motivo si el catálogo lo conoce y, si no, con el de mover una página.
///
/// Roturas que atrapa: tirar el error sin avisar (la página «no se mueve» y
/// nadie sabe por qué); avisar con una clave que no existe.
#[tokio::test]
async fn a_page_drop_the_server_refuses_is_told() {
    let told = Arc::new(Told::default());
    let (server, core) = rig_with(told.clone()).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/docs/space/a/pages/p2/move"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({ "success": false, "error": { "code": "no-such-code", "message": "no" } })))
        .expect(1)
        .mount(&server)
        .await;
    let result = core.docs().drop_page("p2", "p1", cac_core::DropWhere::After).await;
    assert!(result.is_err());
    assert_eq!(*told.0.lock().unwrap(), ["work:docs.errMove"]);
}

/// El destino de un directo es el nombre de la persona, y se busca por él.
///
/// Roturas que atrapa: enseñar el usuario de acceso en vez del nombre; que
/// buscar por el nombre no la encuentre.
#[tokio::test]
async fn a_direct_destination_is_named_by_its_person() {
    let (server, core) = rig().await;
    let direct = json!({ "conversationId": "c1", "orgId": "o1", "userId": "u2", "username": "luis", "name": "Luis Mora", "unread": 0 });
    Mock::given(method("GET")).and(path("/api/v1/dm/")).respond_with(ok(json!([direct]))).mount(&server).await;
    core.counters().load(Some("o1".into())).await;
    let found = core.docs().share_destinations("mora");
    assert_eq!(found.iter().map(|destination| destination.label.as_str()).collect::<Vec<_>>(), ["Luis Mora"]);
}
