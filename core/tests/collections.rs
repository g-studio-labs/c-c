//! Las colecciones de peticiones contra un servidor de mentira: lo que se
//! manda y cómo se lee lo que contesta.

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{blank_request, Config, Core, Listener, PlatformState, Session, Storage};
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

struct Recorder;

impl Listener for Recorder {
    fn session_changed(&self, _session: Option<Session>) {}
    fn platform_changed(&self, _state: PlatformState) {}
}

async fn rig() -> (MockServer, Core) {
    let server = MockServer::start().await;
    let core = Core::new(Config::new(server.uri()), Arc::new(MemoryStorage::default()), Arc::new(Recorder)).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    (server, core)
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

/// Listar y crear van a `/api/v1/collections/`; una colección sin permiso
/// de escritura no deja editar, y el dueño sí.
///
/// Roturas que atrapa: pedir otra ruta; leer `permission` mal; dejar
/// escribir a quien sólo puede leer; mandar la organización con otro nombre.
#[tokio::test]
async fn collections_are_listed_and_created_for_a_person_or_an_org() {
    let (server, core) = rig().await;
    let list = json!([
        { "id": "c1", "name": "Mine", "permission": "write", "isOwner": true },
        { "id": "c2", "name": "Theirs", "permission": "read", "isOwner": false, "orgId": "o1", "orgName": "Org" }
    ]);
    Mock::given(method("GET")).and(path("/api/v1/collections/")).respond_with(ok(list)).mount(&server).await;
    let collections = core.list_collections().await.unwrap();
    assert_eq!(collections.iter().map(|c| c.can_write()).collect::<Vec<_>>(), [true, false]);
    assert_eq!(collections[1].org_id.as_deref(), Some("o1"));

    Mock::given(method("POST")).and(path("/api/v1/collections/")).respond_with(ok(json!({ "id": "c3", "name": "New", "permission": "write", "isOwner": true }))).mount(&server).await;
    core.create_collection(" New ", Some("o1")).await.unwrap();
    let sent = server.received_requests().await.unwrap().into_iter().find(|r| r.method.as_str() == "POST").unwrap();
    let body: Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!((body["name"].as_str(), body["orgId"].as_str()), (Some("New"), Some("o1")));
}

/// El árbol se guarda entero en `PUT …/tree` con la forma `{nodes: [...]}`, y
/// el que contesta el servidor es el que queda.
///
/// Roturas que atrapa: guardar en otra ruta o sin envolver en `nodes`;
/// perder el `type` de cada nodo; quedarse con lo mandado en vez de lo
/// devuelto.
#[tokio::test]
async fn the_tree_is_saved_whole_and_the_servers_answer_wins() {
    let (server, core) = rig().await;
    let request = blank_request(None);
    let id = request.id().to_string();
    Mock::given(method("PUT")).and(path("/api/v1/collections/c1/tree"))
        .respond_with(ok(json!([{ "id": id, "type": "request", "name": "From server" }])))
        .mount(&server)
        .await;
    let saved = core.save_collection_tree("c1", &[request]).await.unwrap();
    assert_eq!(saved[0].name(), "From server");
    let sent = server.received_requests().await.unwrap().remove(0);
    let body: Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(body["nodes"][0]["type"], "request");
    assert_eq!(body["nodes"][0]["method"], "GET");
}
