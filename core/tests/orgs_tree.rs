//! Organizaciones y árbol, contra un servidor de mentira. Cada prueba dice la
//! rotura que atrapa, comprobada rompiendo el código (`/mutar`).

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{
    doc_key, DocsState, Config, Connection, Core, Listener, Locale, Looking, NodeKind, OrgsState, ScopeKind, Session, Storage, TreeClick, TreeRow,
    TreeState,
};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[path = "support/gated.rs"]
mod gated;
use gated::{Gate, GatedProxy};

/// Espera a algo que viene de otro hilo.
async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..300 {
        if done() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("no llegó a pasar: {what}");
}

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

#[derive(Default)]
struct Recorder {
    orgs: Mutex<Vec<OrgsState>>,
    trees: Mutex<Vec<TreeState>>,
    docs: Mutex<Vec<DocsState>>,
}

impl Listener for Recorder {
    fn session_changed(&self, _session: Option<Session>) {}
    fn orgs_changed(&self, state: OrgsState) {
        self.orgs.lock().unwrap().push(state);
    }
    fn tree_changed(&self, state: TreeState) {
        self.trees.lock().unwrap().push(state);
    }
    fn docs_changed(&self, state: DocsState) {
        self.docs.lock().unwrap().push(state);
    }
}

fn org(id: &str, zone: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id, "name": format!("Org {id}"), "slug": id, "role": "member", "memberCount": 2,
        "createdAt": "2026-06-09T12:00:00Z", "clientsSeeOnlyTheirSpace": false,
        "guestsCanUseDevTools": false, "doneNeedsSubtasksDone": false, "timezone": zone,
    })
}

fn space(id: &str, kind: Option<&str>) -> serde_json::Value {
    serde_json::json!({
        "id": id, "orgId": "o1", "name": format!("Espacio {id}"), "color": "#888", "kind": kind,
        "folders": [], "lists": [{ "id": format!("l-{id}"), "name": "tasks", "openCount": 1, "taskCount": 2 }],
        "people": [],
    })
}

struct Rig {
    server: MockServer,
    /// Por donde habla el core: deja pasar todo, y retiene lo que una
    /// prueba ate a una [`Gate`].
    proxy: GatedProxy,
    core: Core,
    storage: Arc<MemoryStorage>,
    recorder: Arc<Recorder>,
}

async fn rig() -> Rig {
    let server = MockServer::start().await;
    let proxy = GatedProxy::start(server.uri());
    let storage = Arc::new(MemoryStorage::default());
    let recorder = Arc::new(Recorder::default());
    let core = Core::new(Config::new(proxy.uri()), storage.clone(), recorder.clone()).unwrap();
    let ana = serde_json::from_value(serde_json::json!({ "id": "u1", "username": "ana" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    Rig { server, proxy, core, storage, recorder }
}

async fn mount_orgs(server: &MockServer, orgs: Vec<serde_json::Value>) {
    Mock::given(method("GET"))
        .and(path("/api/v1/organizations/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope::envelope(&serde_json::json!(orgs))))
        .mount(server)
        .await;
}

/// La primera vez se mira la primera organización, y se recuerda.
///
/// Rotura que atrapa: no elegir ninguna (todas las pantallas pedirían sin
/// organización); no guardar la elegida.
#[tokio::test]
async fn the_first_organization_is_chosen_and_remembered() {
    let rig = rig().await;
    mount_orgs(&rig.server, vec![org("o1", ""), org("o2", "")]).await;

    rig.core.orgs().load().await;

    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o1"));
    assert!(rig.storage.get("orgs").unwrap().contains("o1"));
}

/// Al volver a abrir se sigue en la que se estaba.
///
/// Rotura que atrapa: no leer la guardada; saltar a la primera en cada carga.
#[tokio::test]
async fn reopening_stays_on_the_organization_that_was_open() {
    let rig = rig().await;
    mount_orgs(&rig.server, vec![org("o1", ""), org("o2", "")]).await;
    rig.core.orgs().load().await;
    assert!(rig.core.orgs().set_current("o2"));

    let reopened = Core::new(Config::new(rig.proxy.uri()), rig.storage.clone(), Arc::new(Recorder::default())).unwrap();
    assert_eq!(reopened.orgs().state().current_org_id.as_deref(), Some("o2"), "antes de pedir nada");
    reopened.orgs().load().await;

    assert_eq!(reopened.orgs().state().current_org_id.as_deref(), Some("o2"));
}

/// Una organización que ya no es de esta persona no se queda puesta.
///
/// Rotura que atrapa: conservar la guardada aunque el servidor ya no la dé
/// (todas las pantallas pidiendo datos de una organización que se le niega).
#[tokio::test]
async fn an_organization_that_is_no_longer_theirs_is_dropped() {
    let rig = rig().await;
    rig.storage.set("orgs", r#"{"currentOrgId":"se-fue"}"#).unwrap();
    let core = Core::new(Config::new(rig.proxy.uri()), rig.storage.clone(), Arc::new(Recorder::default())).unwrap();
    mount_orgs(&rig.server, vec![org("o1", "")]).await;

    core.orgs().load().await;

    assert_eq!(core.orgs().state().current_org_id.as_deref(), Some("o1"));
}

/// No se puede cambiar a una organización que no está en la lista.
///
/// Rotura que atrapa: aceptar cualquier id.
#[tokio::test]
async fn switching_only_accepts_their_organizations() {
    let rig = rig().await;
    mount_orgs(&rig.server, vec![org("o1", "")]).await;
    rig.core.orgs().load().await;

    assert!(!rig.core.orgs().set_current("ajena"));
    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o1"));
}

/// La zona es la de la organización que se mira; sin poner, no hay.
///
/// Rotura que atrapa: dar la zona de otra organización; tratar la cadena vacía
/// como una zona.
#[tokio::test]
async fn the_zone_is_the_current_organizations() {
    let rig = rig().await;
    mount_orgs(&rig.server, vec![org("o1", ""), org("o2", "Pacific/Auckland")]).await;
    rig.core.orgs().load().await;

    assert_eq!(rig.core.orgs().state().current_zone(), None);
    rig.core.orgs().set_current("o2");
    assert_eq!(rig.core.orgs().state().current_zone(), Some("Pacific/Auckland"));
}

/// Un fallo al pedirlas no borra las que ya había, y lo dice.
///
/// Rotura que atrapa: vaciar la lista ante un fallo de red (la app se quedaría
/// «sin organizaciones» por un hipo del servidor).
#[tokio::test]
async fn a_failed_load_keeps_what_was_there() {
    let rig = rig().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/organizations/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "success": true, "data": [org("o1", "")] })))
        .up_to_n_times(1)
        .mount(&rig.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/organizations/"))
        .respond_with(ResponseTemplate::new(500).set_body_string(r#"{"success":false,"error":"internal","message":"Something broke"}"#))
        .mount(&rig.server)
        .await;

    rig.core.orgs().load().await;
    rig.core.orgs().load().await;

    let state = rig.core.orgs().state();
    assert_eq!(state.orgs.len(), 1);
    assert_eq!(state.error.as_deref(), Some("Something broke"));
    assert!(!state.loading);
    assert!(rig.recorder.orgs.lock().unwrap().len() >= 4, "cada cambio se anuncia");
}

/// An organization nobody has made a space in yet, whose last document was just
/// emptied: the server leaves the `data` of the tree and of the marks out.
///
/// Breakage it catches: «Request failed» on the first screen of a new one; or
/// the mark of a document that is not there any more.
#[tokio::test]
async fn an_organization_with_no_spaces_is_empty_and_not_a_failure() {
    let rig = rig().await;
    let answer = |data| ResponseTemplate::new(200).set_body_json(envelope::envelope(&data));
    let get = |route| Mock::given(method("GET")).and(path(route));
    let mark = serde_json::json!({ "space:s1": { "tabs": 1, "decisions": 0 } });
    get("/api/v1/docs/").respond_with(answer(mark)).up_to_n_times(1).mount(&rig.server).await;
    for route in ["/api/v1/task-spaces/", "/api/v1/docs/"] {
        get(route).respond_with(answer(serde_json::json!([]))).mount(&rig.server).await;
    }
    rig.core.tree().load("o1").await;
    let state = rig.core.tree().state();
    assert_eq!((state.org_id.as_deref(), state.error, state.spaces.len(), state.loading), (Some("o1"), None, 0, false));

    rig.core.tree().load_doc_marks("o1").await;
    assert_eq!(rig.core.tree().state().doc_marks.len(), 1);
    rig.core.tree().load_doc_marks("o1").await;
    assert!(rig.core.tree().state().doc_marks.is_empty());
}

/// El árbol se pide para una organización, y la sala general no sale.
///
/// Rotura que atrapa: pedirlo sin `orgId`; pintar la sala general, que es un
/// canal y no tiene tareas.
#[tokio::test]
async fn the_tree_is_asked_per_organization_without_the_general_room() {
    let rig = rig().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/task-spaces/"))
        .and(query_param("orgId", "o1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true, "data": [space("general", Some("general")), space("s1", None), space("s2", None)],
        })))
        .mount(&rig.server)
        .await;

    rig.core.tree().load("o1").await;

    let state = rig.core.tree().state();
    assert_eq!(state.spaces.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s1", "s2"]);
    assert_eq!(state.spaces[0].lists[0].open_count, 1);
    assert_eq!(state.error, None);
}

/// Al cambiar de organización, el árbol de la anterior deja de enseñarse ya.
///
/// Rotura que atrapa: dejar el árbol viejo mientras llega el nuevo (un clic
/// ahí acotaría «Mi trabajo» a una lista de otra organización).
#[tokio::test]
async fn switching_organization_clears_the_old_tree_at_once() {
    let rig = rig().await;
    for (org, id) in [("o1", "s1"), ("o2", "s9")] {
        Mock::given(method("GET"))
            .and(path("/api/v1/task-spaces/"))
            .and(query_param("orgId", org))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "success": true, "data": [space(id, None)] })))
            .mount(&rig.server)
            .await;
    }

    rig.core.tree().load("o1").await;
    rig.core.tree().load("o2").await;

    let seen = rig.recorder.trees.lock().unwrap();
    // El primer aviso de la segunda carga: cargando, y ya sin el árbol de o1.
    let switching = &seen[2];
    assert!(switching.loading);
    assert_eq!(switching.org_id.as_deref(), Some("o2"));
    assert!(switching.spaces.is_empty());
    assert_eq!(seen.last().unwrap().spaces[0].id, "s9");
}

/// Recargar la misma organización no parpadea: el árbol sigue mientras llega.
///
/// Rotura que atrapa: vaciar siempre al cargar.
#[tokio::test]
async fn reloading_the_same_organization_keeps_the_tree_meanwhile() {
    let rig = rig().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/task-spaces/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "success": true, "data": [space("s1", None)] })))
        .mount(&rig.server)
        .await;

    rig.core.tree().load("o1").await;
    rig.core.tree().load("o1").await;

    let seen = rig.recorder.trees.lock().unwrap();
    assert!(seen[2].loading);
    assert_eq!(seen[2].spaces.len(), 1);
}

async fn mount_tree(server: &MockServer, org: &str, spaces: Vec<serde_json::Value>) {
    Mock::given(method("GET"))
        .and(path("/api/v1/task-spaces/"))
        .and(query_param("orgId", org))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope::envelope(&serde_json::json!(spaces))))
        .mount(server)
        .await;
}

async fn mount_doc_marks(server: &MockServer, org: &str, marks: serde_json::Value) {
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/"))
        .and(query_param("orgId", org))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope::envelope(&marks)))
        .mount(server)
        .await;
}

/// El árbol sabe qué nodos tienen documentación escrita, cada uno por su clase.
///
/// Roturas que atrapa: marcar la lista con la marca de un espacio del mismo
/// id (la clave lleva la clase); dar por escrito un documento que el servidor
/// dice que no lo está.
#[tokio::test]
async fn the_tree_knows_which_nodes_have_docs() {
    let rig = rig().await;
    mount_tree(&rig.server, "o1", vec![space("s1", None)]).await;
    mount_doc_marks(
        &rig.server,
        "o1",
        serde_json::json!({ "list:n1": { "written": true, "pages": 2 }, "space:n2": { "written": false } }),
    )
    .await;
    rig.core.tree().load("o1").await;

    rig.core.tree().load_doc_marks("o1").await;

    let state = rig.core.tree().state();
    assert_eq!(doc_key(NodeKind::Folder, "x"), "folder:x");
    assert_eq!(state.written_doc(NodeKind::List, "n1").and_then(|mark| mark.pages), Some(2));
    assert!(state.written_doc(NodeKind::Space, "n1").is_none(), "la marca es de la lista, no del espacio");
    assert!(state.written_doc(NodeKind::Space, "n2").is_none(), "está, pero sin nada escrito");
}

/// Las marcas son de una organización: al cambiar se quitan, las de una que
/// ya no se mira no se ponen, y si la petición falla se queda lo que había.
///
/// Roturas que atrapa: enseñar las marcas de la organización anterior sobre
/// el árbol de la nueva; que una respuesta tardía de la anterior pise a la
/// nueva; perder las marcas por un fallo pasajero de red.
#[tokio::test]
async fn doc_marks_belong_to_the_organization_on_screen() {
    let rig = rig().await;
    mount_tree(&rig.server, "o1", vec![space("s1", None)]).await;
    mount_tree(&rig.server, "o2", vec![space("s2", None)]).await;
    let marks = serde_json::json!({ "list:n1": { "written": true } });
    // Contesta una vez; la segunda petición ya no encuentra a nadie (404).
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/"))
        .and(query_param("orgId", "o1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope::envelope(&marks)))
        .up_to_n_times(1)
        .mount(&rig.server)
        .await;
    rig.core.tree().load("o1").await;
    rig.core.tree().load_doc_marks("o1").await;

    rig.core.tree().load_doc_marks("o1").await;
    assert_eq!(rig.core.tree().state().doc_marks.len(), 1, "un fallo deja lo que había");

    rig.core.tree().load("o2").await;
    assert!(rig.core.tree().state().doc_marks.is_empty(), "al cambiar de organización");

    mount_doc_marks(&rig.server, "o1", marks).await;
    rig.core.tree().load_doc_marks("o1").await;
    assert!(rig.core.tree().state().doc_marks.is_empty(), "la respuesta de la anterior no se pone");
}

// ── El árbol tal como se pinta ──────────────────────────────────────────

/// Un espacio con una carpeta dentro (que tiene una lista y otra carpeta con
/// su lista) y una lista suelta que es el canal de un cliente.
fn nested_space(id: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id, "orgId": "o1", "name": format!("Espacio {id}"), "color": "#20D9E8",
        "folders": [{
            "id": format!("f-{id}"), "name": "Carpeta",
            "folders": [{
                "id": format!("ff-{id}"), "name": "Dentro", "folders": [],
                "lists": [{ "id": format!("deep-{id}"), "name": "Honda", "openCount": 4, "taskCount": 4 }],
            }],
            "lists": [{ "id": format!("in-{id}"), "name": "En carpeta", "openCount": 2, "taskCount": 5 }],
        }],
        "lists": [{ "id": format!("l-{id}"), "name": "Suelta", "openCount": 1, "taskCount": 2, "projectId": "p1" }],
        "people": [],
    })
}

fn shape(rows: &[TreeRow]) -> Vec<(String, u32, bool)> {
    rows.iter().map(|row| (row.id.clone(), row.depth, row.open)).collect()
}

fn at(id: &str, depth: u32, open: bool) -> (String, u32, bool) {
    (id.to_string(), depth, open)
}

async fn loaded_tree(spaces: Vec<serde_json::Value>) -> Rig {
    let rig = rig().await;
    mount_tree(&rig.server, "o1", spaces).await;
    rig.core.tree().load("o1").await;
    rig
}

/// Sin nada elegido, los espacios van abiertos y las carpetas cerradas, con
/// las carpetas antes que las listas.
///
/// Roturas que atrapa: desplegarlo todo (lo que se busca queda tres pantallas
/// abajo); no enseñar ni las listas de un espacio; pintar una lista a la
/// altura de su espacio; contar como abiertas sólo las tareas de las listas
/// sueltas.
#[tokio::test]
async fn with_nothing_chosen_spaces_are_open_and_folders_closed() {
    let rig = loaded_tree(vec![nested_space("a")]).await;

    let rows = rig.core.tree().rows();

    assert_eq!(shape(&rows), [at("a", 0, true), at("f-a", 1, false), at("l-a", 1, false)]);
    assert_eq!(rows[0].open_count, 7, "las de todo lo que cuelga del espacio");
    assert_eq!(rows[1].open_count, 6, "las de todo lo que cuelga de la carpeta");
    assert!(rows[0].expandable && rows[1].expandable && !rows[2].expandable);
    assert!(rows[2].client && !rows[0].client, "la lista es el canal de un cliente");
    assert_eq!(rows[2].color, "#20D9E8");
    // Y el tono de su espacio, por si no tuviera color propio: el de «a».
    assert!(rows.iter().all(|row| row.hue == cac_core::hue_index("a")), "cada fila con el tono de su espacio");
}

/// Con «Mi trabajo» acotado a un nodo, va abierta su rama y sólo ésa.
///
/// Roturas que atrapa: dejar plegado el camino hasta lo que se está mirando
/// (no se ve dónde se está); abrir además los demás espacios; no marcar cuál
/// es el nodo activo, o marcar un espacio que comparte id con una lista.
#[tokio::test]
async fn the_branch_of_what_is_being_looked_at_is_the_open_one() {
    let rig = loaded_tree(vec![nested_space("a"), nested_space("b")]).await;

    rig.core.tree().click("deep-b", Looking::Tasks).unwrap();
    let rows = rig.core.tree().rows();

    assert_eq!(
        shape(&rows),
        [
            at("a", 0, false),
            at("b", 0, true),
            at("f-b", 1, true),
            at("ff-b", 2, true),
            at("deep-b", 3, false),
            at("in-b", 2, false),
            at("l-b", 1, false),
        ]
    );
    let active: Vec<&str> = rows.iter().filter(|row| row.active).map(|row| row.id.as_str()).collect();
    assert_eq!(active, ["deep-b"]);

    rig.core.tree().click("a", Looking::Tasks).unwrap();
    let rows = rig.core.tree().rows();
    assert_eq!(shape(&rows)[..3], [at("a", 0, true), at("f-a", 1, false), at("l-a", 1, false)]);
    assert!(rows[0].active);
    assert!(!rows.iter().any(|row| row.id == "b" && row.open));

    // Y al revés: acotado al segundo espacio, el primero se pliega.
    rig.core.tree().click("b", Looking::Tasks).unwrap();
    let open: Vec<String> = rig.core.tree().rows().into_iter().filter(|row| row.open).map(|row| row.id).collect();
    assert_eq!(open, ["b"]);
}

/// La rama abierta es sólo el camino hasta lo que se mira: ni las carpetas
/// de al lado, ni los otros espacios cuando lo acotado es una lista suelta.
///
/// Roturas que atrapa: abrir las carpetas hermanas por las que se pasó al
/// buscar; no reconocer como activa la rama de una lista que cuelga directa
/// del espacio (y dejar entonces todos los espacios abiertos); dar por activo
/// un espacio que comparte id con la lista acotada.
#[tokio::test]
async fn only_the_path_to_what_is_looked_at_opens() {
    let mut space = nested_space("a");
    space["folders"].as_array_mut().unwrap().insert(
        0,
        serde_json::json!({
            "id": "side", "name": "De al lado", "folders": [],
            "lists": [{ "id": "side-list", "name": "Otra", "openCount": 0, "taskCount": 0 }],
        }),
    );
    // Una lista con el mismo id que su espacio: los ids son de tablas
    // distintas y nada impide que coincidan.
    let mut twin = nested_space("b");
    twin["lists"][0]["id"] = serde_json::json!("b");
    let rig = loaded_tree(vec![space, twin]).await;
    let tree = rig.core.tree();

    tree.click("deep-a", Looking::Tasks).unwrap();
    let open: Vec<String> = tree.rows().into_iter().filter(|row| row.open).map(|row| row.id).collect();
    assert_eq!(open, ["a", "f-a", "ff-a"]);

    // Una lista suelta del segundo espacio, la que comparte id con él.
    rig.core.my_work().set_scope(Some(cac_core::WorkScope {
        kind: ScopeKind::List,
        id: "b".into(),
        name: "Suelta".into(),
        org_id: Some("o1".into()),
    }));
    let rows = tree.rows();
    let open: Vec<&str> = rows.iter().filter(|row| row.open).map(|row| row.id.as_str()).collect();
    assert_eq!(open, ["b"]);
    let active: Vec<NodeKind> = rows.iter().filter(|row| row.active).map(|row| row.kind).collect();
    assert_eq!(active, [NodeKind::List]);
}

/// Una carpeta acotada es el nodo activo, y la rama abierta es su camino y
/// ella misma, para que se vea lo que tiene dentro (command-and-control-382).
///
/// Roturas que atrapa: acotar a una carpeta y que el árbol no diga cuál (se
/// filtra sin saber por qué); dejarla plegada, o abrir todos los espacios
/// como si no hubiera nada acotado; dar por activa una lista que comparte id
/// con la carpeta, o buscar la carpeta entre las listas.
#[tokio::test]
async fn a_scoped_folder_is_the_active_row_and_its_branch_opens() {
    // Una lista con el mismo id que la carpeta honda, a su lado: los ids son
    // de tablas distintas y nada impide que coincidan.
    let mut space = nested_space("a");
    space["folders"][0]["lists"][0]["id"] = serde_json::json!("ff-a");
    let rig = loaded_tree(vec![nested_space("b"), space]).await;
    let tree = rig.core.tree();

    assert_eq!(tree.click("f-a", Looking::Tasks), Some(TreeClick::ScopeTasks { kind: ScopeKind::Folder }));
    let rows = tree.rows();
    let open: Vec<&str> = rows.iter().filter(|row| row.open).map(|row| row.id.as_str()).collect();
    assert_eq!(open, ["a", "f-a"]);
    let active: Vec<(NodeKind, &str)> = rows.iter().filter(|row| row.active).map(|row| (row.kind, row.id.as_str())).collect();
    assert_eq!(active, [(NodeKind::Folder, "f-a")]);

    rig.core.my_work().set_scope(Some(cac_core::WorkScope {
        kind: ScopeKind::Folder,
        id: "ff-a".into(),
        name: "Dentro".into(),
        org_id: Some("o1".into()),
    }));
    let rows = tree.rows();
    let open: Vec<&str> = rows.iter().filter(|row| row.open).map(|row| row.id.as_str()).collect();
    assert_eq!(open, ["a", "f-a", "ff-a"]);
    let active: Vec<(NodeKind, &str)> = rows.iter().filter(|row| row.active).map(|row| (row.kind, row.id.as_str())).collect();
    assert_eq!(active, [(NodeKind::Folder, "ff-a")]);
}

/// Lo que se abre o se cierra a mano manda sobre la regla, y se recuerda por
/// organización.
///
/// Roturas que atrapa: un chevrón que no hace nada; que la rama activa se
/// vuelva a abrir sola después de plegarla; olvidarlo al reiniciar; que
/// plegar un espacio en una organización pliegue el del mismo id en otra.
#[tokio::test]
async fn what_is_opened_or_closed_by_hand_wins_and_is_remembered() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    let tree = rig.core.tree();

    tree.toggle("f-a");
    assert_eq!(shape(&tree.rows())[1], at("f-a", 1, true));
    tree.toggle("a");
    assert_eq!(shape(&tree.rows()), [at("a", 0, false)]);
    // Acotar a algo de dentro no lo vuelve a abrir: se cerró a mano.
    tree.click("l-a", Looking::Tasks).unwrap();
    assert_eq!(shape(&tree.rows()), [at("a", 0, false)]);
    tree.toggle("no-existe");
    assert_eq!(rig.core.tree().state().decided.len(), 2);
    // Una lista no se abre ni se cierra, aunque esté a la vista.
    tree.toggle("a");
    assert!(tree.rows().iter().any(|row| row.id == "l-a"));
    tree.toggle("l-a");
    assert!(!tree.state().decided.contains_key("l-a"));
    tree.toggle("a");

    // Otra organización con un espacio del mismo id: no hereda lo plegado.
    mount_tree(&rig.server, "o2", vec![nested_space("a")]).await;
    tree.load("o2").await;
    assert!(tree.rows()[0].open);

    // Y al volver —o al reiniciar la app— sigue como se dejó.
    let again = Core::new(Config::new(rig.proxy.uri()), rig.storage.clone(), rig.recorder.clone()).unwrap();
    again.tree().load("o1").await;
    assert_eq!(shape(&again.tree().rows()), [at("a", 0, false)]);
}

/// Un clic acota «Mi trabajo» a ese nodo, con su nombre y su organización, y
/// el árbol avisa para que se pinte cuál está activo.
///
/// Hasta el 17-nov-2026 esta prueba pedía que una carpeta **no** acotase;
/// desde ese día acota como un espacio o una lista (jose: el árbol es «como
/// un filtro o como un explorador», command-and-control-382).
///
/// Roturas que atrapa: acotar sin sello de organización (el ámbito no se
/// tiraría al cambiar de organización); una carpeta que no acota, o que acota
/// con la clase de otro nodo; no encontrar un nodo que está bajo una rama
/// plegada; que quien pinta el árbol no se entere de que cambió el nodo
/// activo.
#[tokio::test]
async fn a_click_scopes_my_work_to_that_node() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    let tree = rig.core.tree();
    let notices = rig.recorder.trees.lock().unwrap().len();

    // Bajo una carpeta que está cerrada.
    assert_eq!(tree.click("deep-a", Looking::Tasks), Some(TreeClick::ScopeTasks { kind: ScopeKind::List }));
    let scope = rig.core.my_work().state().scope.unwrap();
    assert_eq!((scope.kind, scope.id.as_str(), scope.name.as_str()), (ScopeKind::List, "deep-a", "Honda"));
    assert_eq!(scope.org_id.as_deref(), Some("o1"));
    assert!(rig.recorder.trees.lock().unwrap().len() > notices, "el árbol no avisó");

    assert_eq!(tree.click("f-a", Looking::Tasks), Some(TreeClick::ScopeTasks { kind: ScopeKind::Folder }));
    let scope = rig.core.my_work().state().scope.unwrap();
    assert_eq!((scope.kind, scope.id.as_str(), scope.name.as_str()), (ScopeKind::Folder, "f-a", "Carpeta"));
    assert_eq!(scope.org_id.as_deref(), Some("o1"));
    // Leyendo documentación no se acota: el ámbito que había se queda.
    assert_eq!(tree.click("a", Looking::Docs), Some(TreeClick::OpenDocs));
    assert_eq!(rig.core.my_work().state().scope.unwrap().id, "f-a");
    assert_eq!(tree.click("no-existe", Looking::Tasks), None);
}

/// Un nodo con documento escrito lo dice en su fila.
///
/// Rotura que atrapa: marcar una carpeta con la marca de una lista.
#[tokio::test]
async fn a_row_says_whether_its_node_has_docs() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    mount_doc_marks(
        &rig.server,
        "o1",
        serde_json::json!({ "list:l-a": { "written": true }, "folder:x": { "written": true } }),
    )
    .await;
    rig.core.tree().load_doc_marks("o1").await;

    let with_docs: Vec<String> = rig.core.tree().rows().into_iter().filter(|row| row.has_doc).map(|row| row.id).collect();
    assert_eq!(with_docs, ["l-a"]);
}

// ── Entrar a trabajar ───────────────────────────────────────────────────

async fn mount_tasks(server: &MockServer, org: &str, expect: u64) {
    Mock::given(method("GET"))
        .and(path("/api/v1/tasks/"))
        .and(query_param("orgId", org))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope::envelope(&serde_json::json!([]))))
        .expect(expect)
        .mount(server)
        .await;
}

/// Entrar trae las organizaciones y, de la que se mira, el árbol, sus marcas
/// y «Mi trabajo».
///
/// Roturas que atrapa: una app que abre vacía hasta que alguien pulsa algo;
/// pedir el árbol de una organización que no es la que se mira; quedarse sin
/// las marcas de documentación.
#[tokio::test]
async fn entering_brings_the_organizations_and_what_belongs_to_the_current_one() {
    let rig = rig().await;
    mount_orgs(&rig.server, vec![org("o1", ""), org("o2", "")]).await;
    mount_tree(&rig.server, "o1", vec![space("a", None)]).await;
    mount_doc_marks(&rig.server, "o1", serde_json::json!({ "space:a": { "written": true } })).await;
    mount_tasks(&rig.server, "o1", 1).await;

    rig.core.open_workspace().await;

    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o1"));
    let tree = rig.core.tree().state();
    assert_eq!(tree.org_id.as_deref(), Some("o1"));
    assert_eq!(tree.spaces.len(), 1);
    assert!(tree.written_doc(NodeKind::Space, "a").is_some());
    assert_eq!(rig.core.my_work().state().org_id.as_deref(), Some("o1"));
    // Y deja el stream de eventos en marcha: sin él nada se pone al día solo.
    assert_ne!(rig.core.stream().state().status, Connection::Idle);
    rig.core.stream().stop();
}

/// Cambiar de organización trae lo de la nueva; una que no es suya no cambia
/// nada ni pide nada.
///
/// Roturas que atrapa: cambiar el nombre de arriba y seguir enseñando el
/// árbol y las tareas de la anterior; pedir datos de una organización ajena.
#[tokio::test]
async fn switching_organization_brings_what_belongs_to_the_new_one() {
    let rig = rig().await;
    mount_orgs(&rig.server, vec![org("o1", ""), org("o2", "")]).await;
    mount_tree(&rig.server, "o1", vec![space("a", None)]).await;
    mount_tree(&rig.server, "o2", vec![space("b", None), space("c", None)]).await;
    mount_tasks(&rig.server, "o1", 1).await;
    mount_tasks(&rig.server, "o2", 1).await;
    rig.core.open_workspace().await;
    rig.core.stream().stop();

    assert!(rig.core.switch_org("o2").await);

    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o2"));
    assert_eq!(rig.core.tree().state().spaces.len(), 2);
    assert_eq!(rig.core.my_work().state().org_id.as_deref(), Some("o2"));

    assert!(!rig.core.switch_org("o9").await);
    assert_eq!(rig.core.tree().state().org_id.as_deref(), Some("o2"));
    let asked_o9 = rig.server.received_requests().await.unwrap().iter().any(|request| request.url.query().unwrap_or("").contains("o9"));
    assert!(!asked_o9, "se pidió algo de una organización ajena");
}

// ── La documentación de un nodo ─────────────────────────────────────────

fn doc(tabs: &[(&str, &str)], decisions: serde_json::Value) -> serde_json::Value {
    let tabs: Vec<_> = tabs.iter().map(|(key, body)| serde_json::json!({ "key": key, "body": body })).collect();
    serde_json::json!({ "doc": null, "orgId": "o1", "tabs": tabs, "decisions": decisions, "attachments": [] })
}

async fn mount_doc(server: &MockServer, kind: &str, id: &str, doc: serde_json::Value) {
    Mock::given(method("GET"))
        .and(path(format!("/api/v1/docs/{kind}/{id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope::envelope(&doc)))
        .mount(server)
        .await;
}

/// Abrir la documentación de un nodo la pide por su clase y su id, y la deja
/// para leer en su primera pestaña.
///
/// Roturas que atrapa: pedir la de una carpeta como si fuera una lista (el
/// servidor contesta la de otro nodo, o ninguna); abrir en una pestaña que no
/// es la primera; no avisar a quien pinta; abrir algo que no está en el árbol.
#[tokio::test]
async fn opening_a_nodes_docs_asks_for_them_by_kind_and_id() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    mount_doc(&rig.server, "folder", "f-a", doc(&[("overview", "  # La carpeta\n"), ("runbook", "pasos")], serde_json::json!([]))).await;

    rig.core.docs().open("f-a").await;

    let state = rig.core.docs().state();
    let target = state.target.clone().unwrap();
    assert_eq!((target.kind, target.id.as_str(), target.name.as_str()), (NodeKind::Folder, "f-a", "Carpeta"));
    assert_eq!(state.tab, "overview");
    assert_eq!(state.body(), "# La carpeta");
    assert!(!state.loading && state.error.is_none());
    assert_eq!(state.empty_reason(), None);
    assert_eq!(rig.recorder.docs.lock().unwrap().last(), Some(&state), "quien pinta no se enteró");

    rig.core.docs().open("no-existe").await;
    assert_eq!(rig.core.docs().state().target.unwrap().id, "f-a");
}

/// Cambiar de pestaña enseña su texto, y sólo existen las cuatro.
///
/// Roturas que atrapa: una pestaña que cambia de color y enseña lo mismo;
/// aceptar una clave inventada y quedarse leyendo nada.
#[tokio::test]
async fn a_tab_shows_its_own_text() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    mount_doc(&rig.server, "space", "a", doc(&[("overview", "qué es"), ("runbook", "cómo se levanta")], serde_json::json!([]))).await;
    rig.core.docs().open("a").await;

    rig.core.docs().show_tab("runbook");
    assert_eq!(rig.core.docs().state().body(), "cómo se levanta");

    rig.core.docs().show_tab("inventada");
    assert_eq!(rig.core.docs().state().tab, "runbook");
}

/// Las decisiones salen en su pestaña, todas: la que otra sustituyó queda y dice cuál.
///
/// Roturas que atrapa: esconder la sustituida (se pierde por qué cambió);
/// repetir el registro bajo las cuatro pestañas.
#[tokio::test]
async fn every_decision_shows_and_only_in_its_tab() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    let decisions = serde_json::json!([
        { "id": "d1", "title": "La vieja", "body": "", "decidedAt": "2026-09-30T00:00:00Z", "supersededById": "d2" },
        { "id": "d2", "title": "La nueva", "body": "porque sí", "decidedAt": "2026-10-30T00:00:00Z", "supersedesId": "d1", "via": "mcp" },
    ]);
    mount_doc(&rig.server, "space", "a", doc(&[("overview", "qué es")], decisions)).await;
    rig.core.docs().open("a").await;
    assert!(rig.core.docs().state().shown_decisions().is_empty());

    rig.core.docs().show_tab("decisions");

    let state = rig.core.docs().state();
    let shown = state.shown_decisions();
    assert_eq!(shown.iter().map(|decision| decision.title.as_str()).collect::<Vec<_>>(), ["La vieja", "La nueva"]);
    assert_eq!(state.decision_note(&shown[0], Locale::Es).as_deref(), Some("Ya no vale: la sustituye «La nueva»"));
    assert_eq!(state.decision_note(&shown[1], Locale::Es).as_deref(), Some("Sustituye a «La vieja»"));
    assert!(shown[1].via_agent() && !shown[0].via_agent());
    assert_eq!(state.empty_reason(), None, "con decisiones, la pestaña no está vacía");
}

/// Lo que ya mordió en el nodo se pide por su id, con lo abierto primero, y
/// abrir uno trae su cuerpo una sola vez.
///
/// Roturas que atrapa: pedir los incidentes de otro nodo; lo arreglado por
/// delante de lo abierto; pedir el cuerpo en cada pulsación; un fallo del
/// servidor que tumba el documento.
#[tokio::test]
async fn what_already_bit_in_a_node_is_listed_open_first_and_opens_whole() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    mount_doc(&rig.server, "space", "a", doc(&[("overview", "qué es")], serde_json::json!([]))).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/incidents/"))
        .and(query_param("node", "a"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "success": true, "data": { "incidents": [
            { "id": "i1", "title": "Arreglado", "status": "fixed", "servers": [], "areas": ["k8s"], "recordedAt": "2026-11-01T00:00:00Z", "fixedAt": "2026-11-02T00:00:00Z" },
            { "id": "i2", "title": "Abierto", "status": "open", "servers": [], "areas": [], "recordedAt": "2026-11-03T00:00:00Z" },
        ] } })))
        .mount(&rig.server)
        .await;
    let detail = Mock::given(method("GET"))
        .and(path("/api/v1/incidents/i2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "success": true, "data": {
            "body": "pasó esto", "commits": [{ "sha": "0123456789", "title": "fix" }], "guards": ["t::a"], "createdAt": "2026-11-03T10:00:00Z", "authorName": "Ana",
        } })))
        .expect(1)
        .named("el cuerpo se pide una sola vez");
    detail.mount(&rig.server).await;

    rig.core.docs().open("a").await;
    let ids: Vec<String> = rig.core.docs().state().incidents.iter().map(|incident| incident.id.clone()).collect();
    assert_eq!(ids, ["i2", "i1"]);

    rig.core.docs().toggle_incident("i2").await;
    let state = rig.core.docs().state();
    assert_eq!(state.incident_open.get("i2"), Some(&true));
    assert_eq!(state.incident_details["i2"].body, "pasó esto");

    rig.core.docs().toggle_incident("i2").await;
    rig.core.docs().toggle_incident("i2").await;
    assert_eq!(rig.core.docs().state().incident_open.get("i2"), Some(&true));
}

/// Sin incidentes (o con el servidor sin esa ruta) el documento se lee igual.
///
/// Roturas que atrapa: un 404 de incidentes que deja el documento en error.
#[tokio::test]
async fn a_failing_incident_list_leaves_the_document_alone() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    mount_doc(&rig.server, "space", "a", doc(&[("overview", "qué es")], serde_json::json!([]))).await;
    rig.core.docs().open("a").await;
    let state = rig.core.docs().state();
    assert!(state.incidents.is_empty() && state.error.is_none());
    assert_eq!(state.body(), "qué es");
}

/// Una pestaña sin nada dice que no hay nada, y un fallo dice que falló.
///
/// Roturas que atrapa: una página en blanco que no distingue «vacío» de
/// «roto»; decir «no hay nada escrito» de un documento que no se pudo traer.
#[tokio::test]
async fn an_empty_tab_and_a_failed_load_say_which_they_are() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    mount_doc(&rig.server, "space", "a", doc(&[("overview", "   ")], serde_json::json!([]))).await;
    rig.core.docs().open("a").await;
    assert_eq!(rig.core.docs().state().empty_reason(), Some("work:docs.emptyTab"));
    rig.core.docs().show_tab("decisions");
    assert_eq!(rig.core.docs().state().empty_reason(), Some("work:decisions.empty"));

    // La de esta lista no está montada: el servidor contesta 404.
    rig.core.docs().open("l-a").await;
    let state = rig.core.docs().state();
    assert!(state.error.is_some() && !state.loading);
    assert_eq!(state.empty_reason(), Some("common:last.requestsFailing"));

    // Al volver a pedirla y llegar, el fallo de antes no se queda puesto.
    mount_doc(&rig.server, "list", "l-a", doc(&[("overview", "ya está")], serde_json::json!([]))).await;
    rig.core.docs().open("l-a").await;
    let state = rig.core.docs().state();
    assert_eq!((state.error.as_deref(), state.body()), (None, "ya está"));
}

/// Una respuesta que llega tarde, de un documento que ya no es el que se
/// mira, no se pone.
///
/// Rotura que atrapa: pulsar dos nodos seguidos y acabar leyendo el texto
/// del primero bajo el nombre del segundo.
#[tokio::test]
async fn a_late_answer_for_another_node_is_dropped() {
    let rig = loaded_tree(vec![nested_space("a"), nested_space("b")]).await;
    let late = Gate::default();
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/space/a"))
        .respond_with(late.hold(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "success": true, "data": doc(&[("overview", "lo de a")], serde_json::json!([])) }))))
        .mount(&rig.server)
        .await;
    mount_doc(&rig.server, "space", "b", doc(&[("overview", "lo de b")], serde_json::json!([]))).await;

    let slow = {
        let core = rig.core.clone();
        tokio::spawn(async move { core.docs().open("a").await })
    };
    until("lo de a va en camino", || late.held() == 1).await;
    rig.core.docs().open("b").await;
    late.open();
    slow.await.unwrap();

    let state = rig.core.docs().state();
    assert_eq!((state.target.as_ref().unwrap().id.as_str(), state.body()), ("b", "lo de b"));
}

/// Al abrir la de otro nodo no se queda a la vista la del anterior.
///
/// Rotura que atrapa: leer el runbook de un espacio bajo el nombre de otro
/// mientras llega el suyo (o para siempre, si el suyo falla).
#[tokio::test]
async fn another_nodes_docs_are_not_shown_under_this_ones_name() {
    let rig = loaded_tree(vec![nested_space("a"), nested_space("b")]).await;
    mount_doc(&rig.server, "space", "a", doc(&[("overview", "lo de a")], serde_json::json!([]))).await;
    rig.core.docs().open("a").await;
    rig.core.docs().show_tab("runbook");

    // La de `b` no está montada: falla, y lo de `a` no puede seguir ahí.
    rig.core.docs().open("b").await;

    let state = rig.core.docs().state();
    assert_eq!(state.target.as_ref().unwrap().id, "b");
    assert!(state.tabs.is_empty());
    assert_eq!(state.tab, "overview", "la pestaña elegida en otro documento no se hereda");
}

/// Desde las tareas, cualquier nodo acota —también una carpeta, desde el
/// 17-nov-2026: antes abría siempre su documentación y sacaba de las tareas a
/// quien la pulsaba (jose: «si estabas viendo el calendario, que te deje el
/// calendario filtrando según lo que se clique en el árbol»,
/// command-and-control-382)—; con documentación abierta, cualquier nodo abre
/// la suya.
///
/// Roturas que atrapa: sacar de la documentación a quien la lee; una carpeta
/// que saca de las tareas a quien las mira; abrir documentación al acotar.
#[tokio::test]
async fn a_click_follows_what_is_being_looked_at() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    mount_doc(&rig.server, "folder", "f-a", doc(&[("overview", "carpeta")], serde_json::json!([]))).await;
    mount_doc(&rig.server, "list", "l-a", doc(&[("overview", "lista")], serde_json::json!([]))).await;
    assert_eq!(rig.core.looking(), Looking::Tasks);

    assert_eq!(rig.core.click_node("l-a").await, Some(TreeClick::ScopeTasks { kind: ScopeKind::List }));
    assert!(rig.core.docs().state().target.is_none(), "acotar abrió documentación");

    assert_eq!(rig.core.click_node("f-a").await, Some(TreeClick::ScopeTasks { kind: ScopeKind::Folder }));
    assert_eq!(rig.core.looking(), Looking::Tasks, "una carpeta sacó de las tareas a quien las miraba");
    assert!(rig.core.docs().state().target.is_none());

    // Su documentación está a un clic, como la de cualquier nodo acotado.
    rig.core.open_scope_docs().await;
    assert_eq!(rig.core.looking(), Looking::Docs);
    assert_eq!(rig.core.docs().state().body(), "carpeta");

    // Ya leyendo documentación, la lista abre la suya en vez de acotar.
    assert_eq!(rig.core.click_node("l-a").await, Some(TreeClick::OpenDocs));
    assert_eq!(rig.core.docs().state().body(), "lista");
    assert_eq!(rig.core.my_work().state().scope.unwrap().id, "f-a", "leer la documentación de otro nodo cambió el ámbito");
    // Y la carpeta, la suya.
    assert_eq!(rig.core.click_node("f-a").await, Some(TreeClick::OpenDocs));
    assert_eq!(rig.core.docs().state().body(), "carpeta");
}

/// El botón de documentación abre la del nodo acotado, sea espacio, carpeta o
/// lista, y volver deja en las tareas de ese mismo nodo
/// (command-and-control-372). También desde la de una carpeta: hasta el
/// 17-nov-2026 no acotaba y se volvía a lo que hubiera puesto
/// (command-and-control-382).
///
/// Roturas que atrapa: ofrecer la documentación sólo con una lista delante;
/// volver de la documentación de un nodo a las tareas de otro; volver de la
/// de una carpeta a las tareas del nodo que se miraba antes.
#[tokio::test]
async fn the_docs_button_opens_the_scoped_nodes_docs_and_back_returns_to_its_tasks() {
    let rig = loaded_tree(vec![nested_space("a"), nested_space("b")]).await;
    for (kind, id) in [("space", "a"), ("space", "b"), ("folder", "f-b")] {
        mount_doc(&rig.server, kind, id, doc(&[("overview", id)], serde_json::json!([]))).await;
    }

    // Sin acotar no hay nodo del que colgar.
    rig.core.open_scope_docs().await;
    assert!(rig.core.docs().state().target.is_none());

    rig.core.click_node("a").await;
    rig.core.open_scope_docs().await;
    assert_eq!(rig.core.docs().state().body(), "a");

    // Leyendo, se pasa a la de otro espacio, y al volver las tareas son suyas.
    rig.core.click_node("b").await;
    rig.core.back_to_tasks();
    assert!(rig.core.docs().state().target.is_none());
    assert_eq!(rig.core.my_work().state().scope.unwrap().id, "b");

    // Leyendo la de `b` se pasa a la de su carpeta, y al volver las tareas
    // son las de la carpeta.
    rig.core.open_scope_docs().await;
    rig.core.click_node("f-b").await;
    assert_eq!(rig.core.docs().state().body(), "f-b");
    assert_eq!(rig.core.my_work().state().scope.unwrap().id, "b", "leer no acota");
    rig.core.back_to_tasks();
    assert_eq!(rig.core.looking(), Looking::Tasks);
    let scope = rig.core.my_work().state().scope.unwrap();
    assert_eq!((scope.kind, scope.id.as_str()), (ScopeKind::Folder, "f-b"));
}

/// «Mi trabajo» entero quita el ámbito y cierra el documento, y cambiar de
/// organización también lo cierra.
///
/// Roturas que atrapa: pulsar «Mi trabajo» y seguir en un documento; quedarse
/// leyendo el documento de una organización dentro de otra.
#[tokio::test]
async fn showing_all_work_or_switching_organization_closes_the_docs() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    mount_orgs(&rig.server, vec![org("o1", ""), org("o2", "")]).await;
    mount_tree(&rig.server, "o2", vec![]).await;
    mount_doc(&rig.server, "space", "a", doc(&[("overview", "a")], serde_json::json!([]))).await;
    rig.core.orgs().load().await;
    rig.core.click_node("a").await;
    rig.core.open_scope_docs().await;

    rig.core.show_all_work();
    assert!(rig.core.docs().state().target.is_none());
    assert!(rig.core.my_work().state().scope.is_none());

    rig.core.click_node("a").await;
    rig.core.open_scope_docs().await;
    // Y una tarea abierta (no hace falta que llegue: basta con que lo esté).
    rig.core.tasks().open("t1").await;
    assert!(rig.core.switch_org("o2").await);
    assert!(rig.core.docs().state().target.is_none(), "el documento de la otra organización sigue abierto");
    assert!(rig.core.tasks().state().task_id.is_none(), "la tarea de la otra organización sigue abierta");
}

// ── El filtro por título del panel ──────────────────────────────────────

fn ids(rows: &[TreeRow]) -> Vec<&str> {
    rows.iter().map(|row| row.id.as_str()).collect()
}

/// Escribir parte del nombre de una lista honda la enseña con su camino
/// entero abierto, y nada de lo demás.
///
/// Roturas que atrapa: enseñar la lista sin las carpetas de las que cuelga
/// (no se sabe de qué espacio es); dejar su carpeta plegada, con lo que casa
/// dentro y sin verse; seguir pintando las listas que no casan; ofrecer un
/// chevrón que filtrando no pliega nada; distinguir mayúsculas; casar
/// sólo por el principio del nombre.
#[tokio::test]
async fn a_title_filter_shows_what_matches_with_its_path_open() {
    let rig = loaded_tree(vec![nested_space("a"), nested_space("b")]).await;
    let tree = rig.core.tree();
    // Plegado a mano: filtrando no manda.
    tree.toggle("a");

    let rows = tree.rows_matching(" HOND ");

    assert_eq!(
        shape(&rows),
        [
            at("a", 0, true),
            at("f-a", 1, true),
            at("ff-a", 2, true),
            at("deep-a", 3, false),
            at("b", 0, true),
            at("f-b", 1, true),
            at("ff-b", 2, true),
            at("deep-b", 3, false),
        ]
    );
    assert!(rows.iter().all(|row| !row.expandable), "ofrece plegar lo que filtrando va siempre abierto");
    // A mitad del nombre también: se escribe lo que se recuerda de él.
    assert_eq!(ids(&tree.rows_matching("uelt")), ["a", "l-a", "b", "l-b"]);
    assert!(tree.rows_matching("no existe").is_empty());
}

/// Los acentos no cuentan, ni en lo escrito ni en el nombre.
///
/// Rotura que atrapa: que «operacion» no encuentre «Operación», o al revés.
#[tokio::test]
async fn a_title_filter_ignores_accents() {
    let mut space = nested_space("a");
    space["lists"][0]["name"] = serde_json::json!("Operación");
    let rig = loaded_tree(vec![space]).await;
    let tree = rig.core.tree();

    assert_eq!(ids(&tree.rows_matching("operacion")), ["a", "l-a"]);
    assert_eq!(ids(&tree.rows_matching("ESPÁCIO")), ["a", "f-a", "ff-a", "deep-a", "in-a", "l-a"]);
}

/// Lo que casa enseña también lo que tiene dentro: un espacio, todo lo suyo;
/// una carpeta, sus listas y sus carpetas, bajo el espacio del que cuelga.
///
/// Roturas que atrapa: buscar un espacio por su nombre y verlo vacío; que
/// case una carpeta y no salgan sus listas, o salga sin su espacio; colar
/// las listas sueltas del espacio cuando lo que casó fue una carpeta.
#[tokio::test]
async fn what_matches_shows_what_it_holds() {
    let rig = loaded_tree(vec![nested_space("a"), nested_space("b")]).await;
    let tree = rig.core.tree();

    assert_eq!(ids(&tree.rows_matching("espacio b")), ["b", "f-b", "ff-b", "deep-b", "in-b", "l-b"]);
    assert_eq!(ids(&tree.rows_matching("dentro")), ["a", "f-a", "ff-a", "deep-a", "b", "f-b", "ff-b", "deep-b"]);
    // «Carpeta» casa la carpeta y la lista «En carpeta»: una vez cada una.
    assert_eq!(ids(&tree.rows_matching("carpeta"))[..5], ["a", "f-a", "ff-a", "deep-a", "in-a"]);
}

/// Con el filtro en blanco, el árbol de siempre: con lo plegado a mano.
///
/// Rotura que atrapa: que borrar lo escrito deje el árbol entero desplegado.
#[tokio::test]
async fn a_blank_filter_is_the_usual_tree() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    let tree = rig.core.tree();
    tree.toggle("a");

    assert_eq!(tree.rows_matching("   "), tree.rows());
    assert_eq!(shape(&tree.rows_matching("")), [at("a", 0, false)]);
    assert!(tree.rows()[0].expandable);
}

// ── Las páginas de un documento ─────────────────────────────────────────

fn page_item(id: &str, parent: Option<&str>, title: &str) -> serde_json::Value {
    let mut item = serde_json::json!({ "id": id, "rank": "0.5", "title": title, "hasBody": true, "updatedAt": "2026-11-14T20:17:40Z" });
    if let Some(parent) = parent {
        item["parentId"] = serde_json::json!(parent);
    }
    item
}

/// El árbol de las pruebas, **en el orden en que lo manda el servidor**, que
/// no es el alfabético: «Runbooks» va antes que «Arquitectura».
fn page_tree() -> serde_json::Value {
    serde_json::json!([
        page_item("p-run", None, "Runbooks"),
        page_item("p-arq", None, "Arquitectura"),
        page_item("p-core", Some("p-arq"), "El core"),
        page_item("p-app", Some("p-arq"), ""),
        page_item("p-types", Some("p-core"), "Los tipos"),
    ])
}

async fn mount_pages(server: &MockServer, kind: &str, id: &str, pages: serde_json::Value) {
    Mock::given(method("GET"))
        .and(path(format!("/api/v1/docs/{kind}/{id}/pages")))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope::envelope(&pages)))
        .mount(server)
        .await;
}

fn page_view(id: &str, title: &str, body: &str, trail: &[(&str, &str)], children: serde_json::Value, links: serde_json::Value) -> serde_json::Value {
    let trail: Vec<_> = trail.iter().map(|(id, title)| serde_json::json!({ "id": id, "title": title })).collect();
    serde_json::json!({
        "page": { "id": id, "title": title, "body": body, "docId": "d1", "orgId": "o1", "updatedAt": "2026-11-14T20:17:40Z" },
        "breadcrumb": trail, "children": children, "orgId": "o1", "referencedFrom": links,
    })
}

async fn mount_page(server: &MockServer, kind: &str, owner: &str, view: serde_json::Value) {
    let id = view["page"]["id"].as_str().unwrap().to_string();
    Mock::given(method("GET"))
        .and(path(format!("/api/v1/docs/{kind}/{owner}/pages/{id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope::envelope(&view)))
        .mount(server)
        .await;
}

fn page_shape(state: &DocsState) -> Vec<(String, u32, bool)> {
    state.page_rows(Locale::Es).into_iter().map(|row| (row.id, row.depth, row.open)).collect()
}

/// Un nodo con su documento, su árbol de páginas y la página «Los tipos».
async fn docs_with_pages() -> Rig {
    let rig = loaded_tree(vec![nested_space("a"), nested_space("b")]).await;
    mount_doc(&rig.server, "folder", "f-a", doc(&[("overview", "la portada"), ("links", "## Uno\n\n## Dos")], serde_json::json!([]))).await;
    mount_pages(&rig.server, "folder", "f-a", page_tree()).await;
    let types = page_view(
        "p-types",
        "Los tipos",
        "  ## Qué son\n\nEspejos.\n\n## Cómo se guardan\n",
        &[("p-arq", "Arquitectura"), ("p-core", "El core")],
        serde_json::json!([page_item("p-leaf", Some("p-types"), "")]),
        serde_json::Value::Null,
    );
    mount_page(&rig.server, "folder", "f-a", types).await;
    rig
}

/// Abrir un documento trae su árbol de páginas, por la clase y el id del
/// nodo, y lo pinta en el orden del servidor, con cada página bajo su madre
/// y todo plegado.
///
/// Roturas que atrapa: no pedir las páginas (la hoja sale vacía de un
/// documento que las tiene); pedir las de una lista para una carpeta;
/// ordenarlas por título en vez de dejarlas como las manda el servidor;
/// pintar las hijas a la altura de la raíz, o todas desplegadas; una página
/// sin título en blanco en vez de «Sin título».
#[tokio::test]
async fn a_doc_brings_its_pages_nested_and_in_the_servers_order() {
    let rig = docs_with_pages().await;

    rig.core.docs().open("f-a").await;

    let state = rig.core.docs().state();
    assert_eq!(state.pages.len(), 5);
    assert_eq!(page_shape(&state), [at("p-run", 0, false), at("p-arq", 0, false)]);
    let rows = state.page_rows(Locale::Es);
    assert_eq!((rows[0].has_children, rows[1].has_children), (false, true));
    assert!(!state.on_page() && state.body() == "la portada");

    rig.core.docs().toggle_page("p-arq");
    let state = rig.core.docs().state();
    assert_eq!(page_shape(&state), [at("p-run", 0, false), at("p-arq", 0, true), at("p-core", 1, false), at("p-app", 1, false)]);
    assert_eq!(state.page_rows(Locale::Es)[3].title, "Sin título");
    assert_eq!(rig.recorder.docs.lock().unwrap().last(), Some(&state), "quien pinta no se enteró");

    rig.core.docs().toggle_page("p-arq");
    assert_eq!(page_shape(&rig.core.docs().state()).len(), 2, "plegar no pliega");
}

/// Abrir una página la pide por su id, la deja para leer con su título, sus
/// migas y sus hijas, cierra la hoja y despliega en el árbol lo que lleva a
/// ella. Lo que se pliega a mano sigue plegado; y la portada vuelve.
///
/// Roturas que atrapa: seguir leyendo la pestaña de la portada con una
/// página abierta; no marcar en el árbol cuál se lee, o dejarla escondida
/// tras un chevrón; que la hoja se quede abierta tras elegir; que plegar a
/// mano no sirva mientras se lee una página de dentro; que «volver» deje la
/// página puesta.
#[tokio::test]
async fn a_page_opens_to_be_read_and_the_tree_unfolds_to_it() {
    let rig = docs_with_pages().await;
    rig.core.docs().open("f-a").await;
    rig.core.docs().show_pages().await;
    assert!(rig.core.docs().state().pages_shown);

    rig.core.docs().open_page("p-types").await;

    let state = rig.core.docs().state();
    assert!(state.on_page() && !state.pages_shown && !state.page_loading);
    assert_eq!(state.body(), "## Qué son\n\nEspejos.\n\n## Cómo se guardan");
    assert_eq!(state.empty_reason(), None);
    assert_eq!(state.page_title(Locale::Es).as_deref(), Some("Los tipos"));
    let trail: Vec<String> = state.page_trail(Locale::Es).into_iter().map(|crumb| crumb.id).collect();
    assert_eq!(trail, ["p-arq", "p-core"]);
    let children: Vec<(String, String)> = state.page_children(Locale::Es).into_iter().map(|child| (child.id, child.title)).collect();
    assert_eq!(children, [("p-leaf".to_string(), "Sin título".to_string())]);
    assert_eq!(
        page_shape(&state),
        [at("p-run", 0, false), at("p-arq", 0, true), at("p-core", 1, true), at("p-types", 2, false), at("p-app", 1, false)]
    );
    let active: Vec<String> = state.page_rows(Locale::Es).into_iter().filter(|row| row.active).map(|row| row.id).collect();
    assert_eq!(active, ["p-types"]);
    assert_eq!(rig.recorder.docs.lock().unwrap().last(), Some(&state), "quien pinta no se enteró");

    rig.core.docs().toggle_page("p-arq");
    assert_eq!(page_shape(&rig.core.docs().state()), [at("p-run", 0, false), at("p-arq", 0, false)]);

    rig.core.docs().close_page();
    let state = rig.core.docs().state();
    assert!(!state.on_page() && state.page.is_none());
    assert_eq!(state.body(), "la portada");
}

/// Una página lleva índice esté la portada en la pestaña que esté, no
/// repite el registro de decisiones, y mientras llega dice su título y sus
/// migas con lo que sabe el árbol.
///
/// Roturas que atrapa: una página sin índice por haber dejado la portada en
/// «Enlaces»; las decisiones de la portada bajo cada página; una página sin
/// nombre ni migas hasta que contesta el servidor; el texto de la página
/// anterior bajo el título de la que todavía no ha llegado.
#[tokio::test]
async fn a_page_has_its_own_contents_and_its_name_before_its_text() {
    let rig = docs_with_pages().await;
    let decisions = serde_json::json!([{ "id": "d1", "title": "Vigente", "body": "", "decidedAt": "2026-10-30T00:00:00Z" }]);
    mount_doc(&rig.server, "space", "a", doc(&[("overview", "portada")], decisions)).await;
    mount_pages(&rig.server, "space", "a", page_tree()).await;
    let arriving = Gate::default();
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/space/a/pages/p-types"))
        .respond_with(arriving.hold(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": page_view("p-types", "Los tipos", "## Uno\n\n## Dos", &[("p-arq", "Arquitectura"), ("p-core", "El core")], serde_json::Value::Null, serde_json::Value::Null),
        }))))
        .mount(&rig.server)
        .await;
    mount_page(&rig.server, "space", "a", page_view("p-run", "Runbooks", "lo de antes", &[], serde_json::Value::Null, serde_json::Value::Null)).await;
    rig.core.docs().open("a").await;
    rig.core.docs().show_tab("decisions");
    assert_eq!(rig.core.docs().state().shown_decisions().len(), 1);
    rig.core.docs().open_page("p-run").await;
    assert_eq!(rig.core.docs().state().body(), "lo de antes");

    let docs = rig.core.docs();
    let opening = tokio::spawn(async move { docs.open_page("p-types").await });
    until("la página va en camino", || arriving.held() == 1).await;
    let (gate, arriving) = (arriving, rig.core.docs().state());
    assert!(arriving.page_loading && arriving.page.is_none());
    assert_eq!(arriving.body(), "", "se lee la página anterior bajo el título de la que llega");
    assert_eq!(arriving.empty_reason(), Some("work:tree.loading"));
    assert_eq!(arriving.page_title(Locale::Es).as_deref(), Some("Los tipos"));
    let trail: Vec<String> = arriving.page_trail(Locale::Es).into_iter().map(|crumb| crumb.title).collect();
    assert_eq!(trail, ["Arquitectura", "El core"]);

    gate.open();
    opening.await.unwrap();
    let state = rig.core.docs().state();
    assert!(state.shown_decisions().is_empty(), "el registro de la portada sale bajo la página");
    assert_eq!(state.contents().len(), 2);
    assert!(state.page_children(Locale::Es).is_empty());
}

/// Una página en blanco dice que está vacía, y una que no se pudo abrir
/// dice que no se pudo: ninguna de las dos enseña el texto de la portada ni
/// el de la página anterior.
///
/// Roturas que atrapa: una página rota en blanco, o diciendo «vacía»; el
/// texto de la página de antes bajo el título de la que falló.
#[tokio::test]
async fn an_empty_page_and_a_failed_one_say_which_they_are() {
    let rig = docs_with_pages().await;
    mount_page(&rig.server, "folder", "f-a", page_view("p-app", "", "  \n", &[("p-arq", "Arquitectura")], serde_json::json!([]), serde_json::json!([]))).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/folder/f-a/pages/p-run"))
        .respond_with(ResponseTemplate::new(500).set_body_json(serde_json::json!({ "success": false, "message": "roto" })))
        .mount(&rig.server)
        .await;
    rig.core.docs().open("f-a").await;

    rig.core.docs().open_page("p-app").await;
    let state = rig.core.docs().state();
    assert_eq!(state.empty_reason(), Some("work:docs.emptyPage"));
    assert_eq!(state.page_title(Locale::Es).as_deref(), Some("Sin título"));

    rig.core.docs().open_page("p-types").await;
    rig.core.docs().open_page("p-run").await;
    let state = rig.core.docs().state();
    assert!(state.on_page() && state.page_error.is_some() && !state.page_loading);
    assert_eq!(state.empty_reason(), Some("work:docs.errPage"));
    assert_eq!(state.body(), "", "sigue el texto de la página anterior");
    assert_eq!(state.page_title(Locale::Es).as_deref(), Some("Runbooks"));

    // Abrir otra que sí llega quita el fallo.
    rig.core.docs().open_page("p-types").await;
    assert_eq!(rig.core.docs().state().empty_reason(), None);
}

/// Una página que deja de existir mientras se lee devuelve a la portada al
/// volver a traer el árbol; y una que ya no existía al pulsarla dice que no
/// se pudo abrir y desaparece del árbol.
///
/// Roturas que atrapa: seguir leyendo una página que alguien tiró, con un
/// árbol donde ya no está; pulsar una fila vieja y quedarse en «cargando»
/// para siempre, o con la fila todavía ofrecida.
#[tokio::test]
async fn a_page_that_is_gone_is_not_kept_on_screen() {
    let rig = docs_with_pages().await;
    rig.core.docs().open("f-a").await;
    rig.core.docs().open_page("p-types").await;
    assert!(rig.core.docs().state().on_page());

    // Alguien tira «El core» con lo que cuelga de ella.
    rig.server.reset().await;
    mount_pages(&rig.server, "folder", "f-a", serde_json::json!([page_item("p-run", None, "Runbooks"), page_item("p-arq", None, "Arquitectura")])).await;
    rig.core.docs().show_pages().await;

    let state = rig.core.docs().state();
    assert!(!state.on_page() && state.page.is_none(), "sigue en una página que ya no existe");
    assert_eq!(state.pages.len(), 2);
    assert!(state.pages_shown);

    // Y una fila de un árbol viejo: el servidor contesta 404.
    rig.server.reset().await;
    mount_pages(&rig.server, "folder", "f-a", serde_json::json!([page_item("p-run", None, "Runbooks")])).await;
    rig.core.docs().open_page("p-arq").await;
    let state = rig.core.docs().state();
    assert_eq!(state.empty_reason(), Some("work:docs.errPage"));
    assert!(!state.page_loading);
    assert_eq!(page_shape(&state), [at("p-run", 0, false)], "sigue ofreciendo la que no existe");
    assert_eq!(state.page_title(Locale::Es), None, "le inventa un título a una página de la que no sabe nada");

    // Un árbol que no llega no borra el que había, y lo dice.
    rig.server.reset().await;
    rig.core.docs().reload_pages().await;
    let state = rig.core.docs().state();
    assert!(state.pages_error.is_some());
    assert_eq!(state.pages.len(), 1);
}

/// Otro nodo empieza en su portada, con sus páginas y no las del anterior;
/// el mismo nodo otra vez se queda en la página que se leía. Y una página
/// que llega tarde, de un nodo que ya no es el que se mira, no se pone.
///
/// Roturas que atrapa: leer la página de una carpeta bajo el nombre de otro
/// nodo; el árbol de páginas del documento anterior en la hoja del nuevo;
/// perder la página al volver a pulsar el nodo en que se está, o quedarse
/// con su texto viejo; una
/// respuesta lenta que pinta su página encima de la portada de otro nodo.
#[tokio::test]
async fn another_node_starts_at_its_home_and_the_same_one_keeps_its_page() {
    let rig = docs_with_pages().await;
    mount_doc(&rig.server, "space", "b", doc(&[("overview", "la de b")], serde_json::json!([]))).await;
    mount_pages(&rig.server, "space", "b", serde_json::json!([page_item("p-b", None, "De b")])).await;
    let late = Gate::default();
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/folder/f-a/pages/p-core"))
        .respond_with(late.hold(ResponseTemplate::new(200).set_body_json(
            serde_json::json!({ "success": true, "data": page_view("p-core", "El core", "tarde", &[], serde_json::Value::Null, serde_json::Value::Null) }),
        )))
        .mount(&rig.server)
        .await;
    rig.core.docs().open("f-a").await;
    rig.core.docs().open_page("p-types").await;
    rig.core.docs().toggle_page("p-arq");

    rig.core.docs().open("f-a").await;
    let state = rig.core.docs().state();
    assert_eq!(state.page_id.as_deref(), Some("p-types"), "volver a abrir el mismo nodo perdió la página");
    assert!(state.body().starts_with("## Qué son"));
    assert_eq!(page_shape(&state).len(), 2, "lo plegado a mano se desplegó");
    let asked = rig.server.received_requests().await.unwrap();
    let times = asked.iter().filter(|request| request.url.path() == "/api/v1/docs/folder/f-a/pages/p-types").count();
    assert_eq!(times, 2, "volver a abrir el nodo no puso al día la página que se lee");

    let docs = rig.core.docs();
    let slow = tokio::spawn(async move { docs.open_page("p-core").await });
    until("la página va en camino", || late.held() == 1).await;
    rig.core.docs().open("b").await;
    late.open();
    slow.await.unwrap();

    let state = rig.core.docs().state();
    assert_eq!(state.target.as_ref().unwrap().id, "b");
    assert!(!state.on_page() && state.page.is_none(), "la página de otro nodo se puso encima");
    assert_eq!(state.body(), "la de b");
    assert_eq!(page_shape(&state), [at("p-b", 0, false)]);
    let asked: Vec<String> = rig.server.received_requests().await.unwrap().iter().map(|request| request.url.path().to_string()).collect();
    assert!(asked.contains(&"/api/v1/docs/space/b/pages".to_string()), "no pidió las páginas del nodo nuevo: {asked:?}");
}

/// Lo que enlaza a una página se dice como en la app de siempre, y de ello
/// sólo es un sitio al que ir **otra página de este mismo documento**.
///
/// Roturas que atrapa: una pestaña dicha con su clave cruda («runbook») o
/// sin decir de qué nodo es; ofrecer abrir aquí la página de otro documento
/// (se pediría a este nodo y fallaría) o una tarea; una página sin título
/// en blanco; no distinguir una tarea de una página; un ancla (`#…`) tomada
/// por parte del id de la página, que entonces no existe.
#[tokio::test]
async fn what_links_to_a_page_is_said_and_only_a_page_of_this_doc_is_a_place_to_go() {
    let rig = docs_with_pages().await;
    let links = serde_json::json!([
        { "kind": "page", "title": "El core", "where": "Carpeta", "link": "/tasks?doc=folder:f-a&page=p-core" },
        { "kind": "page", "title": "", "where": "Otro nodo", "link": "/tasks?doc=space:b&page=p-b" },
        { "kind": "tab", "title": "Carpeta", "where": "runbook", "link": "/tasks?doc=folder:f-a&tab=runbook" },
        { "kind": "task", "title": "Subir el backend", "where": "tasks", "link": "/tasks?task=t1" },
    ]);
    mount_page(&rig.server, "folder", "f-a", page_view("p-run", "Runbooks", "texto", &[], serde_json::json!([]), links)).await;
    rig.core.docs().open("f-a").await;
    rig.core.docs().open_page("p-run").await;

    let said: Vec<(bool, String, Option<String>, Option<String>)> =
        rig.core.docs().state().page_backlinks(Locale::Es).into_iter().map(|row| (row.from_task, row.title, row.place, row.page_id)).collect();
    // Lo mismo vale para un enlace escrito en el texto de la página.
    let state = rig.core.docs().state();
    assert_eq!(state.page_for_link("/tasks?doc=folder:f-a&page=p-core#que-es").as_deref(), Some("p-core"));
    assert_eq!(state.page_for_link("/tasks?doc=folder:f-a&section=s1&page=p-core").as_deref(), Some("p-core"));
    // Una dirección entera, aunque acabe igual, es de fuera: el prefijo es
    // exacto, como en la app de siempre (`docRefFromHref`).
    for elsewhere in ["https://cac.example/tasks?doc=folder:f-a&page=p-core", "/tasks?doc=space:b&page=p-b", "/tasks?doc=folder:f-a&tab=runbook", "/tasks?task=t1", "https://example.com/page=p-core", "/tasks?doc=folder:f-a&page="] {
        assert_eq!(state.page_for_link(elsewhere), None, "{elsewhere}");
    }
    assert_eq!(
        said,
        [
            (false, "El core".to_string(), Some("Carpeta".to_string()), Some("p-core".to_string())),
            (false, "Sin título".to_string(), Some("Otro nodo".to_string()), None),
            (false, "Carpeta · Runbook".to_string(), None, None),
            (true, "Subir el backend".to_string(), Some("tasks".to_string()), None),
        ]
    );
}

/// El árbol de páginas de un nodo que llega tarde, cuando ya se mira otro,
/// no se pone.
///
/// Rotura que atrapa: pulsar dos nodos seguidos y ver en la hoja del
/// segundo las páginas del primero, que al pulsarlas se piden al que no es.
#[tokio::test]
async fn a_late_page_tree_for_another_node_is_dropped() {
    let rig = loaded_tree(vec![nested_space("a"), nested_space("b")]).await;
    mount_doc(&rig.server, "space", "a", doc(&[("overview", "la de a")], serde_json::json!([]))).await;
    mount_doc(&rig.server, "space", "b", doc(&[("overview", "la de b")], serde_json::json!([]))).await;
    let late = Gate::default();
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/space/a/pages"))
        .respond_with(late.hold(ResponseTemplate::new(200).set_body_json(envelope::envelope(&page_tree()))))
        .mount(&rig.server)
        .await;
    mount_pages(&rig.server, "space", "b", serde_json::json!([page_item("p-b", None, "De b")])).await;

    let docs = rig.core.docs();
    let slow = tokio::spawn(async move { docs.open("a").await });
    until("las páginas de a van en camino", || late.held() == 1).await;
    until("llega la portada de a", || rig.core.docs().state().body() == "la de a").await;
    rig.core.docs().open("b").await;
    late.open();
    slow.await.unwrap();

    assert_eq!(page_shape(&rig.core.docs().state()), [at("p-b", 0, false)]);
}

/// Poner al día la página que se lee y que falle no la quita de delante.
///
/// Rotura que atrapa: un tropiezo de red al volver a pulsar el nodo cambia
/// lo que se estaba leyendo por «no se pudo abrir esta página».
#[tokio::test]
async fn a_refresh_that_fails_keeps_what_was_being_read() {
    let rig = loaded_tree(vec![nested_space("a")]).await;
    mount_doc(&rig.server, "space", "a", doc(&[("overview", "portada")], serde_json::json!([]))).await;
    mount_pages(&rig.server, "space", "a", page_tree()).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/space/a/pages/p-run"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            serde_json::json!({ "success": true, "data": page_view("p-run", "Runbooks", "lo leído", &[], serde_json::Value::Null, serde_json::Value::Null) }),
        ))
        .up_to_n_times(1)
        .mount(&rig.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/docs/space/a/pages/p-run"))
        .respond_with(ResponseTemplate::new(500).set_body_json(serde_json::json!({ "success": false, "message": "roto" })))
        .mount(&rig.server)
        .await;
    rig.core.docs().open("a").await;
    rig.core.docs().open_page("p-run").await;

    rig.core.docs().open("a").await;

    let state = rig.core.docs().state();
    assert_eq!((state.body(), state.empty_reason()), ("lo leído", None));
    assert!(!state.page_loading);
}

/// A quien sacan de su única organización no le queda nada de ella en
/// memoria.
///
/// Rotura que atrapa: salir antes de vaciar porque ya no hay organización que
/// pedir, y seguir enseñando sus tareas y su árbol.
#[tokio::test]
async fn being_removed_from_the_only_organization_leaves_nothing_of_it() {
    let rig = rig().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/organizations/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "success": true, "data": [org("o1", "")] })))
        .up_to_n_times(1)
        .mount(&rig.server)
        .await;
    mount_orgs(&rig.server, vec![]).await;
    mount_tree(&rig.server, "o1", vec![space("a", None)]).await;
    let task = serde_json::json!({
        "id": "t1", "seq": 1, "title": "Tarea", "priority": "normal", "status": "pending", "statusName": "Open",
        "statusKind": "open", "listId": "l1", "listName": "Lista", "spaceId": "a", "spaceName": "Espacio",
        "updatedAt": "2026-11-14T00:00:00Z",
    });
    Mock::given(method("GET"))
        .and(path("/api/v1/tasks/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "success": true, "data": [task] })))
        .mount(&rig.server)
        .await;
    rig.core.open_workspace().await;
    rig.core.stream().stop();
    assert_eq!(rig.core.my_work().state().tasks.len(), 1);
    assert_eq!(rig.core.tree().state().spaces.len(), 1);

    rig.core.orgs().reload_membership().await;

    assert_eq!(rig.core.orgs().state().current_org_id, None);
    assert_eq!(rig.core.my_work().state().tasks, vec![]);
    assert_eq!(rig.core.my_work().state().loaded_key, None);
    assert!(rig.core.tree().state().spaces.is_empty());
}
