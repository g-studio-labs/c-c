//! Lo escrito sin mandar (`drafts.rs`): es de quien lo escribió.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use cac_core::{CommentDraft, Config, Core, Listener, Session, Storage, TaskState};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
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

struct Quiet;

impl Listener for Quiet {
    fn session_changed(&self, _session: Option<Session>) {}
}

fn sign_in(core: &Core, id: &str) {
    let person = serde_json::from_value(json!({ "id": id, "username": id })).unwrap();
    core.sign_in(person, format!("access-{id}"), format!("refresh-{id}")).unwrap();
}

/// Roturas que atrapa: el texto de Ana a la vista de Bob; el de Ana perdido
/// porque entró Bob; guardar bajo quien esté dentro y no bajo quien escribía;
/// un texto borrado que vuelve.
#[tokio::test]
async fn a_draft_belongs_to_who_wrote_it() {
    let core = Core::new(Config::new("http://127.0.0.1:9"), Arc::new(MemoryStorage::default()), Arc::new(Quiet)).unwrap();
    let text = |task: &str| core.comment_draft(task).map(|draft| draft.text);
    assert_eq!(text("t1"), None);

    sign_in(&core, "ana");
    core.keep_comment_draft("ana", "t1", "half a thought", false);
    core.keep_comment_draft("ana", "t2", "another", false);
    assert_eq!(text("t1").as_deref(), Some("half a thought"));

    sign_in(&core, "bob");
    assert_eq!(text("t1"), None);
    // La última tecla de Ana llega cuando ya está Bob.
    core.keep_comment_draft("ana", "t1", "half a thought, finished", false);
    assert_eq!(text("t1"), None);

    sign_in(&core, "ana");
    assert_eq!(text("t1").as_deref(), Some("half a thought, finished"));
    core.keep_comment_draft("ana", "t1", "", false);
    assert_eq!(text("t1"), None);
    assert_eq!(text("t2").as_deref(), Some("another"));
}

/// Llega un aviso cuando la persona ya salió, y la pantalla, que ya no puede
/// leer el borrador, escribe uno vacío a su nombre.
///
/// Rotura que atrapa: que ese vacío tape lo que no mandó.
#[tokio::test]
async fn an_empty_write_from_someone_gone_erases_nothing() {
    let core = Core::new(Config::new("http://127.0.0.1:9"), Arc::new(MemoryStorage::default()), Arc::new(Quiet)).unwrap();
    sign_in(&core, "ana");
    core.keep_comment_draft("ana", "t1", "between us", true);

    sign_in(&core, "bob");
    core.keep_comment_draft("ana", "t1", "", true);
    sign_in(&core, "ana");
    assert_eq!(core.comment_draft("t1").unwrap().text, "between us");
    // Estando dentro, vaciar la caja sí es vaciarla.
    core.keep_comment_draft("ana", "t1", "", true);
    assert_eq!(core.comment_draft("t1").unwrap().text, "");
}

/// Roturas que atrapa: un borrador interno que vuelve público; «interno»
/// olvidado por no haber texto todavía; uno sin visibilidad conocida leído
/// como público.
#[tokio::test]
async fn a_draft_keeps_who_will_read_it() {
    let core = Core::new(Config::new("http://127.0.0.1:9"), Arc::new(MemoryStorage::default()), Arc::new(Quiet)).unwrap();
    sign_in(&core, "ana");

    core.keep_comment_draft("ana", "t1", "between us", true);
    assert!(core.comment_draft("t1").unwrap().internal);
    core.keep_comment_draft("ana", "t1", "", true);
    assert!(core.comment_draft("t1").unwrap().internal);
    core.keep_comment_draft("ana", "t1", "", false);
    assert_eq!(core.comment_draft("t1"), None);

    let unknown: CommentDraft = serde_json::from_value(json!({ "text": "from somewhere" })).unwrap();
    assert!(unknown.internal && !unknown.sending);
}

fn client_task(id: &str) -> Value {
    json!({
        "task": {
            "id": id, "createdAt": "2026-11-14T20:00:00Z", "updatedAt": "2026-11-14T20:00:00Z",
            "listId": "l1", "projectId": "p1", "seq": 12, "title": "Tarea", "status": "pending",
            "priority": "medium", "visibility": "public",
        },
        "listName": "tasks", "spaceName": "Espacio",
        "status": { "id": "s1", "listId": "l1", "name": "Open", "kind": "open", "status": "pending" },
        "tags": null, "assignees": null, "comments": null, "attachments": null,
        "subtasks": null, "blockedBy": null, "decisions": null,
    })
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data }))
}

/// Lo que se ve del borrador de `t1` en cada aviso: lo que leería una pantalla.
#[derive(Default)]
struct Watcher {
    core: OnceLock<Core>,
    seen: Mutex<Vec<Option<CommentDraft>>>,
}

impl Listener for Watcher {
    fn session_changed(&self, _session: Option<Session>) {}
    fn task_changed(&self, _state: TaskState) {
        if let Some(core) = self.core.get() {
            self.seen.lock().unwrap().push(core.comment_draft("t1"));
        }
    }
}

async fn open_client_task() -> (MockServer, Core, Arc<Watcher>) {
    let server = MockServer::start().await;
    let watcher = Arc::new(Watcher::default());
    let core = Core::new(Config::new(front(&server.uri())), Arc::new(MemoryStorage::default()), watcher.clone()).unwrap();
    let _ = watcher.core.set(core.clone());
    sign_in(&core, "ana");
    for id in ["t1", "t2"] {
        Mock::given(method("GET")).and(path(format!("/api/v1/tasks/{id}"))).respond_with(ok(client_task(id))).mount(&server).await;
    }
    core.tasks().open("t1").await;
    (server, core, watcher)
}

async fn posted(server: &MockServer) -> Vec<Value> {
    let requests = server.received_requests().await.unwrap_or_default();
    requests.iter().filter(|r| r.method.as_str() == "POST" && r.url.path().ends_with("/comments")).map(|r| r.body_json().unwrap()).collect()
}

/// Quien envía se va a otra tarea antes de que el servidor conteste, y vuelve.
///
/// Roturas que atrapa: mandar público lo interno; dejar en la caja lo que ya
/// se publicó; mandarlo dos veces con un segundo toque; no avisar de que la
/// caja se vació.
#[tokio::test]
async fn what_was_sent_is_forgotten_even_if_nobody_waits_for_it() {
    let (server, core, watcher) = open_client_task().await;
    let gate = Gate::default();
    Mock::given(method("POST")).and(path("/api/v1/tasks/t1/comments")).respond_with(gate.hold(ok(client_task("t1")))).mount(&server).await;
    core.keep_comment_draft("ana", "t1", "between us", true);

    let sending = core.clone();
    let send = tokio::spawn(async move { sending.send_comment_draft("t1").await });
    until("the server has it", || gate.held() == 1).await;
    assert!(core.comment_draft("t1").unwrap().sending);
    core.send_comment_draft("t1").await.unwrap();
    core.tasks().open("t2").await;

    gate.open();
    send.await.unwrap().unwrap();
    let empty = Some(CommentDraft { text: String::new(), internal: true, sending: false, uploading: vec![], failed: false });
    assert_eq!(core.comment_draft("t1"), empty);
    assert_eq!(watcher.seen.lock().unwrap().last(), Some(&empty));
    assert_eq!(posted(&server).await, [json!({ "body": "between us", "visibility": "internal" })]);
}

/// Roturas que atrapa: perder el texto o su visibilidad cuando el servidor
/// dice que no; dejarlo «mandando» para siempre; olvidar lo que se siguió
/// escribiendo mientras iba; mandar a otra tarea la abierta.
#[tokio::test]
async fn what_was_not_published_stays_as_it_was() {
    let (server, core, _watcher) = open_client_task().await;
    let gate = Gate::default();
    Mock::given(method("POST")).and(path("/api/v1/tasks/t1/comments")).respond_with(ResponseTemplate::new(500)).up_to_n_times(1).mount(&server).await;
    Mock::given(method("POST")).and(path("/api/v1/tasks/t1/comments")).respond_with(gate.hold(ok(client_task("t1")))).mount(&server).await;
    core.keep_comment_draft("ana", "t1", "between us", true);

    assert!(core.send_comment_draft("t1").await.is_err());
    assert_eq!(core.comment_draft("t1"), Some(CommentDraft { text: "between us".into(), internal: true, sending: false, uploading: vec![], failed: true }));
    assert!(core.send_comment_draft("t2").await.is_err());

    let sending = core.clone();
    let send = tokio::spawn(async move { sending.send_comment_draft("t1").await });
    until("the server has it", || gate.held() == 1).await;
    assert!(core.unsent_comments().is_empty(), "retrying, it has not failed yet");
    core.keep_comment_draft("ana", "t1", "between us, and one more", true);
    gate.open();
    send.await.unwrap().unwrap();
    assert_eq!(core.comment_draft("t1"), Some(CommentDraft { text: "between us, and one more".into(), internal: true, sending: false, uploading: vec![], failed: false }));
}

/// Quien adjunta se va a otra tarea mientras sube.
///
/// Roturas que atrapa: perder la cita; ponerla en el borrador de otra tarea;
/// pisar lo ya escrito o su visibilidad.
#[tokio::test]
async fn a_file_is_cited_in_the_draft_it_was_attached_to() {
    let (server, core, _watcher) = open_client_task().await;
    let gate = Gate::default();
    let file = json!({ "id": "a1", "fileName": "plan.pdf", "url": "/api/v1/tasks/t1/attachments/a1/raw", "size": 3, "createdAt": "2026-11-14T20:00:00Z" });
    Mock::given(method("POST")).and(path("/api/v1/tasks/t1/attachments")).respond_with(gate.hold(ok(file))).mount(&server).await;
    core.keep_comment_draft("ana", "t1", "see this", true);

    let sending = core.clone();
    let upload = tokio::spawn(async move { sending.attach_to_comment("t1", "plan.pdf", vec![1, 2, 3], false).await });
    until("the server has it", || gate.held() == 1).await;
    core.tasks().open("t2").await;
    gate.open();
    upload.await.unwrap().unwrap();

    let draft = core.comment_draft("t1").unwrap();
    assert!(draft.text.starts_with("see this\n[plan.pdf]("), "{}", draft.text);
    assert!(draft.internal);
    assert_eq!(core.comment_draft("t2"), None);
}

/// Quien envía se va y el servidor dice que no.
///
/// Roturas que atrapa: no apuntar el fallo; perderlo al seguir escribiendo;
/// no listarlo fuera de la tarea; listarlo a otra persona; dejarlo marcado
/// mientras se reintenta o después de vaciar la caja; no avisar.
#[tokio::test]
async fn what_did_not_arrive_is_said_to_whoever_wrote_it() {
    let (server, core, watcher) = open_client_task().await;
    let gate = Gate::default();
    Mock::given(method("POST")).and(path("/api/v1/tasks/t1/comments")).respond_with(ResponseTemplate::new(500)).up_to_n_times(1).mount(&server).await;
    Mock::given(method("POST")).and(path("/api/v1/tasks/t1/comments")).respond_with(gate.hold(ok(client_task("t1")))).mount(&server).await;
    core.keep_comment_draft("ana", "t1", "hello", false);

    assert!(core.send_comment_draft("t1").await.is_err());
    assert_eq!(core.unsent_comments(), ["t1"]);
    assert!(watcher.seen.lock().unwrap().last().unwrap().as_ref().unwrap().failed);
    core.keep_comment_draft("ana", "t1", "hello again", false);
    assert!(core.comment_draft("t1").unwrap().failed);
    core.tasks().open("t2").await;
    assert_eq!(core.unsent_comments(), ["t1"]);
    sign_in(&core, "bob");
    assert!(core.unsent_comments().is_empty());

    sign_in(&core, "ana");
    // Vaciada, la caja que se queda (por interna) ya no dice que falló.
    core.keep_comment_draft("ana", "t1", "", true);
    assert!(!core.comment_draft("t1").unwrap().failed);
    assert!(core.unsent_comments().is_empty());

    core.keep_comment_draft("ana", "t1", "hello", false);
    core.tasks().open("t1").await;
    let sending = core.clone();
    let send = tokio::spawn(async move { sending.send_comment_draft("t1").await });
    until("the server has it", || gate.held() == 1).await;
    assert!(core.unsent_comments().is_empty());
    gate.open();
    send.await.unwrap().unwrap();
    assert!(core.unsent_comments().is_empty());
}

/// Roturas que atrapa: mandar con un fichero a medio subir; adjuntar a un
/// comentario que ya va de camino; olvidar la caja mientras sube; quedarse
/// «subiendo» si la subida falla.
#[tokio::test]
async fn a_comment_and_its_file_do_not_cross() {
    let (server, core, _watcher) = open_client_task().await;
    let upload_gate = Gate::default();
    let file = json!({ "id": "a1", "fileName": "plan.pdf", "url": "/api/v1/tasks/t1/attachments/a1/raw", "size": 3, "createdAt": "2026-11-14T20:00:00Z" });
    Mock::given(method("POST")).and(path("/api/v1/tasks/t1/attachments")).respond_with(upload_gate.hold(ok(file))).mount(&server).await;
    let gate = Gate::default();
    Mock::given(method("POST")).and(path("/api/v1/tasks/t1/comments")).respond_with(gate.hold(ok(client_task("t1")))).mount(&server).await;
    core.keep_comment_draft("ana", "t1", "hello client", false);

    let other = core.clone();
    let upload = tokio::spawn(async move { other.attach_to_comment("t1", "plan.pdf", vec![1, 2, 3], false).await });
    until("the upload is held", || upload_gate.held() == 1).await;
    assert_eq!(core.comment_draft("t1").unwrap().uploading, ["plan.pdf"]);
    core.keep_comment_draft("ana", "t1", "", false);
    assert_eq!(core.comment_draft("t1").unwrap().uploading, ["plan.pdf"]);
    core.keep_comment_draft("ana", "t1", "hello client", false);
    assert!(core.send_comment_draft("t1").await.is_err());
    assert!(posted(&server).await.is_empty());
    assert!(!core.comment_draft("t1").unwrap().failed);
    upload_gate.open();
    upload.await.unwrap().unwrap();

    let sending = core.clone();
    let send = tokio::spawn(async move { sending.send_comment_draft("t1").await });
    until("the server has it", || gate.held() == 1).await;
    assert!(core.attach_to_comment("t1", "late.pdf", vec![1], false).await.is_err());
    gate.open();
    send.await.unwrap().unwrap();
    assert_eq!(core.comment_draft("t1"), None);

    Mock::given(method("POST")).and(path("/api/v1/tasks/t1/attachments")).respond_with(ResponseTemplate::new(500)).with_priority(1).mount(&server).await;
    assert!(core.attach_to_comment("t1", "broken.pdf", vec![1], false).await.is_err());
    assert_eq!(core.comment_draft("t1"), None);
}

/// Lo pidió interno y el detalle no está: sin decirlo, el servidor lo publica.
///
/// Rotura que atrapa: mandar «internal» sólo cuando se sabe que el cliente lee.
#[tokio::test]
async fn internal_is_said_even_without_the_detail() {
    let server = MockServer::start().await;
    let core = Core::new(Config::new(front(&server.uri())), Arc::new(MemoryStorage::default()), Arc::new(Quiet)).unwrap();
    sign_in(&core, "ana");
    Mock::given(method("POST")).and(path("/api/v1/tasks/t1/comments")).respond_with(ok(client_task("t1"))).mount(&server).await;
    core.tasks().open("t1").await;
    assert!(core.tasks().state().detail.is_none());

    core.tasks().say("between us", true).await.unwrap();
    assert_eq!(posted(&server).await, [json!({ "body": "between us", "visibility": "internal" })]);
}
