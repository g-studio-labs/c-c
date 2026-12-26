//! The fake backend `scripts/visual-pass.sh` points the desktop app at.
//!
//! Same wiremock the window tests use, but as a process: it listens on the port
//! given as the first argument, serves one organization in shadow mode with a
//! request of every class, an authority map, a task and "Mi trabajo", and runs
//! until it is killed. Any person may sign in with whatever tokens: it never
//! checks them.

use std::net::TcpListener;
use std::time::Duration;

use serde_json::{json, Value};
use wiremock::matchers::{method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A uuid, like the real ones: the app takes anything else for a ref and asks `tasks/by-ref/…`.
const TASK_ID: &str = "7b1f3c2e-5a4d-4e8b-9c6a-1d2e3f4a5b6c";

/// The three tasks of the «task-links» screens (command-and-control-766).
const LINKED_ID: &str = "11111111-2222-4333-8444-555555555555";
const SUBTASK_ID: &str = "22222222-3333-4444-8555-666666666666";
const MISSING_ID: &str = "33333333-4444-4555-8666-777777777777";

/// The goal «goals» opens (and the task's chip names), also a uuid like the real ones.
const GOAL_ID: &str = "3c9e5a7d-1f2b-4c8e-8a6d-9b4f2e1d7c35";

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data }))
}

fn get(route: &str) -> wiremock::MockBuilder {
    Mock::given(method("GET")).and(path(route.to_string()))
}

/// An invented «Por atender» card (command-and-control-779): the cases of the
/// approved mockup, with what the server adds from each task.
struct Seed {
    code: &'static str,
    kind: &'static str,
    class: Option<u8>,
    task: (&'static str, &'static str),
    minutes_ago: i64,
    summary: &'static str,
    body: Value,
    context: Value,
    from_task: Value,
    stage: &'static str,
    deliverable: (&'static str, &'static str),
}

fn seeded(seed: Seed) -> Value {
    let mut item = request(seed.code, seed.kind, seed.class, ("u1", "Ana Ruiz"), true, seed.body);
    item["summary"] = json!(seed.summary);
    item["task"]["ref"] = json!(seed.task.0);
    item["task"]["title"] = json!(seed.task.1);
    item["createdAt"] = json!((chrono::Utc::now() - chrono::Duration::minutes(seed.minutes_ago)).to_rfc3339());
    item["context"] = seed.context;
    item["taskContext"] = seed.from_task;
    item["stage"] = json!(seed.stage);
    item["deliverable"] = json!({ "id": seed.deliverable.0, "ref": seed.task.0, "title": seed.deliverable.1, "link": format!("/tasks?task={TASK_ID}") });
    item
}

fn pending() -> Vec<Value> {
    let import = ("d1", "La importación de reservas conserva el historial");
    let weather = ("d2", "El mapa de salidas muestra el clima");
    let history = ("demo-214", "La importación de reservas conserva el historial del sistema anterior");
    let night = json!({
        "where": "Ensayo de la importación hecho en la copia; falta esta decisión y aplicar.", "whereAt": "2026-12-26T12:00:00Z",
        "requirements": [{ "title": "Migración de reservas › El historial de tres años se consulta igual que antes", "url": "/tasks?doc=space:a&page=pg1" }],
        "pages": [{ "title": "Plan de la noche del cambio", "url": "/tasks?doc=space:a&page=pg1" }],
        "decisions": [{ "title": "2026-12-22 · El sistema anterior queda en solo lectura 30 días" }],
        "prs": [{ "title": "#88 Importar reservas por lotes · borrador", "url": "https://example.test/pull/88" }],
    });
    vec![
        seeded(Seed {
            code: "req-t9wfh4", kind: "approve_message", class: Some(4), task: ("demo-231", "La clienta ve sus cotizaciones abiertas"), minutes_ago: 25,
            summary: "Respuesta a Marta con las cotizaciones abiertas que pidió el martes. Una sesión independiente revisó el texto: PASA.",
            body: json!({
                "draft": "Hola, Marta. Ya está la lista que pediste: son 14 cotizaciones abiertas y 3 vencen esta semana. La encuentras en Ventas, pestaña «Abiertas». Las tres que vencen van arriba, en rojo.\n\nSi prefieres recibir la lista por correo cada lunes, dinos y la activamos.",
                "destination": "Basecamp › Ventas › Cotizaciones abiertas", "destinationUrl": "https://example.test/thread",
            }),
            context: json!({
                "question": "¿Publicamos esta respuesta a Marta en Basecamp › Ventas › Cotizaciones abiertas?",
                "recommendation": "Publicarla: otra sesión la revisó (PASA) y las cifras se recontaron hoy.",
                "why": "Sale hacia la clienta.", "checked": "El hilo completo y las cifras, recontadas hoy.", "ifYes": "Se publica tal cual.",
                "ifNo": "No se manda nada; el borrador queda en la tarea.",
            }),
            from_task: json!({
                "where": "Lista en producción y revisada en pantalla; falta avisarle a Marta.", "whereAt": "2026-12-26T12:00:00Z",
                "requirements": [{ "title": "Ventas › Ver de un vistazo lo que está por vencer", "url": "/tasks?doc=space:a&page=pg1" }],
                "prs": [{ "title": "#91 Pestaña de cotizaciones abiertas · fusionado", "url": "https://example.test/pull/91" }],
            }),
            stage: "rest", deliverable: ("d3", "La clienta ve sus cotizaciones abiertas"),
        }),
        seeded(Seed {
            code: "req-b3xn8s", kind: "run", class: None, task: ("demo-188", "Los respaldos de reservas se restauran una vez al mes"), minutes_ago: 1500,
            summary: "Crear la llave de solo lectura para el ensayo de restauración. Solo tu cuenta puede crear llaves en esa consola.",
            body: json!({
                "command": "op run --env-file=.env.backup -- ./scripts/create-readonly-key.sh restore-drill",
                "where": "Tu terminal, dentro del repositorio de infraestructura.", "expected": "Imprime «key stored in 1Password» y nada más.",
                "undo": "Borra la llave «restore-drill» en la consola.",
            }),
            context: json!({
                "question": "Corre un comando en tu terminal: crea la llave de solo lectura del ensayo",
                "recommendation": "Correrlo antes del domingo. Solo tu cuenta puede crear llaves en esa consola.",
                "why": "Es una credencial nueva.", "checked": "Ninguna llave existente lee los respaldos sin poder escribirlos.", "ifYes": "El ensayo corre el domingo.",
                "ifNo": "Los respaldos siguen sin comprobar y el ensayo del domingo no corre.",
            }),
            from_task: json!({ "where": "Script listo; falta la llave.", "whereAt": "2026-12-24T12:00:00Z" }),
            stage: "rest", deliverable: ("d4", "Los respaldos de reservas se restauran una vez al mes"),
        }),
        seeded(Seed {
            code: "req-k7m2qd", kind: "decide", class: Some(3), task: history, minutes_ago: 180,
            summary: "El sistema de reservas anterior se cierra el 31. 1,240 reservas pasadas no tienen guía asignado y la tabla nueva lo exige.",
            body: json!({ "question": "¿Cómo cargamos las reservas pasadas que no tienen guía?", "options": [
                { "label": "Cargar con «Sin registro»", "consequence": "Entran las 1,240; los reportes por guía las muestran aparte.", "recommended": true },
                { "label": "Dejarlas fuera", "consequence": "Los totales del año pasado no cuadran con el sistema anterior." },
            ] }),
            context: json!({
                "question": "¿Cómo cargamos las 1,240 reservas pasadas que no tienen guía?",
                "recommendation": "Cargarlas con «Sin registro»: el cambio sale esta noche y no se inventa ningún guía.",
                "why": "Cambia lo que suman los reportes anuales.", "checked": "La exportación anterior (solo lectura), el esquema nuevo y el hilo de la tarea.",
                "ifYes": "Esta noche se aplica el paquete de migración con su script de regreso.", "ifNo": "El cambio espera un día y el sistema anterior sigue encendido.",
            }),
            from_task: night.clone(), stage: "start", deliverable: import,
        }),
        seeded(Seed {
            code: "req-m4cq7h", kind: "obtain", class: None, task: history, minutes_ago: 120,
            summary: "Falta la exportación de 2023 del sistema anterior",
            body: json!({ "what": "La exportación de reservas de 2023", "from": "Quien administra el sistema anterior" }),
            context: json!({}), from_task: night, stage: "start", deliverable: import,
        }),
        seeded(Seed {
            code: "req-w2hn5k", kind: "decide", class: None, task: ("demo-240", "El mapa de salidas muestra el clima"), minutes_ago: 60,
            summary: "¿Qué proveedor de clima usamos?",
            body: json!({ "question": "¿Qué proveedor de clima usamos?", "options": [
                { "label": "El gratuito", "consequence": "Sin costo; el pronóstico llega a tres días.", "recommended": true },
                { "label": "El de pago", "consequence": "Diez días de pronóstico, con cuota mensual." },
            ] }),
            context: json!({}), from_task: json!({ "where": "Análisis terminado; falta elegir proveedor." }), stage: "start", deliverable: weather,
        }),
    ]
}

/// What «Preguntar», the seal and the doubt add on top of the mockup's cards
/// (its asked, seal and stale captures).
fn follow_ups(mut cards: Vec<Value>) -> Vec<Value> {
    let ago = |minutes: i64| (chrono::Utc::now() - chrono::Duration::minutes(minutes)).to_rfc3339();
    let card = |cards: &mut Vec<Value>, code: &str| cards.iter().position(|item| item["code"] == code).expect("seeded card");
    let n = card(&mut cards, "req-k7m2qd");
    cards[n]["questions"] = json!([{
        "id": "m1", "text": "¿Las «Sin registro» afectan las comisiones de los guías?", "askedAt": ago(12), "state": "answered", "sessionName": "importación", "byCreator": true,
        "reply": { "text": "No. Las comisiones solo leen reservas desde el 1 de enero y las 1,240 son anteriores. Lo comprobé en la copia: la suma de comisiones no cambia.", "sessionName": "importación", "at": ago(10) },
    }]);
    let n = card(&mut cards, "req-b3xn8s");
    cards[n]["questions"] = json!([{ "id": "m2", "text": "¿Se puede deshacer mañana?", "askedAt": ago(3), "state": "pending", "byCreator": false }]);
    let n = card(&mut cards, "req-m4cq7h");
    cards[n]["doubt"] = json!("task_done");

    let sales = |code: &'static str, minutes: i64, state: &str, recommendation: &str| {
        let mut item = seeded(Seed {
            code, kind: "approve_message", class: None, task: ("demo-231", "La clienta ve sus cotizaciones abiertas"), minutes_ago: minutes,
            summary: "Pregunta a Marta sobre las cotizaciones vencidas.",
            body: json!({
                "draft": "Hola, Marta. Una pregunta sobre tu lista: cuando una cotización vence, ¿la quitamos del total de abiertas o la dejamos marcada en rojo?",
                "destination": "Basecamp › Ventas", "destinationUrl": "https://example.test/thread",
            }),
            context: json!({ "question": "¿Le preguntamos a Marta qué hacemos con las cotizaciones vencidas?", "recommendation": recommendation, "ifNo": "Las vencidas siguen marcadas en rojo y dentro del total." }),
            from_task: json!({ "where": "Lista en producción y revisada en pantalla; falta avisarle a Marta.", "whereAt": "2026-12-26T12:00:00Z" }),
            stage: "rest", deliverable: ("d3", "La clienta ve sus cotizaciones abiertas"),
        });
        let source = |kind: &str, name: &str, found: &str| json!({ "kind": kind, "name": name, "url": "https://example.test/source", "date": "2026-12-26", "found": found });
        item["seal"] = json!({
            "state": state,
            "sources": [
                source("thread", "Ventas › Cotizaciones abiertas", "Seis comentarios; nadie dice si las vencidas cuentan."),
                source("hub", "Reglas de ventas", "Define «abierta», no qué pasa al vencer."),
                source("cerebro", "Búsqueda «cotización vencida»", "Sin resultados."),
                source("cac", "Decisiones de demo-231", "Ninguna sobre vencidas."),
            ],
        });
        if state != "pending" {
            item["seal"]["check"] = json!({ "verdict": "PASA", "what": "el hilo completo y las páginas", "at": ago(90) });
        }
        item
    };
    cards.push(sales("req-v8kd3n", 30, "checked", "Preguntarlo: sin su respuesta no sabemos qué debe sumar el total."));
    cards.push(sales("req-p4nd9c", 40, "pending", "Preguntarlo: sin su respuesta no sabemos qué debe sumar el total."));
    let mut stale = sales("req-s5tq2m", 50, "stale", "Esperar: el hilo cambió después de comprobarlo y la respuesta puede estar ahí.");
    stale["seal"]["change"] = json!({ "kind": "comment", "who": "Marta", "title": "Ventas › Cotizaciones abiertas", "url": "https://example.test/thread", "excerpt": "Las vencidas déjenlas en rojo por ahora.", "at": ago(20) });
    cards.push(stale);
    // Served by a server without the decline route: no `canDecline`.
    cards.push(seeded(Seed {
        code: "req-n5rq7w", kind: "run", class: None, task: ("demo-188", "Los respaldos de reservas se restauran una vez al mes"), minutes_ago: 80,
        summary: "Borrar la copia del ensayo anterior.",
        body: json!({ "command": "make drop-drill-copy", "where": "Tu terminal", "expected": "OK" }),
        context: json!({}), from_task: json!({ "where": "Ensayo terminado." }), stage: "rest", deliverable: ("d4", "Los respaldos de reservas se restauran una vez al mes"),
    }));
    // A comment on the thread that answers nothing, on a command this server can store a decline for.
    let mut commented = seeded(Seed {
        code: "req-c8mn4t", kind: "run", class: None, task: ("demo-188", "Los respaldos de reservas se restauran una vez al mes"), minutes_ago: 70,
        summary: "Correr el ensayo de restauración en la copia.",
        body: json!({ "command": "make restore-drill", "where": "Tu terminal", "expected": "OK" }),
        context: json!({}), from_task: json!({ "where": "Script listo." }), stage: "rest", deliverable: ("d4", "Los respaldos de reservas se restauran una vez al mes"),
    });
    commented["canDecline"] = json!(true);
    commented["threadComment"] = json!({ "excerpt": "Gracias, lo veo más tarde.", "url": "https://example.test/thread#c1", "at": ago(5) });
    cards.push(commented);
    for card in &mut cards {
        if card["code"] == "req-b3xn8s" {
            card["canDecline"] = json!(true);
        }
    }
    cards
}

/// Answered by what was said in chat, recorded by a session.
fn by_chat() -> Value {
    let mut item = request("req-y2ks9d", "decide", None, ("u1", "Ana Ruiz"), false, json!({ "question": "¿Cargamos el historial esta noche?", "options": [{ "label": "Sí", "consequence": "Se aplica hoy." }] }));
    item["summary"] = json!("¿Cargamos el historial esta noche?");
    item["status"] = json!("answered");
    item["answer"] = json!({ "option": "Sí" });
    item["answeredBy"] = json!({ "id": "u1", "name": "Ana Ruiz" });
    item["answeredAt"] = json!("2026-11-24T10:00:00Z");
    item["answeredVia"] = json!("session");
    item["answeredSession"] = json!("1a2b3c4d-5e6f-4a8b-9c0d-1e2f3a4b5c6d");
    item
}

/// What cac withdrew on its own, which can be reopened.
fn retired() -> Value {
    let mut item = request("req-r8tk2w", "run", None, ("u1", "Ana Ruiz"), false, json!({ "command": "make drill", "where": "Tu terminal", "expected": "OK" }));
    item["summary"] = json!("Crear la llave del ensayo de restauración");
    item["status"] = json!("withdrawn");
    item["withdrawReason"] = json!("task_done");
    item
}

/// The one «Resueltos» shows: withdrawn, with why.
fn withdrawn() -> Value {
    let mut item = request("req-h6rd3v", "run", None, ("u1", "Ana Ruiz"), false, json!({ "command": "make rehearsal", "where": "Tu terminal", "expected": "OK" }));
    item["summary"] = json!("Repetir el ensayo de la importación en la copia");
    item["status"] = json!("withdrawn");
    item["withdrawReason"] = json!("plan_changed");
    item["withdrawNote"] = json!("El ensayo se hace la noche del cambio.");
    item
}

fn request(code: &str, kind: &str, class: Option<u8>, to: (&str, &str), mine: bool, body: Value) -> Value {
    let mut item = json!({
        "id": format!("id-{code}"), "code": code, "orgId": "o1", "kind": kind, "summary": format!("Summary of {code}"), "body": body,
        "version": 1, "status": "open", "requestedOf": { "id": to.0, "name": to.1 }, "requestedBy": { "id": "bot", "name": "Agente" }, "via": "mcp",
        "task": { "id": TASK_ID, "ref": "demo-1", "title": "Ship the backend", "priority": "high", "status": "in_progress", "link": format!("/tasks?task={TASK_ID}") },
        "createdAt": "2026-11-24T10:00:00Z", "updatedAt": "2026-11-24T10:00:00Z", "canAnswer": mine, "link": format!("/requests?open={code}"),
    });
    if let Some(class) = class {
        item["action"] = json!(format!("demo.class{class}"));
        item["surface"] = json!("demo:surface");
        item["class"] = json!(class);
        item["ruleId"] = json!("r1");
        item["context"] = json!({ "why": "Goes out to the client", "checked": "Yesterday's thread", "ifYes": "It is published today", "ifNo": "It stays a draft" });
    }
    item
}

/// An internal task with its typed links, and the pages it only mentions.
fn linked_task(base: &Value, id: &str, title: &str, parent: &str, links: Value, pages: Value) -> Value {
    let mut detail = base.clone();
    detail["task"]["id"] = json!(id);
    detail["task"]["title"] = json!(title);
    detail["task"]["projectId"] = json!("");
    detail["task"]["visibility"] = json!("internal");
    detail["task"]["parentId"] = json!(parent);
    detail["task"]["goalId"] = Value::Null;
    detail["task"]["description"] = json!("Count the overtime of each shift.");
    detail["parent"] = Value::Null;
    detail["links"] = links;
    detail["pages"] = pages;
    detail["outboundMessages"] = json!([]);
    detail
}

#[allow(clippy::too_many_arguments)]
fn link(id: &str, rel: &str, section: Option<&str>, title: &str, heading: Option<&str>, edit: impl FnOnce(&mut Value)) -> Value {
    let mut link = json!({
        "id": id, "rel": rel, "pageId": "pg1", "ownerKind": "space", "ownerId": "a", "title": title, "path": "Product",
        "url": "/tasks?doc=space:a&page=pg1", "linkedHash": "1", "linkedAt": "2026-11-14T20:00:00Z",
        "changed": false, "removed": false, "inherited": false,
    });
    if let Some(section) = section {
        link["sectionId"] = json!(section);
        link["heading"] = json!(heading);
    }
    edit(&mut link);
    link
}

fn goal(id: &str, reference: &str, title: &str, owner: (&str, &str), status: &str, progress: Value) -> Value {
    json!({
        "id": id, "orgId": "o1", "spaceId": "a", "ref": reference, "seq": 1, "title": title,
        "objective": "Close every gap the client listed, one piece per gap, each checked by someone who did not write it.",
        "sourceKind": "manual", "doneCriterion": "Every gap is closed and its pull request merged by a person.",
        "ownerUserId": owner.0, "ownerName": owner.1, "specPageId": "pg1", "status": status,
        "budgetUsd": 40.0, "spentUsd": 12.5, "wipPerReviewer": 5, "progress": progress,
        "createdAt": "2026-11-30T10:00:00Z", "updatedAt": "2026-11-30T10:00:00Z",
    })
}

fn piece(id: &str, title: &str, edit: impl FnOnce(&mut Value)) -> Value {
    let mut piece = json!({
        "id": id, "ref": format!("demo-{id}"), "title": title, "status": "pending", "autonomy": "auto",
        "touches": ["core/"], "blockedBy": [], "pullRequests": [], "spentUsd": 0.0,
    });
    edit(&mut piece);
    piece
}

fn main() {
    tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap().block_on(run());
}

async fn run() {
    let port = std::env::args().nth(1).expect("usage: visual_server <port>");
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("port in use");
    let server = MockServer::builder().listener(listener).start().await;

    let org = json!({ "id": "o1", "name": "Demo Org", "slug": "demo", "role": "admin", "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z", "timezone": "", "defaultInviteRole": "member" });
    let space = json!({
        "id": "a", "orgId": "o1", "name": "Product", "color": "#20D9E8",
        "folders": [{ "id": "f-a", "name": "Folder", "folders": [], "lists": [{ "id": "in-a", "name": "In folder", "openCount": 2, "taskCount": 2 }] }],
        "lists": [{ "id": "l-a", "name": "Pending", "openCount": 3, "taskCount": 5 }], "people": [],
    });
    let mut task: Value = serde_json::from_str(include_str!("../../core/tests/fixtures/open_task.json")).unwrap();
    task["id"] = json!(TASK_ID);
    task["spaceId"] = json!("a");
    task["spaceName"] = json!("Product");
    task["listId"] = json!("l-a");
    let mut detail: Value = serde_json::from_str(include_str!("../../core/tests/fixtures/task_detail.json")).unwrap();
    detail["task"]["id"] = json!(TASK_ID);
    detail["task"]["goalId"] = json!(GOAL_ID);
    let linked = linked_task(
        &detail,
        LINKED_ID,
        "Overtime is counted",
        "",
        json!([
            link("l1", "satisfies", Some("s1"), "Time clock requirements", Some("Overtime"), |l| l["changed"] = json!(true)),
            link("l2", "satisfies", Some("s2"), "Time clock requirements", Some("Holidays"), |l| {
                l["reviewedAt"] = json!("2026-11-20T18:00:00Z");
                l["reviewedBy"] = json!("Luis");
            }),
            link("l3", "planned_in", None, "Rollout plan", None, |l| l["pageId"] = json!("pg2")),
            link("l4", "documents", Some("s9"), "How shifts close", Some("Night shift"), |l| {
                l["pageId"] = json!("pg3");
                l["removed"] = json!(true);
            }),
            link("l6", "documents", None, "Old shift notes", None, |l| {
                l["pageId"] = json!("pg5");
                l["removed"] = json!(true);
            }),
        ]),
        json!([{ "pageId": "pg4", "title": "Meeting notes", "ownerKind": "space", "ownerId": "a", "path": "Product", "url": "/tasks?doc=space:a&page=pg4" }]),
    );
    let subtask = linked_task(
        &detail,
        SUBTASK_ID,
        "Round the minutes",
        LINKED_ID,
        json!([link("l5", "satisfies", Some("s1"), "Time clock requirements", Some("Overtime"), |l| {
            l["inherited"] = json!(true);
            l["changed"] = json!(true);
            l["fromTaskRef"] = json!("demo-1");
        })]),
        json!([]),
    );
    let missing = linked_task(&detail, MISSING_ID, "Export the week", "", json!([]), json!([]));
    let sections = json!([
        { "id": "s1", "heading": "Overtime", "level": 2, "index": 0 },
        { "id": "s2", "heading": "Holidays", "level": 2, "index": 1 },
        { "id": "s3", "heading": "Night shift", "level": 3, "index": 2 },
    ]);
    let covering = |link: &str, task: &str, reference: &str, title: &str, status: &str, changed: bool| {
        json!({ "linkId": link, "rel": "satisfies", "taskId": task, "ref": reference, "title": title, "status": status, "changed": changed })
    };
    let one = covering("l1", LINKED_ID, "demo-1", "Overtime is counted", "in_progress", true);
    let two = covering("l2", MISSING_ID, "demo-3", "Holidays are paid double", "resolved", false);
    let coverage = json!({
        "pageId": "pg1", "title": "Time clock requirements", "tasks": [],
        "sections": [
            { "sectionId": "s1", "heading": "Overtime", "level": 2, "tasks": [one] },
            { "sectionId": "s2", "heading": "Holidays", "level": 2, "tasks": [two] },
            { "sectionId": "s3", "heading": "Night shift", "level": 3, "tasks": [] },
        ],
    });
    // A viewer sees the same pages without a single control.
    let mut org = org.clone();
    if let Ok(role) = std::env::var("CAC_VISUAL_ROLE") {
        org["role"] = json!(role);
    }
    let mut column = detail["status"].clone();
    column["listId"] = detail["task"]["listId"].clone();

    let mine = follow_ups(pending());
    let mut team = mine.clone();
    team.push(request("req-6", "decide", Some(4), ("u2", "Luis"), false, json!({ "question": "Which?", "options": [{ "label": "A", "consequence": "fast" }] })));

    let ana_goal = goal(GOAL_ID, "demo-g1", "Close the biodiversity gaps", ("u1", "Ana Ruiz"), "specified", json!({ "total": 5, "pending": 3, "inProgress": 1, "resolved": 1, "closed": 0 }));
    let other_goal = goal("goal-2", "demo-g2", "Move the docs to the new site", ("u2", "Luis"), "active", json!({ "total": 4, "pending": 1, "inProgress": 1, "resolved": 2, "closed": 0 }));
    let mut goal_detail = ana_goal.clone();
    goal_detail["pieces"] = json!([
        piece("p1", "Gap B3: species list", |p| {
            p["status"] = json!("in_progress");
            p["claim"] = json!({ "userId": "u2", "name": "Luis", "session": "s-1", "role": "builder", "leaseUntil": (chrono::Utc::now() + chrono::Duration::minutes(95)).to_rfc3339() });
            p["pullRequests"] = json!([{ "number": "12", "repo": "demo/app", "url": "https://example.test/pull/12", "state": "open" }]);
            p["reviewerUserId"] = json!("u1");
            p["lastVerdict"] = json!({ "id": "e9", "createdAt": "2026-11-30T11:00:00Z", "kind": "verdict", "body": "FALLA - the test does not fail without the fix", "verdict": "FALLA", "authorId": "u2" });
        }),
        piece("p2", "Gap B4: coverage map", |p| p["reviewerUserId"] = json!("u1")),
        piece("p3", "Gap B5: legend", |p| p["blockedBy"] = json!([{ "id": "p1", "ref": "demo-p1", "title": "Gap B3", "status": "in_progress", "open": true }])),
        piece("p4", "Gap B1: needs the client's answer", |p| p["autonomy"] = json!("manual")),
        piece("p5", "Gap B2: units", |p| {
            p["status"] = json!("resolved");
            p["pullRequests"] = json!([{ "number": "9", "repo": "demo/app", "url": "https://example.test/pull/9", "state": "merged", "mergedBy": "ana-gh" }]);
            p["lastVerdict"] = json!({ "id": "e8", "createdAt": "2026-11-30T09:00:00Z", "kind": "verdict", "body": "PASA", "verdict": "PASA", "authorId": "u1" });
        }),
    ]);
    goal_detail["entries"] = json!([{ "id": "e1", "createdAt": "2026-11-30T10:00:00Z", "kind": "contract", "body": "The map endpoint returns 409 with the reason when a piece is still open.", "authorId": "u1" }]);

    let list = |scope: &str, status: &str| get("/api/v1/requests").and(query_param("scope", scope.to_string())).and(query_param("status", status.to_string()));
    let mocks = vec![
        get("/api/v1/organizations/").respond_with(ok(json!([org]))),
        get("/api/v1/organizations/o1/members").respond_with(ok(json!([
            { "userId": "u1", "username": "ana", "name": "Ana Ruiz", "email": "ana@example.test", "role": "admin", "lastSeenAt": null },
            { "userId": "u2", "username": "luis", "name": "Luis", "email": "luis@example.test", "role": "member" },
        ]))),
        get("/api/v1/organizations/o1/invitations").respond_with(ok(json!([]))),
        get("/api/v1/organizations/o1/meetings/").respond_with(ok(json!([]))),
        get("/api/v1/report-projects/").respond_with(ok(json!([]))),
        get("/api/v1/task-spaces/").respond_with(ok(json!([space]))),
        get("/api/v1/docs/").respond_with(ok(json!({}))),
        // The «doc» screen: the space's document with its whole review in the header (command-and-control-616).
        get("/api/v1/docs/space/a").respond_with(ok(json!({
            "doc": {
                "id": "d1", "orgId": "o1", "ownerKind": "space", "ownerId": "a", "updatedAt": "2026-11-28T12:00:00Z",
                "maintainerId": "u1", "maintainerName": "Ana Ruiz", "reviewedAt": "2026-10-02T12:00:00Z", "reviewedByName": "Luis",
                "pinnedLine": "Backend before the app", "stale": false,
                "changesRequestedAt": "2026-11-30T10:00:00Z", "changesRequestedByName": "Luis",
                "changesRequestNote": "The DNS step is missing, and the mail section still names the old host.",
            },
            "orgId": "o1", "decisions": [], "attachments": [],
            "tabs": [
                { "key": "overview", "body": "## What it is\n\nThe product space: the app, the backend and how they ship.", "bodyHash": "h1", "updatedByName": "Ana Ruiz" },
                { "key": "runbook", "body": "## Deploy\n\nBackend first, then the app." },
            ],
        }))),
        get("/api/v1/docs/space/a/pages").respond_with(ok(json!([{ "id": "pg1", "title": "Time clock requirements", "hasBody": true }]))),
        get("/api/v1/docs/space/a/pages/pg1").respond_with(ok(json!({
            "page": { "id": "pg1", "title": "Time clock requirements", "sections": sections,
                "body": "## Overtime\n\nAfter eight hours.\n\n## Holidays\n\nPaid double.\n\n### Night shift\n\nFrom ten to six." },
            "breadcrumb": [], "children": [], "referencedFrom": [],
        }))),
        get("/api/v1/docs/space/a/pages/pg1/coverage").respond_with(ok(coverage)),
        get("/api/v1/docs/pages").respond_with(ok(json!([
            { "id": "pg1", "title": "Time clock requirements", "ownerKind": "space", "ownerId": "a", "ownerName": "Product", "path": "Product", "url": "/tasks?doc=space:a&page=pg1" },
        ]))),
        get(&format!("/api/v1/tasks/{LINKED_ID}")).respond_with(ok(linked)),
        get(&format!("/api/v1/tasks/{SUBTASK_ID}")).respond_with(ok(subtask)),
        get(&format!("/api/v1/tasks/{MISSING_ID}")).respond_with(ok(missing)),
        get("/api/v1/goals").and(query_param("space", "a")).respond_with(ok(json!([ana_goal, other_goal]))),
        get(&format!("/api/v1/goals/{GOAL_ID}")).respond_with(ok(goal_detail)),
        // «Hoy» on top of «Mi trabajo» (command-and-control-601).
        get("/api/v1/me/brief").respond_with(ok(json!({
            "id": "b1", "day": "2026-12-14", "builtAt": "2026-12-14T14:00:00Z",
            "counts": { "due": 1, "staleHandoff": 0, "awaitingMe": 9, "blocked": 1, "basecampMine": 1, "basecampTeam": 0, "ciRed": 1, "reviews": 0 },
            "sections": {
                "awaitingMe": [{ "orgId": "o1", "code": "Q-7", "title": "Approve the release notes", "who": "Agente" }],
                "due": [{ "orgId": "o1", "taskId": TASK_ID, "ref": "cc-12", "title": "Ship the backend", "due": "2026-12-14" }],
                "blocked": [{ "orgId": "o1", "taskId": TASK_ID, "ref": "cc-9", "title": "Rotate the database password", "who": "Luis" }],
                "basecampMine": [{ "orgId": "o1", "taskId": TASK_ID, "ref": "cc-12", "title": "Launch date question", "link": "https://example.test/thread" }],
                "ciRed": [{ "orgId": "o1", "taskId": TASK_ID, "ref": "cc-12", "title": "c-c · cc-12-api · backend", "link": "https://example.test/run" }],
                "staleHandoff": null, "basecampTeam": null, "reviews": null
            }
        }))),
        get("/api/v1/tasks/").respond_with(ok(json!([task]))),
        get(&format!("/api/v1/tasks/{TASK_ID}")).respond_with(ok(detail)),
        Mock::given(method("GET")).and(path_regex("^/api/v1/task-lists/[^/]+/statuses$")).respond_with(ok(json!([column]))),
        list("team", "open").respond_with(ok(Value::Array(team))),
        list("mine", "open").respond_with(ok(Value::Array(mine))),
        list("mine", "closed").respond_with(ok(json!([by_chat(), retired(), withdrawn()]))),
        list("team", "closed").respond_with(ok(json!([by_chat(), retired(), withdrawn()]))),
        list("mine", "withdrawn").respond_with(ok(json!([retired(), withdrawn()]))),
        list("team", "withdrawn").respond_with(ok(json!([retired(), withdrawn()]))),
        get("/api/v1/requests/req-h6rd3v").respond_with(ok(withdrawn())),
        get("/api/v1/chat/following").respond_with(ok(json!([]))),
        get("/api/v1/chat/latest").respond_with(ok(json!([]))),
        get("/api/v1/chat/unread").respond_with(ok(json!([]))),
        get("/api/v1/dm/").respond_with(ok(json!([]))),
        get("/api/v1/invitations/").respond_with(ok(json!([]))),
        get("/api/v1/notifications/").respond_with(ok(json!([]))),
        get("/api/v1/servers/").respond_with(ok(json!([]))),
        get("/api/v1/posts").respond_with(ok(json!({ "posts": [], "nextCursor": null }))),
        get("/api/v1/authority/mode").respond_with(ok(json!({ "mode": "shadow" }))),
        get("/api/v1/authority/rules").respond_with(ok(json!([
            { "id": "r1", "action": "demo.class4", "surface": "demo:*", "class": 4, "locked": true, "promotable": true, "ownerKind": "users", "fallbackAfterMinutes": 0, "source": "R-1" },
            { "id": "r2", "action": "demo.class3", "surface": "demo:*", "class": 3, "locked": false, "promotable": true, "ownerKind": "users", "fallbackAfterMinutes": 30, "source": "R-2" },
        ]))),
        get("/api/v1/actions").respond_with(ok(json!([
            { "id": "ac1", "orgId": "o1", "action": "demo.class2", "surface": "demo:db", "class": 2, "summary": "Fixed a test row", "backup": "table_bk_0", "revert": "restore.sql", "verified": "a read", "links": [], "by": { "id": "bot", "name": "Agente" }, "createdAt": "2026-11-29T10:00:00Z" },
        ]))),
        // Like the real server: an event stream that stays open and says nothing.
        get("/api/v1/events").respond_with(ResponseTemplate::new(200).set_body_raw(Vec::new(), "text/event-stream").set_delay(Duration::from_secs(3600))).with_priority(10),
    ];
    for mock in mocks {
        mock.mount(&server).await;
    }
    // What nothing above answers is said out loud: a screen that asks for something the fake does not serve would otherwise draw empty and look fine.
    Mock::given(wiremock::matchers::any())
        .respond_with(|request: &wiremock::Request| {
            println!("unmatched {} {}", request.method, request.url.path());
            ResponseTemplate::new(404)
        })
        .with_priority(255)
        .mount(&server)
        .await;
    println!("visual_server listening on {}", server.uri());
    std::future::pending::<()>().await;
}
