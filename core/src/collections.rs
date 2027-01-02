//! Colecciones de peticiones guardadas en el servidor
//! (`app/src/store/collections.store.ts`, `/api/v1/collections`): el árbol de
//! carpetas y peticiones que enseña el cliente de peticiones de las DevTools.
//!
//! El servidor guarda el árbol entero de una vez (`PUT …/tree`), así que aquí
//! el árbol se edita en memoria con funciones puras y quien pinta decide cuándo
//! guardarlo.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::Core;

pub const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyValue {
    pub key: String,
    pub value: String,
    pub enabled: bool,
}

/// Una colección, como la lista el servidor.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CollectionMeta {
    pub id: String,
    pub name: String,
    pub description: String,
    pub owner_id: String,
    pub owner_name: String,
    /// `read` o `write`.
    pub permission: String,
    pub is_owner: bool,
    pub org_id: Option<String>,
    pub org_name: String,
    pub updated_at: String,
}

impl CollectionMeta {
    pub fn can_write(&self) -> bool {
        self.permission == "write" || self.is_owner
    }
}

/// Un nodo del árbol. Una petición lleva método, URL, cabeceras y cuerpo; una
/// carpeta sólo su nombre y si está desplegada. El servidor omite los campos
/// vacíos: al leer se rellenan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "type")]
pub enum Node {
    Request {
        id: String,
        #[serde(default)]
        parent_id: Option<String>,
        #[serde(default)]
        name: String,
        #[serde(default = "default_method")]
        method: String,
        #[serde(default)]
        url: String,
        #[serde(default)]
        headers: Vec<KeyValue>,
        #[serde(default)]
        body: String,
    },
    Folder {
        id: String,
        #[serde(default)]
        parent_id: Option<String>,
        #[serde(default)]
        name: String,
        #[serde(default)]
        expanded: bool,
    },
}

fn default_method() -> String {
    "GET".into()
}

impl Node {
    pub fn id(&self) -> &str {
        match self {
            Node::Request { id, .. } | Node::Folder { id, .. } => id,
        }
    }

    pub fn parent_id(&self) -> Option<&str> {
        match self {
            Node::Request { parent_id, .. } | Node::Folder { parent_id, .. } => parent_id.as_deref(),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Node::Request { name, .. } | Node::Folder { name, .. } => name,
        }
    }

    pub fn is_folder(&self) -> bool {
        matches!(self, Node::Folder { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CollectionDetail {
    pub collection: CollectionMeta,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub nodes: Vec<Node>,
}

/// Un id nuevo, de 128 bits al azar en hexadecimal con forma de UUID v4.
pub fn new_node_id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).expect("the system has randomness");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

/// La petición con que empieza una nueva: la misma que crea la web.
pub fn blank_request(parent_id: Option<&str>) -> Node {
    Node::Request {
        id: new_node_id(),
        parent_id: parent_id.map(str::to_string),
        name: "Untitled Request".into(),
        method: "GET".into(),
        url: String::new(),
        headers: vec![KeyValue { key: "Content-Type".into(), value: "application/json".into(), enabled: true }],
        body: String::new(),
    }
}

pub fn blank_folder(parent_id: Option<&str>) -> Node {
    Node::Folder { id: new_node_id(), parent_id: parent_id.map(str::to_string), name: "New Folder".into(), expanded: true }
}

/// Añade un nodo; si cuelga de una carpeta, la despliega para que se vea.
pub fn add_node(nodes: &mut Vec<Node>, node: Node) {
    if let Some(parent) = node.parent_id().map(str::to_string) {
        for candidate in nodes.iter_mut() {
            if let Node::Folder { id, expanded, .. } = candidate {
                if *id == parent {
                    *expanded = true;
                }
            }
        }
    }
    nodes.push(node);
}

/// Borra un nodo y todo lo que cuelga de él. Devuelve los ids borrados.
pub fn delete_node(nodes: &mut Vec<Node>, id: &str) -> Vec<String> {
    let mut gone = vec![id.to_string()];
    let mut index = 0;
    while index < gone.len() {
        let parent = gone[index].clone();
        gone.extend(nodes.iter().filter(|node| node.parent_id() == Some(parent.as_str())).map(|node| node.id().to_string()));
        index += 1;
    }
    nodes.retain(|node| !gone.iter().any(|id| id == node.id()));
    gone
}

pub fn rename_node(nodes: &mut [Node], id: &str, new_name: &str) {
    for node in nodes.iter_mut() {
        if node.id() == id {
            match node {
                Node::Request { name, .. } | Node::Folder { name, .. } => *name = new_name.to_string(),
            }
        }
    }
}

pub fn toggle_folder(nodes: &mut [Node], id: &str) {
    for node in nodes.iter_mut() {
        if let Node::Folder { id: folder, expanded, .. } = node {
            if folder == id {
                *expanded = !*expanded;
            }
        }
    }
}

/// Copia una petición junto a la original. `None` si no es una petición.
pub fn duplicate_request(nodes: &mut Vec<Node>, id: &str) -> Option<String> {
    let original = nodes.iter().find(|node| node.id() == id && !node.is_folder())?.clone();
    let Node::Request { parent_id, name, method, url, headers, body, .. } = original else { return None };
    let copy_id = new_node_id();
    nodes.push(Node::Request { id: copy_id.clone(), parent_id, name: format!("{name} (copy)"), method, url, headers, body });
    Some(copy_id)
}

/// Lo que se edita de una petición.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RequestEdit {
    pub name: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<KeyValue>,
    pub body: String,
}

pub fn edit_request(nodes: &mut [Node], id: &str, edit: RequestEdit) {
    for node in nodes.iter_mut() {
        if let Node::Request { id: request, name, method, url, headers, body, .. } = node {
            if request == id {
                *name = edit.name.clone();
                *method = edit.method.clone();
                *url = edit.url.clone();
                *headers = edit.headers.clone();
                *body = edit.body.clone();
            }
        }
    }
}

/// Una fila del árbol, tal como se pinta: con su sangría. Lo que cuelga de una
/// carpeta plegada no sale. Una carpeta antes que las peticiones de su nivel,
/// y dentro de cada grupo el orden en que se guardó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    pub id: String,
    pub name: String,
    pub depth: usize,
    pub is_folder: bool,
    pub expanded: bool,
    pub method: String,
}

pub fn tree_rows(nodes: &[Node]) -> Vec<TreeRow> {
    fn walk(nodes: &[Node], parent: Option<&str>, depth: usize, out: &mut Vec<TreeRow>, seen: &mut Vec<String>) {
        let children = nodes.iter().filter(|node| node.parent_id() == parent);
        let (folders, requests): (Vec<&Node>, Vec<&Node>) = children.partition(|node| node.is_folder());
        for node in folders.into_iter().chain(requests) {
            // Un árbol con un ciclo (un padre que es su propio nieto) no se recorre dos veces.
            if seen.iter().any(|id| id == node.id()) {
                continue;
            }
            seen.push(node.id().to_string());
            let (expanded, method) = match node {
                Node::Folder { expanded, .. } => (*expanded, String::new()),
                Node::Request { method, .. } => (false, method.clone()),
            };
            out.push(TreeRow { id: node.id().to_string(), name: node.name().to_string(), depth, is_folder: node.is_folder(), expanded, method });
            if node.is_folder() && expanded {
                walk(nodes, Some(node.id()), depth + 1, out, seen);
            }
        }
    }
    let mut rows = Vec::new();
    walk(nodes, None, 0, &mut rows, &mut Vec::new());
    rows
}

/// Lo que se mandó y lo que contestó, para pintarlo.
pub fn pretty_json(raw: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| raw.to_string()),
        Err(_) => raw.to_string(),
    }
}

/// «512 B», «1.5 KB», «2.00 MB», como lo dice la web.
pub fn format_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// El tono de un estado HTTP: 2xx bien, 3xx neutro, el resto mal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    Good,
    Neutral,
    Bad,
}

pub fn status_tone(status: u16) -> StatusTone {
    match status {
        0..=299 => StatusTone::Good,
        300..=399 => StatusTone::Neutral,
        _ => StatusTone::Bad,
    }
}

/// Una petición con cuerpo no lleva `GET` ni `HEAD`: mandarlos con cuerpo lo
/// rechazan muchos servidores.
pub fn sends_body(method: &str) -> bool {
    !matches!(method, "GET" | "HEAD")
}

/// Qué colecciones hay que guardar y cuándo. Cada guardado manda el árbol
/// entero, así que dos PUT de la misma colección en vuelo pueden llegar al
/// revés y quedarse el viejo: mientras uno vuela, el siguiente espera. Y un
/// PUT que falla deja la colección pendiente, no la da por guardada.
#[derive(Debug, Default)]
pub struct SaveQueue {
    dirty: std::collections::BTreeSet<String>,
    in_flight: std::collections::BTreeSet<String>,
}

impl SaveQueue {
    pub fn mark(&mut self, id: &str) {
        self.dirty.insert(id.to_string());
    }

    /// Lo que se puede mandar ya; pasa a «en vuelo».
    pub fn take_ready(&mut self) -> Vec<String> {
        let ready: Vec<String> = self.dirty.iter().filter(|id| !self.in_flight.contains(*id)).cloned().collect();
        for id in &ready {
            self.dirty.remove(id);
            self.in_flight.insert(id.clone());
        }
        ready
    }

    /// Terminó un PUT. Devuelve si hay otra vez algo listo para mandar de esa
    /// colección (se editó mientras volaba). Un fallo la deja pendiente para
    /// el siguiente intento, sin reintentar en bucle.
    pub fn finished(&mut self, id: &str, ok: bool) -> bool {
        self.in_flight.remove(id);
        if !ok {
            self.dirty.insert(id.to_string());
            return false;
        }
        self.dirty.contains(id)
    }

    pub fn forget(&mut self, id: &str) {
        self.dirty.remove(id);
        self.in_flight.remove(id);
    }

    pub fn is_idle(&self) -> bool {
        self.dirty.is_empty() && self.in_flight.is_empty()
    }

    /// Al cerrar la vista: todo lo pendiente, vuele o no algo antes.
    pub fn drain_all(&mut self) -> Vec<String> {
        self.in_flight.clear();
        std::mem::take(&mut self.dirty).into_iter().collect()
    }
}

impl Core {
    pub async fn list_collections(&self) -> Result<Vec<CollectionMeta>, ApiError> {
        self.get_list("/api/v1/collections/").await
    }

    pub async fn load_collection(&self, id: &str) -> Result<CollectionDetail, ApiError> {
        self.get(&format!("/api/v1/collections/{id}")).await
    }

    pub async fn create_collection(&self, name: &str, org_id: Option<&str>) -> Result<CollectionMeta, ApiError> {
        let body = serde_json::json!({ "name": name.trim(), "description": "", "orgId": org_id });
        self.call("POST", "/api/v1/collections/", Some(body)).await
    }

    pub async fn rename_collection(&self, id: &str, name: &str, description: &str) -> Result<CollectionMeta, ApiError> {
        self.call("PUT", &format!("/api/v1/collections/{id}"), Some(serde_json::json!({ "name": name.trim(), "description": description }))).await
    }

    pub async fn delete_collection(&self, id: &str) -> Result<(), ApiError> {
        self.call_ok("DELETE", &format!("/api/v1/collections/{id}"), None).await
    }

    /// Guarda el árbol entero; devuelve el que quedó en el servidor.
    pub async fn save_collection_tree(&self, id: &str, nodes: &[Node]) -> Result<Vec<Node>, ApiError> {
        self.call("PUT", &format!("/api/v1/collections/{id}/tree"), Some(serde_json::json!({ "nodes": nodes }))).await
    }

    /// Saves the tree of whoever is writing in it: once the burst of changes
    /// ends (`now` does not wait), and one at a time for each collection, or
    /// two could arrive the other way round.
    ///
    /// `None` if something newer was asked meanwhile: what the server answered
    /// is already old, and painting it would take away what was just written.
    pub async fn autosave_collection(&self, id: &str, nodes: &[Node], now: bool) -> Result<Option<Vec<Node>>, ApiError> {
        let me = self.seated();
        let slot = me.own().collection_saves.lock().expect("collection saves lock").entry(id.to_string()).or_default().clone();
        let turn = slot.asked.fetch_add(1, Ordering::SeqCst) + 1;
        let latest = || slot.asked.load(Ordering::SeqCst) == turn;
        if !now {
            crate::rt::sleep(AUTOSAVE_AFTER).await;
        }
        if !latest() {
            return Ok(None);
        }
        let _one = slot.sending.lock().await;
        if !latest() {
            return Ok(None);
        }
        me.still_here()?;
        let saved = me.save_collection_tree(id, nodes).await?;
        Ok(latest().then_some(saved))
    }

    pub async fn collection_shares(&self, id: &str) -> Result<Vec<CollectionShare>, ApiError> {
        self.get_list(&format!("/api/v1/collections/{id}/shares")).await
    }

    pub async fn share_collection(&self, id: &str, username: &str, permission: &str) -> Result<CollectionShare, ApiError> {
        let body = serde_json::json!({ "username": username, "permission": permission });
        self.call("POST", &format!("/api/v1/collections/{id}/shares"), Some(body)).await
    }

    pub async fn unshare_collection(&self, id: &str, user_id: &str) -> Result<(), ApiError> {
        self.call_ok("DELETE", &format!("/api/v1/collections/{id}/shares/{user_id}"), None).await
    }
}

/// How long a tree waits for the next change before it is saved.
const AUTOSAVE_AFTER: Duration = Duration::from_millis(600);

/// Who a collection is shared with. `permission` is `read` or `write`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionShare {
    pub user_id: String,
    pub username: String,
    pub permission: String,
}

/// The saves of one collection: see `Core::autosave_collection`.
#[derive(Default)]
pub(crate) struct SaveSlot {
    asked: AtomicU64,
    sending: tokio::sync::Mutex<()>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rotura que atrapa: mandar un segundo PUT de la misma colección con otro
    /// en vuelo (pueden llegar al revés), o dar por guardado lo que falló.
    #[test]
    fn a_save_waits_for_the_one_in_flight_and_a_failure_stays_pending() {
        let mut queue = SaveQueue::default();
        queue.mark("a");
        assert_eq!(queue.take_ready(), vec!["a".to_string()]);
        queue.mark("a");
        queue.mark("b");
        assert_eq!(queue.take_ready(), vec!["b".to_string()], "a is still in flight");
        assert!(queue.finished("a", true), "a was edited while flying: send it again");
        assert_eq!(queue.take_ready(), vec!["a".to_string()]);
        assert!(!queue.finished("a", false));
        assert!(!queue.finished("b", true));
        assert!(!queue.is_idle(), "the failed one is still pending");
        assert_eq!(queue.drain_all(), vec!["a".to_string()]);
        assert!(queue.is_idle());
    }

    fn request(id: &str, parent: Option<&str>) -> Node {
        Node::Request { id: id.into(), parent_id: parent.map(str::to_string), name: id.into(), method: "GET".into(), url: String::new(), headers: vec![], body: String::new() }
    }

    fn folder(id: &str, parent: Option<&str>, expanded: bool) -> Node {
        Node::Folder { id: id.into(), parent_id: parent.map(str::to_string), name: id.into(), expanded }
    }

    /// Rotura que atrapa: borrar una carpeta y dejar huérfanas sus peticiones
    /// (que el servidor guardaría sin padre, invisibles), o llevarse algo de
    /// otra rama.
    #[test]
    fn deleting_a_folder_deletes_everything_inside_it() {
        let mut nodes = vec![folder("a", None, true), folder("b", Some("a"), true), request("r1", Some("b")), request("r2", Some("a")), request("keep", None), folder("other", None, true), request("r3", Some("other"))];
        let gone = delete_node(&mut nodes, "a");
        assert_eq!(gone.len(), 4);
        let left: Vec<&str> = nodes.iter().map(Node::id).collect();
        assert_eq!(left, ["keep", "other", "r3"]);
    }

    /// Rotura que atrapa: pintar lo que cuelga de una carpeta plegada, o no
    /// sangrar por nivel, o mezclar carpetas y peticiones sin ponerlas antes.
    #[test]
    fn the_rows_follow_the_folders_that_are_open() {
        let nodes = vec![request("top", None), folder("open", None, true), request("inside", Some("open")), folder("shut", None, false), request("hidden", Some("shut"))];
        let rows: Vec<(String, usize)> = tree_rows(&nodes).into_iter().map(|row| (row.id, row.depth)).collect();
        assert_eq!(rows, [("open".to_string(), 0), ("inside".to_string(), 1), ("shut".to_string(), 0), ("top".to_string(), 0)]);
    }

    /// Rotura que atrapa: un árbol malo (dos nodos con el mismo id, o uno que
    /// cuelga de su descendiente) saliendo repetido o colgando la pantalla.
    #[test]
    fn a_repeated_id_is_walked_once() {
        let nodes = vec![folder("a", Some("b"), true), folder("b", Some("a"), true)];
        assert!(tree_rows(&nodes).is_empty());
        let nodes = vec![folder("a", None, true), folder("a", None, true), request("r", Some("a"))];
        assert_eq!(tree_rows(&nodes).len(), 2);
    }

    /// Rotura que atrapa: añadir dentro de una carpeta plegada sin
    /// desplegarla (la petición nueva no se vería).
    #[test]
    fn adding_inside_a_folder_opens_it() {
        let mut nodes = vec![folder("f", None, false)];
        add_node(&mut nodes, request("r", Some("f")));
        assert!(matches!(&nodes[0], Node::Folder { expanded: true, .. }));
    }

    /// Rotura que atrapa: que la copia comparta id con la original, o caiga
    /// en otra carpeta, o no diga que es copia.
    #[test]
    fn a_copy_sits_next_to_its_original_with_its_own_id() {
        let mut nodes = vec![folder("f", None, true), request("r", Some("f"))];
        let copy = duplicate_request(&mut nodes, "r").unwrap();
        assert_ne!(copy, "r");
        let copied = nodes.iter().find(|node| node.id() == copy).unwrap();
        assert_eq!((copied.parent_id(), copied.name()), (Some("f"), "r (copy)"));
        assert!(duplicate_request(&mut nodes, "f").is_none());
    }

    /// Rotura que atrapa: no rellenar lo que el servidor omite (una petición
    /// sin `method` ni `headers` rompía a la web en `.url.trim()`), o que el
    /// árbol que se guarda no tenga la forma `{type, parentId}` que espera.
    #[test]
    fn a_node_the_server_trimmed_is_filled_in_and_goes_back_in_its_shape() {
        let nodes: Vec<Node> = serde_json::from_str(r#"[{"id":"r","type":"request","name":"x"},{"id":"f","type":"folder","name":"d","parentId":null,"expanded":true}]"#).unwrap();
        assert!(matches!(&nodes[0], Node::Request { method, url, headers, .. } if method == "GET" && url.is_empty() && headers.is_empty()));
        let back = serde_json::to_value(&nodes).unwrap();
        assert_eq!(back[0]["type"], "request");
        assert_eq!(back[0]["method"], "GET");
        assert_eq!(back[1]["type"], "folder");
        assert!(back[1]["parentId"].is_null());
    }

    #[test]
    fn ids_are_unique_and_uuid_shaped() {
        let (a, b) = (new_node_id(), new_node_id());
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(a.as_bytes()[14], b'4');
    }

    /// Rotura que atrapa: pintar el cuerpo JSON sin sangrar, o tragarse un
    /// cuerpo que no es JSON.
    #[test]
    fn json_is_indented_and_anything_else_is_left_alone() {
        assert_eq!(pretty_json(r#"{"a":1}"#), "{\n  \"a\": 1\n}");
        assert_eq!(pretty_json("not json"), "not json");
    }

    #[test]
    fn sizes_and_tones_read_like_the_web() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(2 * 1024 * 1024), "2.00 MB");
        assert_eq!((status_tone(204), status_tone(302), status_tone(404)), (StatusTone::Good, StatusTone::Neutral, StatusTone::Bad));
        assert!(!sends_body("GET") && sends_body("POST"));
    }
}
