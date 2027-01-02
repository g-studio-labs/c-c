//! Los `.md` de repos en Documentación contra un servidor de mentira: qué
//! ruta se pide al desplegar un espacio y al leer un fichero, y qué queda a
//! la vista. Cada prueba dice la rotura que atrapa.

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{Config, Core, DocTreeItem, NoListener, NodeKind, Storage};
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param};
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

async fn rig() -> (MockServer, Core) {
    let server = MockServer::start().await;
    let org = json!({ "id": "o1", "name": "Org", "slug": "o1", "role": "member", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z", "timezone": "" });
    let space = json!({ "id": "a", "orgId": "o1", "name": "Espacio", "color": "#888", "people": [], "folders": [], "lists": [{ "id": "l-a", "name": "Lista", "openCount": 1, "taskCount": 2 }] });
    Mock::given(method("GET")).and(path("/api/v1/organizations/")).respond_with(ok(json!([org]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/task-spaces/")).respond_with(ok(json!([space]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/docs/")).respond_with(ok(json!({}))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/tasks/")).respond_with(ok(json!([]))).mount(&server).await;
    let groups = json!([{ "repoId": 7, "fullName": "org/repo", "branch": "main", "files": [{ "id": "f1", "path": "docs/deploy.md", "title": "Deploy" }] }]);
    Mock::given(method("GET")).and(path("/api/v1/repo-docs")).and(query_param("spaceId", "a")).respond_with(ok(groups)).mount(&server).await;
    let doc = json!({ "id": "f1", "repoId": 7, "path": "docs/deploy.md", "title": "Deploy", "body": "# Deploy", "tooLarge": false, "fullName": "org/repo", "branch": "main", "spaceId": "a", "htmlUrl": "https://github.com/org/repo/blob/main/docs/deploy.md" });
    Mock::given(method("GET")).and(path("/api/v1/repo-docs/f1")).respond_with(ok(doc)).mount(&server).await;

    let core = Core::new(Config::new(server.uri()), Arc::new(MemoryStorage::default()), Arc::new(NoListener)).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    core.orgs().load().await;
    core.tree().load("o1").await;
    (server, core)
}

fn items(core: &Core) -> Vec<(DocTreeItem, String)> {
    core.docs().state().docs_tree_rows(&core.tree().state(), "", cac_core::Locale::Es).into_iter().map(|row| (row.item, row.id)).collect()
}

/// Desplegar el espacio pide sus repos (una vez), y leer un fichero deja
/// su cuerpo y cierra el documento abierto.
///
/// Roturas que atrapa: no pedir los repos al desplegar el espacio; pedir
/// `repo-docs` sin `spaceId`; no abrir el camino del fichero que se lee;
/// leer el fichero sin cerrar el documento de un nodo (se verían dos).
#[tokio::test]
async fn unfolding_a_space_fetches_its_repos_and_a_file_reads_in_place() {
    let (_server, core) = rig().await;
    let docs = core.docs();
    docs.enter_module();
    assert!(!items(&core).iter().any(|(item, _)| *item == DocTreeItem::Repo), "sin desplegar no se han pedido");

    docs.toggle_node(NodeKind::Space, "a").await;
    let rows = items(&core);
    assert!(rows.contains(&(DocTreeItem::Repo, "repo:7".into())), "el repo cuelga del espacio: {rows:?}");
    assert!(!rows.iter().any(|(item, _)| *item == DocTreeItem::RepoFile), "plegado hasta que se abre");

    docs.open("a").await;
    docs.open_repo_doc("f1").await;
    let state = docs.state();
    assert!(state.target.is_none(), "el documento de un nodo se cerró");
    assert_eq!(state.repo_open.as_ref().and_then(|doc| doc.body.as_deref()), Some("# Deploy"));
    let rows = items(&core);
    assert!(rows.contains(&(DocTreeItem::RepoFile, "f1".into())), "el camino hasta el fichero va abierto: {rows:?}");

    docs.close_repo_doc();
    assert!(docs.state().repo_target.is_none());
}

/// Un fichero que ya no está deja el aviso, no una pantalla en blanco.
///
/// Roturas que atrapa: tragarse el error y quedarse en «Cargando».
#[tokio::test]
async fn a_file_that_is_gone_says_so() {
    let (server, core) = rig().await;
    Mock::given(method("GET")).and(path("/api/v1/repo-docs/f2")).respond_with(ResponseTemplate::new(404).set_body_json(json!({ "success": false, "error": "not-found" }))).mount(&server).await;
    core.docs().open_repo_doc("f2").await;
    let state = core.docs().state();
    assert!(state.repo_failed && state.repo_open.is_none());
}
