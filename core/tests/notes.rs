//! Notas contra un servidor de mentira que guarda como el de verdad: cada
//! texto tiene su versión (`bodyHash`) y un guardado que no trae la vigente
//! no se aplica: queda como una hija «en conflicto»
//! (`service.NoteService.Update`). Cada prueba dice la rotura que atrapa,
//! comprobada rompiendo el código (`/mutar`).

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{Config, Core, Locale, NoListener, NoteAsk, NoteLeave, Storage};
use serde_json::{json, Value};
use wiremock::matchers::path_regex;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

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

#[derive(Clone)]
struct Stored {
    id: String,
    parent: Option<String>,
    position: i64,
    title: String,
    body: String,
    version: u32,
    favorite: bool,
}

impl Stored {
    fn hash(&self) -> String {
        format!("h{}", self.version)
    }

    fn note(&self) -> Value {
        json!({ "id": self.id, "parentId": self.parent, "title": self.title, "body": self.body, "favorite": self.favorite, "bodyHash": if self.version == 0 { Value::Null } else { json!(self.hash()) } })
    }
}

#[derive(Default)]
struct World {
    notes: Vec<Stored>,
    trashed: Vec<String>,
    failing: Option<(u16, &'static str)>,
    /// Con esto, la lectura de esa nota no contesta hasta que se abre.
    gate_read: Option<(String, Gate)>,
    /// Con esto, un guardado no contesta hasta que se abre.
    gate_write: Option<Gate>,
    /// Con esto, la búsqueda de ese texto no contesta hasta que se abre.
    gate_search: Option<(String, Gate)>,
    /// Con esto, la lectura del árbol no contesta hasta que se abre.
    gate_tree: Option<Gate>,
    /// Con esto, buscar y leer la papelera fallan con ese estado.
    failing_get: Option<(u16, &'static str)>,
    /// Con esto, un guardado que sólo lleva el título falla.
    fail_title_only: bool,
    next: u32,
}

impl World {
    fn add(&mut self, id: &str, parent: Option<&str>, position: i64, title: &str, body: &str) {
        self.notes.push(Stored { id: id.into(), parent: parent.map(str::to_string), position, title: title.into(), body: body.into(), version: 1, favorite: false });
    }

    fn someone_saves(&mut self, id: &str, body: &str) {
        let stored = self.notes.iter_mut().find(|stored| stored.id == id).unwrap();
        stored.body = body.into();
        stored.version += 1;
    }
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

fn refused(status: u16, code: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "success": false, "error": code, "message": code }))
}

fn answer(world: &Mutex<World>, request: &Request) -> ResponseTemplate {
    let mut world = world.lock().unwrap();
    let route = request.url.path().trim_start_matches("/api/v1/notes").to_string();
    let parts: Vec<&str> = route.split('/').filter(|part| !part.is_empty()).collect();
    let sent: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
    let verb = request.method.as_str();
    if verb != "GET" {
        if let Some((status, code)) = world.failing {
            return refused(status, code);
        }
    }
    if verb == "GET" && matches!(parts.as_slice(), ["search"] | ["trash"]) {
        if let Some((status, code)) = world.failing_get {
            return refused(status, code);
        }
    }
    match (verb, parts.as_slice()) {
        ("GET", []) => {
            let live: Vec<Value> = world
                .notes
                .iter()
                .filter(|stored| !world.trashed.contains(&stored.id))
                .map(|stored| json!({ "id": stored.id, "parentId": stored.parent, "position": stored.position, "title": stored.title, "hasBody": !stored.body.is_empty(), "favorite": stored.favorite }))
                .collect();
            let reply = ok(Value::Array(live));
            match &world.gate_tree {
                Some(gate) => gate.hold(reply),
                None => reply,
            }
        }
        ("GET", ["search"]) => {
            let wanted = request.url.query_pairs().find(|(key, _)| key == "q").map(|(_, value)| value.to_lowercase()).unwrap_or_default();
            let found: Vec<Value> = world
                .notes
                .iter()
                .filter(|stored| stored.title.to_lowercase().contains(&wanted) || stored.body.to_lowercase().contains(&wanted))
                .map(|stored| json!({ "id": stored.id, "title": stored.title, "excerpt": stored.body }))
                .collect();
            let reply = ok(Value::Array(found));
            match &world.gate_search {
                Some((gated, gate)) if *gated == wanted => gate.hold(reply),
                _ => reply,
            }
        }
        ("GET", ["trash"]) => {
            let items: Vec<Value> = world
                .trashed
                .iter()
                .map(|id| {
                    let stored = world.notes.iter().find(|stored| &stored.id == id).unwrap();
                    json!({ "id": id, "title": stored.title, "deletedAt": "2026-11-25T10:00:00Z", "subpages": 0 })
                })
                .collect();
            ok(Value::Array(items))
        }
        ("GET", [id]) => match world.notes.iter().find(|stored| &stored.id == id) {
            Some(stored) => {
                let reply = ok(json!({ "note": stored.note(), "attachments": null, "backlinks": null }));
                match &world.gate_read {
                    Some((gated, gate)) if gated == id => gate.hold(reply),
                    _ => reply,
                }
            }
            None => refused(404, "not-found"),
        },
        ("POST", []) => {
            world.next += 1;
            let id = format!("n{}", world.next);
            let (parent, title) = (sent["parentId"].as_str().map(str::to_string), sent["title"].as_str().unwrap_or_default().to_string());
            world.add(&id, parent.as_deref(), 99, &title, "");
            ok(world.notes.last().unwrap().note())
        }
        ("PATCH", [id]) => {
            let Some(at) = world.notes.iter().position(|stored| &stored.id == id) else { return refused(404, "not-found") };
            if world.fail_title_only && sent.get("body").is_none() && sent.get("title").is_some() {
                return refused(500, "internal");
            }
            // Una nota sin texto guardado todavía (versión 0) no tiene con qué chocar.
            let late = sent.get("body").is_some() && world.notes[at].version != 0 && sent.get("baseHash").and_then(Value::as_str) != Some(world.notes[at].hash().as_str());
            if late {
                // Como el servidor de verdad: la nota se queda, lo escrito cuelga como hija.
                world.next += 1;
                let child = format!("n{}", world.next);
                let body = sent["body"].as_str().unwrap_or_default().to_string();
                world.add(&child, Some(id), 99, "(conflicting edit)", &body);
                let reply = ok(json!({ "note": world.notes[at].note(), "conflict": { "id": child, "title": "(conflicting edit)" } }));
                return match &world.gate_write {
                    Some(gate) => gate.hold(reply),
                    None => reply,
                };
            }
            let stored = &mut world.notes[at];
            if let Some(title) = sent.get("title").and_then(Value::as_str) {
                stored.title = title.into();
            }
            if let Some(favorite) = sent.get("favorite").and_then(Value::as_bool) {
                stored.favorite = favorite;
            }
            if let Some(body) = sent.get("body").and_then(Value::as_str) {
                stored.body = body.into();
                stored.version += 1;
            }
            let reply = ok(json!({ "note": stored.note() }));
            match &world.gate_write {
                Some(gate) => gate.hold(reply),
                None => reply,
            }
        }
        ("DELETE", ["trash"]) => {
            let gone = std::mem::take(&mut world.trashed);
            world.notes.retain(|stored| !gone.contains(&stored.id));
            ok(json!({ "deleted": gone.len() }))
        }
        ("DELETE", [id]) => {
            let mut doomed = vec![id.to_string()];
            let mut next = 0;
            while next < doomed.len() {
                let parent = doomed[next].clone();
                doomed.extend(world.notes.iter().filter(|stored| stored.parent.as_deref() == Some(parent.as_str())).map(|stored| stored.id.clone()));
                next += 1;
            }
            world.trashed.extend(doomed.clone());
            ok(json!({ "deleted": doomed.len() }))
        }
        ("PUT", ["tree"]) => {
            for placed in sent.as_array().cloned().unwrap_or_default() {
                let stored = world.notes.iter_mut().find(|stored| Some(stored.id.as_str()) == placed["id"].as_str()).unwrap();
                stored.position = placed["position"].as_i64().unwrap();
                stored.parent = placed["parentId"].as_str().map(str::to_string);
            }
            ok(json!({}))
        }
        ("DELETE", ["trash", id]) => {
            world.trashed.retain(|trashed| trashed != id);
            world.notes.retain(|stored| &stored.id != id);
            ok(json!({ "deleted": 1 }))
        }
        ("POST", ["trash", id, "restore"]) => {
            world.trashed.retain(|trashed| trashed != id);
            ok(json!({ "restored": 1 }))
        }
        _ => refused(404, "not-found"),
    }
}

struct Rig {
    /// Con esto, el siguiente guardado se aplica y su respuesta no llega.
    lose: Arc<std::sync::atomic::AtomicBool>,
    server: MockServer,
    core: Core,
    world: Arc<Mutex<World>>,
    storage: Arc<MemoryStorage>,
}

impl Rig {
    async fn writes(&self) -> Vec<(String, String, Value)> {
        self.server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| request.method.as_str() != "GET")
            .map(|request| (request.method.to_string(), request.url.path().to_string(), serde_json::from_slice(&request.body).unwrap_or(Value::Null)))
            .collect()
    }

    fn edit(&self) -> cac_core::NoteEdit {
        self.core.notes().state().edit.expect("no se está escribiendo nada")
    }

    /// Abre la nota, empieza a escribir y deja esto en la caja.
    async fn write(&self, id: &str, body: &str) {
        self.core.notes().open(id).await;
        assert!(self.core.notes().start_edit(), "no dejó empezar a escribir");
        self.core.notes().draft_body(body);
    }
}

/// Ana dentro y Notas delante: `a` (con `b` dentro y `c` dentro de `b`), `d`
/// y `e`, todas con algo escrito.
async fn rig() -> Rig {
    rig_waiting(Config::new("").request_timeout).await
}

async fn rig_waiting(timeout: std::time::Duration) -> Rig {
    let server = MockServer::start().await;
    let mut world = World::default();
    world.add("a", None, 1, "Alfa", "Primera.");
    world.add("b", Some("a"), 1, "Beta", "Segunda.");
    world.add("c", Some("b"), 1, "Gamma", "");
    world.add("d", None, 2, "Delta", "Cuarta.");
    world.add("e", None, 3, "Épsilon", "Quinta.");
    let world = Arc::new(Mutex::new(world));
    let seen = world.clone();
    let lose = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let losing = lose.clone();
    Mock::given(path_regex("^/api/v1/notes(/|$)"))
        .respond_with(move |request: &Request| {
            let reply = answer(&seen, request);
            if request.method.as_str() != "GET" && losing.swap(false, std::sync::atomic::Ordering::SeqCst) {
                return reply.set_delay(std::time::Duration::from_secs(30));
            }
            reply
        })
        .mount(&server)
        .await;
    let storage = Arc::new(MemoryStorage::default());
    let mut config = Config::new(front(&server.uri()));
    config.request_timeout = timeout;
    let core = Core::new(config, storage.clone(), Arc::new(NoListener)).unwrap();
    let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana" })).unwrap();
    core.sign_in(ana, "access".into(), "refresh".into()).unwrap();
    core.notes().enter().await;
    Rig { lose, server, core, world, storage }
}

/// Entrar en Notas trae el árbol; abrir una trae su texto, y las listas que
/// Go escribe `null` no la rompen.
///
/// Roturas que atrapa: no pedir el árbol al entrar; leer mal el sobre de una
/// nota (sin `attachments` ni `backlinks`); dejar delante lo que se leía
/// antes mientras llega la otra.
#[tokio::test]
async fn entering_brings_the_tree_and_opening_reads_the_note() {
    let rig = rig().await;
    let state = rig.core.notes().state();
    assert!(state.on_screen && state.tree_loaded);
    assert_eq!(state.tree.len(), 5);
    assert_eq!(cac_core::note_rows(&state).iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), ["Alfa", "Beta", "Gamma", "Delta", "Épsilon"]);

    rig.core.notes().open("d").await;
    let state = rig.core.notes().state();
    assert_eq!(state.open_id.as_deref(), Some("d"));
    assert_eq!(state.detail.as_ref().map(|detail| detail.note.body.as_str()), Some("Cuarta."));
    assert!(state.detail.unwrap().backlinks.is_empty());
}

/// Una lectura que llega tarde no pisa a la nota que se abrió después.
///
/// Rotura que atrapa: poner en pantalla la respuesta de la nota anterior
/// (se leería «Alfa» bajo la que se abrió).
#[tokio::test]
async fn a_late_read_does_not_cover_the_note_opened_after_it() {
    let rig = rig().await;
    let gate = Gate::default();
    rig.core.notes().open("e").await;
    rig.world.lock().unwrap().gate_read = Some(("a".into(), gate.clone()));
    let slow = tokio::spawn({
        let core = rig.core.clone();
        async move { core.notes().open("a").await }
    });
    until("la lectura de `a` salió", || gate.held() == 1).await;
    assert!(rig.core.notes().state().detail.is_none(), "mientras llega `a` no se enseña `e` bajo su nombre");
    rig.core.notes().open("d").await;
    gate.open();
    slow.await.unwrap();
    let state = rig.core.notes().state();
    assert_eq!(state.open_id.as_deref(), Some("d"));
    assert_eq!(state.detail.map(|detail| detail.note.id), Some("d".to_string()));
}

/// Guardar manda sólo lo que cambió, con la versión de la que salió; el
/// siguiente guardado sale de la nueva; renombrar no manda el texto.
///
/// Roturas que atrapa: guardar sin `baseHash` (un servidor permisivo
/// pisaría a quien escribió en medio); mandar el hash de antes en el segundo
/// guardado (chocaría con uno mismo); mandar el texto al renombrar (chocaría
/// con quien lo escribe); dejar el editor abierto o la nota con el texto
/// viejo tras guardar.
#[tokio::test]
async fn saving_sends_only_what_changed_and_the_version_it_came_from() {
    let rig = rig().await;
    rig.write("d", "Cuarta, corregida.").await;
    assert!(rig.writes().await.is_empty(), "escribir no guarda: se guarda con su botón");
    rig.core.notes().save("Sin título").await;
    assert_eq!(rig.writes().await, [("PATCH".to_string(), "/api/v1/notes/d".to_string(), json!({ "body": "Cuarta, corregida.", "baseHash": "h1" }))]);
    let state = rig.core.notes().state();
    assert!(state.edit.is_none());
    assert_eq!(state.detail.unwrap().note.body, "Cuarta, corregida.");

    rig.write("d", "Otra vez.").await;
    rig.core.notes().save("Sin título").await;
    assert_eq!(rig.writes().await[1].2["baseHash"], "h2");

    assert!(rig.core.notes().start_edit());
    rig.core.notes().draft_title("  Delta nueva ");
    rig.core.notes().save("Sin título").await;
    assert_eq!(rig.writes().await[2].2, json!({ "title": "Delta nueva" }));
    assert_eq!(rig.core.notes().state().tree.iter().find(|item| item.id == "d").unwrap().title, "Delta nueva", "el árbol se pone al día");
}

/// Lo que se escribe mientras un guardado viaja no se pierde, y el siguiente
/// guardado sale de la versión que dejó el primero.
///
/// Roturas que atrapa: cerrar el editor al volver el guardado (se tiraría lo
/// escrito entretanto); no avanzar la versión de la que sale lo siguiente
/// (el segundo guardado chocaría con el primero y lo escrito acabaría en una
/// copia «en conflicto»).
#[tokio::test]
async fn what_is_typed_while_saving_stays_and_saves_from_the_new_version() {
    let rig = rig().await;
    let gate = Gate::default();
    rig.world.lock().unwrap().gate_write = Some(gate.clone());
    rig.write("d", "Uno.").await;
    let saving = tokio::spawn({
        let core = rig.core.clone();
        async move { core.notes().save("Sin título").await }
    });
    until("el guardado salió", || gate.held() == 1).await;
    rig.core.notes().draft_body("Uno. Y dos.");
    gate.open();
    saving.await.unwrap();
    let edit = rig.edit();
    assert_eq!((edit.body.as_str(), edit.base_body.as_str(), edit.base_hash.as_deref()), ("Uno. Y dos.", "Uno.", Some("h2")));

    rig.core.notes().save("Sin título").await;
    assert!(rig.core.notes().state().conflict.is_none(), "el segundo guardado chocó con el primero");
    assert_eq!(rig.writes().await[1].2, json!({ "body": "Uno. Y dos.", "baseHash": "h2" }));
    assert!(rig.core.notes().state().edit.is_none());
}

/// Si otro guardó en medio, lo escrito no se pierde: queda como hija y se
/// dice.
///
/// Roturas que atrapa: tratarlo como un fallo y dejar el editor abierto
/// con un texto que ya está guardado en otra parte; no decir dónde quedó lo
/// escrito; no traer al árbol la hija nueva.
#[tokio::test]
async fn a_save_that_lost_the_race_says_where_the_text_went() {
    let rig = rig().await;
    rig.write("d", "Lo mío.").await;
    rig.world.lock().unwrap().someone_saves("d", "Lo suyo.");
    rig.core.notes().save("Sin título").await;
    let state = rig.core.notes().state();
    assert_eq!(state.conflict.as_ref().map(|conflict| conflict.title.as_str()), Some("(conflicting edit)"));
    assert!(state.edit.is_none());
    assert_eq!(state.detail.unwrap().note.body, "Lo suyo.", "se lee lo que hay guardado");
    assert!(state.tree.iter().any(|item| item.parent_id.as_deref() == Some("d")), "la copia cuelga de la nota");
    rig.core.notes().dismiss_conflict();
    assert!(rig.core.notes().state().conflict.is_none());
}

/// Un guardado que falla deja el texto donde estaba, con su motivo.
///
/// Roturas que atrapa: cerrar el editor al fallar (se perdería lo escrito);
/// no decir por qué.
#[tokio::test]
async fn a_failed_save_keeps_the_text_and_says_why() {
    let rig = rig().await;
    rig.write("d", "Algo nuevo.").await;
    rig.world.lock().unwrap().failing = Some((500, "internal"));
    rig.core.notes().save("Sin título").await;
    let edit = rig.edit();
    assert_eq!(edit.body, "Algo nuevo.");
    assert!(!edit.saving && edit.is_dirty());
    assert!(edit.error_phrase(Locale::Es).is_some());
}

/// Con texto sin guardar no se cambia de nota ni se cierra: se pregunta, y
/// sólo un sí lo hace; con el editor limpio no se pregunta nada.
///
/// Roturas que atrapa: perder lo escrito al abrir otra nota, al cancelar o
/// al crear otra; preguntar a quien abrió el editor y no tocó nada; que un
/// no cambie de nota igual; no abrir la nota a la que se iba tras el sí.
#[tokio::test]
async fn leaving_unsaved_text_asks_and_only_a_yes_goes() {
    let rig = rig().await;
    rig.core.notes().open("d").await;
    assert!(rig.core.notes().start_edit());
    rig.core.notes().open("e").await;
    let state = rig.core.notes().state();
    assert_eq!(state.open_id.as_deref(), Some("e"), "limpio no pregunta");
    assert!(state.edit.is_none());

    rig.write("d", "Sin guardar.").await;
    rig.core.notes().open("a").await;
    let state = rig.core.notes().state();
    assert_eq!(state.asking, Some(NoteAsk::Leave { to: NoteLeave::Open { id: "a".into() } }));
    assert_eq!(state.open_id.as_deref(), Some("d"));
    assert!(rig.core.unsaved_notes());

    rig.core.notes().answer(false).await;
    assert_eq!(rig.core.notes().state().open_id.as_deref(), Some("d"));
    assert_eq!(rig.edit().body, "Sin guardar.");

    rig.core.notes().open("a").await;
    rig.core.notes().answer(true).await;
    let state = rig.core.notes().state();
    assert_eq!((state.open_id.as_deref(), state.edit.is_none()), (Some("a"), true));
    assert!(!rig.core.unsaved_notes());

    // «Cancelar» y «Nueva» se rigen por lo mismo.
    assert!(rig.core.notes().start_edit());
    rig.core.notes().cancel_edit();
    assert!(rig.core.notes().state().edit.is_none(), "limpio, cancelar cierra sin preguntar");
    rig.write("a", "Otro texto.").await;
    rig.core.notes().cancel_edit();
    assert_eq!(rig.core.notes().state().asking, Some(NoteAsk::Leave { to: NoteLeave::Cancel }));
    rig.core.notes().answer(false).await;
    assert_eq!(rig.edit().body, "Otro texto.");
    rig.core.notes().create(None, "Sin título").await;
    assert_eq!(rig.core.notes().state().asking, Some(NoteAsk::Leave { to: NoteLeave::Create { parent_id: None, title: "Sin título".into() } }));
    assert!(rig.writes().await.is_empty(), "creó sin preguntar");
    rig.core.notes().answer(true).await;
    assert_eq!(rig.writes().await.len(), 1);
    assert_eq!(rig.core.notes().state().open_id.as_deref(), Some("n1"));
}

/// Salir de la pantalla no pierde lo escrito, y cerrar la sesión pregunta.
///
/// Roturas que atrapa: tirar el borrador al salir de Notas (se perdería sin
/// preguntar); salir de la sesión sin preguntar con texto pendiente.
#[tokio::test]
async fn leaving_the_screen_keeps_the_draft_and_logging_out_asks() {
    let rig = rig().await;
    rig.write("d", "Pendiente.").await;
    rig.core.notes().leave();
    assert!(!rig.core.notes().state().on_screen);
    assert_eq!(rig.edit().body, "Pendiente.");
    assert!(rig.core.unsaved_notes());

    rig.core.logout().await;
    assert!(rig.core.session().is_some(), "no salió");
    assert_eq!(rig.core.notes().state().asking, Some(NoteAsk::Leave { to: NoteLeave::LogOut }));
    assert!(rig.core.notes().state().on_screen, "la pregunta se pinta en Notas: hay que llevar a ella");
    rig.core.notes().answer(true).await;
    assert!(rig.core.session().is_none());
    assert_eq!(rig.core.notes().state(), Default::default(), "las notas de una persona no son de la siguiente");
}

/// Una nota nueva se crea en el servidor, se abre y queda lista para
/// titularla; una colgada de otra lleva su madre.
///
/// Roturas que atrapa: no mandar la madre (la subpágina nacería en la raíz);
/// no abrirla; abrirla sin editor (habría que pulsar «Editar» antes de
/// titular).
#[tokio::test]
async fn a_new_note_is_created_opened_and_ready_for_its_title() {
    let rig = rig().await;
    rig.core.notes().create(Some("d"), "Sin título").await;
    assert_eq!(rig.writes().await, [("POST".to_string(), "/api/v1/notes/".to_string(), json!({ "title": "Sin título", "parentId": "d" }))]);
    let state = rig.core.notes().state();
    assert_eq!(state.open_id.as_deref(), Some("n1"));
    let edit = state.edit.unwrap();
    assert!(edit.focus_title && !edit.is_dirty());
    assert!(state.tree.iter().any(|item| item.id == "n1" && item.parent_id.as_deref() == Some("d")));
}

/// Borrar pregunta diciendo cuántas páginas se van con ella, y mandarla a la
/// papelera cierra la nota si era la abierta o colgaba de ella.
///
/// Roturas que atrapa: borrar sin preguntar; contar mal lo que cuelga; dejar
/// a la vista una nota que ya no está; un no que borra igual.
#[tokio::test]
async fn deleting_asks_first_and_closes_what_went_with_it() {
    let rig = rig().await;
    rig.core.notes().open("b").await;
    rig.core.notes().ask_delete("a");
    let question = rig.core.notes().state().question(Locale::Es).unwrap();
    assert!(question.title.contains("Alfa"));
    assert!(question.body.contains('2'), "dos subpáginas: {}", question.body);

    rig.core.notes().answer(false).await;
    assert!(rig.writes().await.is_empty());

    rig.core.notes().ask_delete("a");
    rig.core.notes().answer(true).await;
    assert_eq!(rig.writes().await, [("DELETE".to_string(), "/api/v1/notes/a".to_string(), Value::Null)]);
    let state = rig.core.notes().state();
    assert_eq!(state.open_id, None, "la abierta colgaba de la borrada");
    assert!(state.detail.is_none());
    assert_eq!(state.tree.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["d", "e"]);
}

/// La estrella se ve en el acto y se deshace si el servidor dice que no;
/// subir una nota renumera a sus hermanas.
///
/// Roturas que atrapa: esperar al servidor para pintarla; dejarla puesta
/// cuando falló; mandar sólo dos posiciones al mover.
#[tokio::test]
async fn favorites_and_order_change_at_once_and_revert_on_failure() {
    let rig = rig().await;
    // Con el guardado retenido, ya se ve.
    let gate = Gate::default();
    rig.world.lock().unwrap().gate_write = Some(gate.clone());
    let starring = tokio::spawn({
        let core = rig.core.clone();
        async move { core.notes().toggle_favorite("d").await }
    });
    until("la estrella salió", || gate.held() == 1).await;
    assert!(rig.core.notes().state().tree.iter().find(|item| item.id == "d").unwrap().favorite, "esperó al servidor para pintarla");
    gate.open();
    starring.await.unwrap();
    rig.world.lock().unwrap().gate_write = None;
    assert!(rig.core.notes().state().tree.iter().find(|item| item.id == "d").unwrap().favorite);
    assert_eq!(rig.writes().await[0], ("PATCH".to_string(), "/api/v1/notes/d".to_string(), json!({ "favorite": true })));

    rig.world.lock().unwrap().failing = Some((500, "internal"));
    rig.core.notes().toggle_favorite("d").await;
    assert!(rig.core.notes().state().tree.iter().find(|item| item.id == "d").unwrap().favorite, "el no del servidor la deja como estaba");
    assert_eq!(rig.core.notes().state().problem.map(|problem| problem.fallback_key), Some("work:notes.errSaveNote".to_string()));
    rig.core.notes().dismiss_problem();
    rig.world.lock().unwrap().failing = None;

    rig.core.notes().move_by_one("e", true).await;
    let (verb, route, sent) = rig.writes().await.pop().unwrap();
    assert_eq!((verb.as_str(), route.as_str()), ("PUT", "/api/v1/notes/tree"));
    assert_eq!(sent, json!([{ "id": "a", "parentId": null, "position": 0 }, { "id": "e", "parentId": null, "position": 1 }, { "id": "d", "parentId": null, "position": 2 }]));
    let rows = cac_core::note_rows(&rig.core.notes().state());
    assert_eq!(rows.iter().filter(|row| row.depth == 0).map(|row| row.id.as_str()).collect::<Vec<_>>(), ["a", "e", "d"]);
}

/// La búsqueda enseña lo que el servidor encuentra, y vaciar la caja la
/// limpia.
///
/// Roturas que atrapa: que una respuesta lenta pise la de lo último que se
/// escribió; no limpiar al vaciar la caja (seguirían resultados
/// de lo que ya no se busca); pedir una búsqueda con el texto sin escapar;
/// no cerrar el diálogo con su estado.
#[tokio::test]
async fn search_shows_what_the_server_finds_and_clears_with_the_box() {
    let rig = rig().await;
    rig.core.notes().open_search();
    rig.core.notes().search("segunda").await;
    assert_eq!(rig.core.notes().state().search.results.iter().map(|found| found.id.as_str()).collect::<Vec<_>>(), ["b"]);
    // Una respuesta lenta no pisa a la de lo último que se escribió.
    let gate = Gate::default();
    rig.world.lock().unwrap().gate_search = Some(("al".into(), gate.clone()));
    let slow = tokio::spawn({
        let core = rig.core.clone();
        async move { core.notes().search("al").await }
    });
    until("la búsqueda lenta salió", || gate.held() == 1).await;
    rig.core.notes().search("delta").await;
    gate.open();
    slow.await.unwrap();
    let state = rig.core.notes().state();
    assert_eq!((state.search.query.as_str(), state.search.results.iter().map(|found| found.id.as_str()).collect::<Vec<_>>()), ("delta", vec!["d"]));
    rig.core.notes().search("  ").await;
    assert!(rig.core.notes().state().search.results.is_empty());
    rig.core.notes().close_search();
    assert!(!rig.core.notes().state().search.open);
}

/// La papelera: lo borrado aparece en ella, se recupera, y borrar para
/// siempre o vaciar preguntan.
///
/// Roturas que atrapa: purgar sin preguntar (es lo único irreversible); no
/// volver a traer el árbol al recuperar.
#[tokio::test]
async fn the_trash_lists_restores_and_asks_before_purging() {
    let rig = rig().await;
    rig.core.notes().ask_delete("d");
    rig.core.notes().answer(true).await;
    rig.core.notes().open_trash().await;
    assert_eq!(rig.core.notes().state().trash.items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["d"]);

    rig.core.notes().ask_purge("d");
    let question = rig.core.notes().state().question(Locale::Es).unwrap();
    assert!(question.title.contains("Delta"));
    rig.core.notes().answer(false).await;
    assert_eq!(rig.writes().await.len(), 1, "sólo el borrado");

    rig.core.notes().restore("d").await;
    let state = rig.core.notes().state();
    assert!(state.trash.items.is_empty());
    assert!(state.tree.iter().any(|item| item.id == "d"));

    // Borrar para siempre y vaciar salen al servidor, y lo que se vacía tenía algo.
    for id in ["d", "e"] {
        rig.core.notes().ask_delete(id);
        rig.core.notes().answer(true).await;
    }
    rig.core.notes().open_trash().await;
    assert_eq!(rig.core.notes().state().trash.items.len(), 2);
    rig.core.notes().ask_purge("d");
    rig.core.notes().answer(true).await;
    assert_eq!(rig.writes().await.pop().unwrap(), ("DELETE".to_string(), "/api/v1/notes/trash/d".to_string(), Value::Null));
    assert_eq!(rig.core.notes().state().trash.items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["e"]);

    rig.core.notes().ask_empty_trash();
    assert_eq!(rig.core.notes().state().asking, Some(NoteAsk::EmptyTrash));
    rig.core.notes().answer(false).await;
    assert_eq!(rig.core.notes().state().trash.items.len(), 1, "un no no vacía");
    rig.core.notes().ask_empty_trash();
    rig.core.notes().answer(true).await;
    assert_eq!(rig.writes().await.pop().unwrap(), ("DELETE".to_string(), "/api/v1/notes/trash".to_string(), Value::Null));
    assert!(rig.core.notes().state().trash.items.is_empty());
    assert!(rig.world.lock().unwrap().notes.iter().all(|stored| stored.id != "e"), "el servidor no la borró");
}

/// Un título en blanco se guarda como «Sin título», sin mandar el texto.
///
/// Rotura que atrapa: guardar la nota con el título vacío (el navegador
/// pintaría una fila sin nada que pulsar).
#[tokio::test]
async fn an_empty_title_is_saved_as_untitled() {
    let rig = rig().await;
    rig.core.notes().open("d").await;
    assert!(rig.core.notes().start_edit());
    rig.core.notes().draft_title("   ");
    rig.core.notes().save("Sin título").await;
    assert_eq!(rig.writes().await, [("PATCH".to_string(), "/api/v1/notes/d".to_string(), json!({ "title": "Sin título" }))]);
    assert_eq!(rig.core.notes().state().detail.unwrap().note.title, "Sin título");
}

/// Renombrar y chocar en el mismo guardado no pierde el título: va en otra
/// petición, porque el servidor vuelve antes de aplicar nada.
///
/// Roturas que atrapa: cerrar el editor con el título tecleado sin guardar
/// (se perdería); mandar el título otra vez con el texto (volvería a chocar);
/// dejar la nota o el árbol con el título de antes.
#[tokio::test]
async fn a_rename_that_travels_with_a_conflicting_text_is_sent_apart() {
    let rig = rig().await;
    rig.write("d", "Lo mío.").await;
    rig.core.notes().draft_title("Delta nueva");
    rig.world.lock().unwrap().someone_saves("d", "Lo suyo.");
    rig.core.notes().save("Sin título").await;
    let writes = rig.writes().await;
    assert_eq!(writes[0].2, json!({ "title": "Delta nueva", "body": "Lo mío.", "baseHash": "h1" }));
    assert_eq!(writes[1].2, json!({ "title": "Delta nueva" }));
    let state = rig.core.notes().state();
    assert!(state.conflict.is_some() && state.edit.is_none());
    let note = state.detail.unwrap().note;
    assert_eq!((note.title.as_str(), note.body.as_str()), ("Delta nueva", "Lo suyo."));
    assert_eq!(state.tree.iter().find(|item| item.id == "d").unwrap().title, "Delta nueva");
}

/// Si el título no llega tras el choque, el editor se queda con él y con el
/// motivo.
///
/// Rotura que atrapa: dar por guardado un título que el servidor no tiene.
#[tokio::test]
async fn a_rename_that_fails_after_a_conflict_stays_in_the_editor() {
    let rig = rig().await;
    rig.write("d", "Lo mío.").await;
    rig.core.notes().draft_title("Delta nueva");
    rig.world.lock().unwrap().someone_saves("d", "Lo suyo.");
    rig.world.lock().unwrap().fail_title_only = true;
    rig.core.notes().save("Sin título").await;
    let edit = rig.edit();
    assert_eq!(edit.title, "Delta nueva");
    assert!(edit.error.is_some() && edit.is_dirty() && !edit.saving);
    assert_eq!(edit.base_title, "Delta", "el título no se aplicó: la base sigue siendo la de antes");
    assert!(rig.core.notes().state().conflict.is_some(), "el texto sí quedó a salvo");
}

/// Seguir escribiendo tras un choque no deja pisar al otro dispositivo: el
/// siguiente guardado sale de la versión vieja y vuelve a chocar.
///
/// Rotura que atrapa: tomar la versión del servidor como base (el segundo
/// guardado sobrescribiría lo que escribió el otro dispositivo, sin choque).
#[tokio::test]
async fn writing_on_after_a_conflict_cannot_overwrite_the_other_device() {
    let rig = rig().await;
    let gate = Gate::default();
    rig.write("d", "Lo mío.").await;
    rig.world.lock().unwrap().someone_saves("d", "Lo suyo.");
    rig.world.lock().unwrap().gate_write = Some(gate.clone());
    let saving = tokio::spawn({
        let core = rig.core.clone();
        async move { core.notes().save("Sin título").await }
    });
    until("el guardado salió", || gate.held() == 1).await;
    rig.core.notes().draft_body("Lo mío. Y más.");
    gate.open();
    saving.await.unwrap();
    assert_eq!(rig.edit().base_hash.as_deref(), Some("h1"), "la base sigue siendo la que se leyó");
    rig.core.notes().save("Sin título").await;
    assert_eq!(rig.world.lock().unwrap().notes.iter().find(|stored| stored.id == "d").unwrap().body, "Lo suyo.", "pisó al otro dispositivo");
    assert_eq!(rig.world.lock().unwrap().notes.iter().filter(|stored| stored.title == "(conflicting edit)").count(), 2);
}

/// Cancelar con un guardado viajando no hace nada, y cuando vuelve la nota
/// y su versión son las guardadas: el siguiente guardado no choca consigo
/// mismo.
///
/// Roturas que atrapa: dejar cancelar y descartar algo que ya salió; quedarse
/// con el texto y el hash de antes de guardar.
#[tokio::test]
async fn cancelling_while_a_save_travels_changes_nothing_and_the_answer_lands() {
    let rig = rig().await;
    let gate = Gate::default();
    rig.write("d", "Guardado.").await;
    rig.world.lock().unwrap().gate_write = Some(gate.clone());
    let saving = tokio::spawn({
        let core = rig.core.clone();
        async move { core.notes().save("Sin título").await }
    });
    until("el guardado salió", || gate.held() == 1).await;
    rig.core.notes().cancel_edit();
    assert!(rig.core.notes().state().asking.is_none());
    gate.open();
    saving.await.unwrap();
    let detail = rig.core.notes().state().detail.unwrap();
    assert_eq!((detail.note.body.as_str(), detail.note.body_hash.as_deref()), ("Guardado.", Some("h2")));
    rig.world.lock().unwrap().gate_write = None;
    rig.write("d", "Otra.").await;
    rig.core.notes().save("Sin título").await;
    assert!(rig.core.notes().state().conflict.is_none());
}

/// Una lectura del árbol que llega tarde no resucita el árbol de quien salió
/// ni apaga la estrella que se acaba de marcar.
///
/// Roturas que atrapa: dejar el árbol de la persona anterior a la vista de la
/// siguiente (privacidad); una lectura vieja que desmarca la estrella.
#[tokio::test]
async fn a_late_tree_read_does_not_bring_back_what_changed_since() {
    let rig = rig().await;
    let gate = Gate::default();
    rig.world.lock().unwrap().gate_tree = Some(gate.clone());
    let slow = tokio::spawn({
        let core = rig.core.clone();
        async move { core.notes().load_tree().await }
    });
    until("la lectura salió", || gate.held() == 1).await;
    rig.core.notes().toggle_favorite("d").await;
    gate.open();
    slow.await.unwrap();
    assert!(rig.core.notes().state().tree.iter().find(|item| item.id == "d").unwrap().favorite, "la lectura vieja apagó la estrella");

    let gate = Gate::default();
    rig.world.lock().unwrap().gate_tree = Some(gate.clone());
    let slow = tokio::spawn({
        let core = rig.core.clone();
        async move { core.notes().load_tree().await }
    });
    until("la lectura salió", || gate.held() == 1).await;
    rig.core.logout().await;
    gate.open();
    slow.await.unwrap();
    assert!(rig.core.notes().state().tree.is_empty(), "el árbol de quien salió");
}

/// Borrar la nota que se está escribiendo avisa de que se va lo no guardado;
/// borrar otra no.
///
/// Rotura que atrapa: tirar el borrador sin decirlo.
#[tokio::test]
async fn deleting_the_note_being_written_warns_about_the_draft() {
    let rig = rig().await;
    rig.write("b", "Sin guardar.").await;
    rig.core.notes().ask_delete("a");
    assert!(rig.core.notes().state().question(Locale::Es).unwrap().warning.is_some());
    rig.core.notes().answer(false).await;
    rig.core.notes().ask_delete("e");
    assert!(rig.core.notes().state().question(Locale::Es).unwrap().warning.is_none());
}

/// Lo que falla se dice con su frase: una búsqueda rota no es «sin
/// resultados», y la papelera que no llega no dice «no se pudo recuperar».
///
/// Roturas que atrapa: leer un fallo del servidor como cero resultados;
/// frases de otra acción.
#[tokio::test]
async fn a_failed_search_or_trash_read_says_so() {
    let rig = rig().await;
    rig.world.lock().unwrap().failing_get = Some((500, "internal"));
    rig.core.notes().open_search();
    rig.core.notes().search("alfa").await;
    let search = rig.core.notes().state().search;
    assert!(search.failed.is_some() && search.results.is_empty() && !search.searching);
    rig.world.lock().unwrap().failing_get = None;
    rig.core.notes().search("alfa").await;
    assert!(rig.core.notes().state().search.failed.is_none());

    rig.world.lock().unwrap().failing_get = Some((500, "internal"));
    rig.core.notes().open_trash().await;
    assert_eq!(rig.core.notes().state().problem.map(|problem| problem.fallback_key), Some("work:notes.errLoadTrash".to_string()));
}

/// Abrir una documentación (o volver de ella) deja Notas y «Por atender»,
/// y la fila de Notas no queda encendida.
///
/// Rotura que atrapa: que «volver a tareas» lleve a Notas.
#[tokio::test]
async fn opening_a_document_leaves_notes_and_requests() {
    let rig = rig().await;
    let space = json!({ "id": "a", "orgId": "o1", "name": "Espacio a", "color": "#888", "people": [], "folders": [], "lists": [] });
    let org = json!({ "id": "o1", "name": "Org", "slug": "o1", "role": "member", "memberCount": 1, "createdAt": "2026-06-09T12:00:00Z", "timezone": "" });
    Mock::given(wiremock::matchers::method("GET")).and(wiremock::matchers::path("/api/v1/organizations/")).respond_with(ok(json!([org]))).mount(&rig.server).await;
    Mock::given(wiremock::matchers::method("GET")).and(wiremock::matchers::path("/api/v1/task-spaces/")).respond_with(ok(json!([space]))).mount(&rig.server).await;
    Mock::given(wiremock::matchers::method("GET")).and(wiremock::matchers::path("/api/v1/docs/")).respond_with(ok(json!({}))).mount(&rig.server).await;
    Mock::given(wiremock::matchers::method("GET")).and(wiremock::matchers::path("/api/v1/tasks/")).respond_with(ok(json!([]))).mount(&rig.server).await;
    Mock::given(path_regex("^/api/v1/docs/space/a(/pages)?$")).respond_with(ok(json!({ "doc": null, "orgId": "o1", "tabs": [], "decisions": [], "attachments": [] }))).mount(&rig.server).await;
    rig.core.orgs().load().await;
    rig.core.tree().load("o1").await;

    assert!(rig.core.notes().state().on_screen);
    rig.core.docs().open("a").await;
    assert!(!rig.core.notes().state().on_screen, "Notas siguió delante de la documentación");
    rig.core.notes().show();
    rig.core.requests().show(None);
    assert!(!rig.core.notes().state().on_screen, "«Por atender» tiene que dejar Notas");
    rig.core.docs().open("a").await;
    assert!(!rig.core.requests().state().on_screen, "«Por atender» siguió delante de la documentación");

    // Y el resumen y Notas se ceden el sitio.
    rig.core.notes().show();
    rig.core.overview().show();
    assert!(!rig.core.notes().state().on_screen, "el resumen tiene que dejar Notas");
    rig.core.notes().show();
    assert!(!rig.core.overview().state().on_screen, "Notas tiene que dejar el resumen");
    rig.core.overview().show();
    rig.core.docs().open("a").await;
    assert!(!rig.core.overview().state().on_screen, "el resumen siguió delante de la documentación");
}

/// Breakages it catches: losing a note half written when the session expires;
/// giving it to whoever comes in next; bringing it back «saving» for ever, or
/// without the version it came from (it would end up as a conflict).
#[tokio::test]
async fn an_expired_session_keeps_the_note_for_whoever_was_writing_it() {
    let rig = rig().await;
    let come_in = |id: &str| {
        let session = serde_json::from_value(json!({ "id": id, "username": id })).unwrap();
        rig.core.sign_in(session, format!("{id}-access"), format!("{id}-refresh")).unwrap();
    };
    Mock::given(path_regex("^/api/v1/auth/refresh$")).respond_with(refused(401, "invalid-token")).mount(&rig.server).await;
    rig.write("d", "Half written.").await;
    rig.world.lock().unwrap().failing = Some((401, "expired-token"));
    rig.core.notes().save("Untitled").await;
    rig.world.lock().unwrap().failing = None;

    assert_eq!(rig.core.session(), None);
    assert_eq!(rig.core.notes().state(), cac_core::NotesState::default());
    come_in("u2");
    assert_eq!(rig.core.notes().state(), cac_core::NotesState::default());
    assert!(rig.core.unsaved_notes(), "closing now would lose it");

    come_in("u1");
    let state = rig.core.notes().state();
    assert!(state.on_screen && state.open_id.as_deref() == Some("d"));
    assert!(!rig.edit().saving);
    rig.core.notes().save("Untitled").await;
    let world = rig.world.lock().unwrap();
    assert_eq!(world.notes.iter().find(|stored| stored.id == "d").unwrap().body, "Half written.");
    assert_eq!(world.notes.len(), 5, "no conflicting copy");
    drop(world);
    assert!(!rig.core.unsaved_notes());
}

/// Roturas que atrapa: una nota que el servidor sí guardó vuelve como
/// pendiente, y guardarla otra vez crea una copia por conflicto.
#[tokio::test]
async fn a_note_that_arrived_is_not_kept_as_unsaved() {
    let rig = rig().await;
    Mock::given(path_regex("^/api/v1/auth/refresh$")).respond_with(refused(401, "invalid-token")).mount(&rig.server).await;
    Mock::given(path_regex("^/api/v1/auth/me$")).respond_with(refused(401, "expired-token")).mount(&rig.server).await;
    rig.write("d", "Ya llegó.").await;
    let gate = Gate::default();
    rig.world.lock().unwrap().gate_write = Some(gate.clone());
    let notes = rig.core.notes();
    let saving = tokio::spawn(async move { notes.save("Untitled").await });
    until("el guardado va en camino", || gate.held() == 1).await;
    assert!(rig.core.me().await.is_err());
    gate.open();
    saving.await.unwrap();

    assert!(!rig.core.unsaved_notes(), "el servidor ya la tiene");
    let session = serde_json::from_value(json!({ "id": "u1", "username": "u1" })).unwrap();
    rig.core.sign_in(session, "u1-access".into(), "u1-refresh".into()).unwrap();
    assert_eq!(rig.core.notes().state(), cac_core::NotesState::default(), "no quedaba nada apartado");
    let world = rig.world.lock().unwrap();
    assert_eq!(world.notes.len(), 5);
    assert_eq!(world.notes.iter().find(|stored| stored.id == "d").unwrap().body, "Ya llegó.");
}

/// Rotura que atrapa: la respuesta de un guardado de quien ya salió le pone a
/// la siguiente persona el aviso de una copia por conflicto, con su título.
#[tokio::test]
async fn a_late_save_of_someone_who_left_shows_nothing_to_the_next_one() {
    let rig = rig().await;
    Mock::given(path_regex("^/api/v1/auth/logout$")).respond_with(ResponseTemplate::new(200)).mount(&rig.server).await;
    rig.write("d", "De Ana.").await;
    rig.world.lock().unwrap().someone_saves("d", "De otro.");
    let gate = Gate::default();
    rig.world.lock().unwrap().gate_write = Some(gate.clone());
    let notes = rig.core.notes();
    let saving = tokio::spawn(async move { notes.save("Untitled").await });
    until("el guardado va en camino", || gate.held() == 1).await;
    rig.core.logout().await;
    rig.core.notes().answer(true).await;
    assert_eq!(rig.core.session(), None);
    let session = serde_json::from_value(json!({ "id": "u2", "username": "u2" })).unwrap();
    rig.core.sign_in(session, "u2-access".into(), "u2-refresh".into()).unwrap();
    gate.open();
    saving.await.unwrap();

    assert_eq!(rig.core.notes().state(), cac_core::NotesState::default());
    assert!(!rig.core.unsaved_notes());
}

/// Rotura que atrapa: tirar el aviso de que lo guardado quedó en una copia,
/// porque la sesión terminó antes de que llegara.
#[tokio::test]
async fn a_copy_made_as_the_session_ended_is_told_when_they_return() {
    let rig = rig().await;
    Mock::given(path_regex("^/api/v1/auth/refresh$")).respond_with(refused(401, "invalid-token")).mount(&rig.server).await;
    Mock::given(path_regex("^/api/v1/auth/me$")).respond_with(refused(401, "expired-token")).mount(&rig.server).await;
    rig.write("d", "De Ana.").await;
    rig.world.lock().unwrap().someone_saves("d", "De otro.");
    let gate = Gate::default();
    rig.world.lock().unwrap().gate_write = Some(gate.clone());
    let notes = rig.core.notes();
    let saving = tokio::spawn(async move { notes.save("Untitled").await });
    until("el guardado va en camino", || gate.held() == 1).await;
    assert!(rig.core.me().await.is_err());
    gate.open();
    saving.await.unwrap();

    assert!(!rig.core.unsaved_notes(), "el texto está en la copia");
    let session = serde_json::from_value(json!({ "id": "u1", "username": "u1" })).unwrap();
    rig.core.sign_in(session, "u1-access".into(), "u1-refresh".into()).unwrap();
    assert!(rig.core.notes().state().conflict.is_some());
}

/// Roturas que atrapa: perder la nota a medias al cerrar la app; que al
/// entrar en Notas se cambie por lo que hay en el servidor; que vuelva una ya
/// guardada.
#[tokio::test]
async fn a_note_half_written_survives_the_app_being_closed() {
    let rig = rig().await;
    rig.write("d", "Half written.").await;
    rig.core.flush_drafts();

    let core = Core::new(Config::new(front(&rig.server.uri())), rig.storage.clone(), Arc::new(NoListener)).unwrap();
    assert!(core.unsaved_notes());
    core.notes().enter().await;
    assert_eq!(core.notes().state().edit.unwrap().body, "Half written.");

    core.notes().save("Untitled").await;
    let again = Core::new(Config::new(front(&rig.server.uri())), rig.storage.clone(), Arc::new(NoListener)).unwrap();
    assert!(!again.unsaved_notes());
}

/// El servidor guardó y la respuesta se perdió.
///
/// Roturas que atrapa: repetir solo el guardado (cuelga una copia «en
/// conflicto»); volver a guardar desde la versión vieja (igual); perder lo
/// que se siguió escribiendo.
#[tokio::test]
async fn saving_again_after_a_lost_answer_does_not_conflict_with_itself() {
    let rig = rig_waiting(std::time::Duration::from_secs(2)).await;
    let notes = rig.core.notes();
    rig.write("d", "Lo nuevo.").await;
    rig.lose.store(true, std::sync::atomic::Ordering::SeqCst);
    notes.save("Sin título").await;
    assert!(notes.state().edit.is_some_and(|edit| edit.error.is_some()));
    assert_eq!(rig.world.lock().unwrap().notes.len(), 5, "sin copia");

    notes.draft_body("Lo nuevo. Y más.");
    notes.save("Sin título").await;

    let state = notes.state();
    assert!(state.conflict.is_none() && state.edit.is_none(), "{:?}", state.edit);
    let world = rig.world.lock().unwrap();
    assert_eq!(world.notes.len(), 5);
    assert_eq!(world.notes.iter().find(|note| note.id == "d").unwrap().body, "Lo nuevo. Y más.");
}

/// Una nota recién creada no tiene versión en el servidor.
///
/// Rotura que atrapa: repetir solo su primer guardado y dejar una copia «en
/// conflicto».
#[tokio::test]
async fn the_first_text_of_a_new_note_is_sent_once() {
    let rig = rig_waiting(std::time::Duration::from_secs(2)).await;
    rig.world.lock().unwrap().notes.iter_mut().find(|note| note.id == "d").unwrap().version = 0;
    let notes = rig.core.notes();
    rig.write("d", "Lo primero.").await;
    rig.lose.store(true, std::sync::atomic::Ordering::SeqCst);
    notes.save("Sin título").await;

    assert_eq!(rig.world.lock().unwrap().notes.len(), 5, "sin copia");
    assert!(notes.state().conflict.is_none());
}

/// Rotura que atrapa: deshacer un cambio de nombre hecho desde otro aparato
/// mientras el guardado estaba en duda.
#[tokio::test]
async fn a_rename_from_elsewhere_survives_saving_again() {
    let rig = rig_waiting(std::time::Duration::from_secs(2)).await;
    let notes = rig.core.notes();
    rig.write("d", "Lo nuevo.").await;
    rig.lose.store(true, std::sync::atomic::Ordering::SeqCst);
    notes.save("Sin título").await;
    rig.world.lock().unwrap().notes.iter_mut().find(|note| note.id == "d").unwrap().title = "Otro título".into();

    notes.save("Sin título").await;

    assert!(notes.state().edit.is_none());
    assert_eq!(rig.world.lock().unwrap().notes.iter().find(|note| note.id == "d").unwrap().title, "Otro título");
}
