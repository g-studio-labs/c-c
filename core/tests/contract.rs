//! El contrato con el backend.
//!
//! Los tipos del core están escritos a mano: no hay OpenAPI que los genere.
//! Lo que los ata al servidor son los ficheros de `fixtures/`, que escribe una
//! prueba de Go (`backend/internal/core/domain/core_contract_test.go`) con
//! los structs de verdad y **todos los campos puestos**. Aquí se leen con los
//! tipos del core.
//!
//! Roturas que atrapa: un campo renombrado en Go (el core ya no lo encuentra,
//! o encuentra uno que no conoce); un campo nuevo en Go que el core todavía no
//! lee; un cambio de tipo.

use std::collections::BTreeSet;

use cac_core::{
    Brief,
    ChatLatest, ChatMessage, ChatUnread, DmMessage, DmMessageEvent, DmReadEvent, DmSummary, GroupInfo, InboxFeed, Person, PresenceChangedEvent,
    IncomingRing, MeetToken, VoiceToken,
    can_transition, canonical_priority, clean_verdict_block, flow_for, open_subtasks_block, DocCoverage, DocDecision, DocInfo, DocMark, DocPageView, DocTab, Flow, Goal, GoalDetail, OpenTask, Organization, Session, SpaceTree, TaskDetail,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn keys(value: &Value) -> BTreeSet<String> {
    value.as_object().unwrap().keys().cloned().collect()
}

/// Las claves que el servidor escribió y el core no devuelve, con su ruta
/// (`comments[0].author.userId`). Mira también dentro de objetos y listas: un
/// campo que falte en una subtarea es tan invisible como uno de arriba.
fn unread(written: &Value, rewritten: &Value, at: &str, out: &mut Vec<String>) {
    match (written, rewritten) {
        (Value::Object(written), Value::Object(rewritten)) => {
            for (key, value) in written {
                let path = if at.is_empty() { key.clone() } else { format!("{at}.{key}") };
                match rewritten.get(key) {
                    Some(read) => unread(value, read, &path, out),
                    None => out.push(path),
                }
            }
        }
        (Value::Array(written), Value::Array(rewritten)) => {
            for (index, value) in written.iter().enumerate() {
                match rewritten.get(index) {
                    Some(read) => unread(value, read, &format!("{at}[{index}]"), out),
                    None => out.push(format!("{at}[{index}]")),
                }
            }
        }
        _ => {}
    }
}

/// Lee `written` con el tipo del core y comprueba que no se dejó ningún campo
/// por el camino, salvo los de `skipped`, que se nombran a propósito.
fn reads_every_field_but<T: DeserializeOwned + Serialize>(written: &Value, skipped: &[&str]) -> T {
    let read: T = serde_json::from_value(written.clone()).expect("el core no sabe leer esta forma");
    let rewritten = serde_json::to_value(&read).unwrap();
    let mut unknown = Vec::new();
    unread(written, &rewritten, "", &mut unknown);
    unknown.retain(|path| !skipped.contains(&path.as_str()));
    assert!(unknown.is_empty(), "el servidor manda campos que el core no lee: {unknown:?}");
    read
}

fn reads_every_field<T: DeserializeOwned + Serialize>(written: &Value) -> T {
    reads_every_field_but(written, &[])
}

/// Una meta con su pieza y su registro, como la escribe el servidor.
///
/// Roturas que atrapa: un campo de la meta, de la pieza, del reclamo, de un PR
/// o de una línea del registro que Go renombra o añade y el core no lee.
#[test]
fn a_goal_with_its_pieces_is_read_whole() {
    let detail: GoalDetail = reads_every_field(&fixture("goal_detail.json"));
    assert_eq!((detail.goal.reference.as_str(), detail.goal.owner_name.as_str()), ("sp1-g3", "Ana Pérez"));
    assert_eq!(detail.goal.progress.total, 3);
    let piece = &detail.pieces[0];
    assert_eq!(piece.claim.as_ref().map(|claim| claim.session.as_str()), Some("s-1"));
    assert_eq!((piece.pull_requests[0].number.as_str(), piece.blocked_by[0].open), ("12", true));
    assert_eq!(piece.last_verdict.as_ref().and_then(|entry| entry.usd), Some(1.5));
    assert_eq!(detail.entries[0].decision_id, "d1");
    assert_eq!((detail.goal.piece_autonomy.as_str(), detail.goal.touch_scope.as_slice()), ("approve", &["backend/internal".to_string()][..]));
    assert_eq!((piece.autonomy_requested.as_str(), piece.acceptance_test.as_str()), ("goal", "cargo test -p core"));
}

#[test]
fn the_goal_list_is_read_whole() {
    let goals: Vec<Goal> = fixture("goal_list.json").as_array().unwrap().iter().map(|goal| reads_every_field(goal)).collect();
    assert_eq!(goals.len(), 1);
    assert_eq!(goals[0].status, "active");
}

/// The brief of «Hoy», every section and every line field (command-and-control-601).
#[test]
fn a_brief_is_read_whole() {
    let brief: Brief = reads_every_field(&fixture("day_brief.json"));
    assert_eq!(brief.counts.ci_red, 1);
    assert_eq!(brief.sections.reviews[0].class, Some(4));
}

#[test]
fn an_open_task_is_read_whole() {
    let task: OpenTask = reads_every_field(&fixture("open_task.json"));

    assert_eq!(task.seq, 12);
    assert_eq!(task.priority, "medium", "la prioridad llega con su nombre guardado");
    assert_eq!(task.flow.as_deref(), Some("client"));
    assert_eq!(task.due_at.as_deref(), Some("2026-09-30T00:00:00Z"));
}

/// Lo que guarda la sesión del core, con la forma que manda el servidor.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthResponse {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
    session: Value,
}

#[test]
fn a_login_answer_is_read_whole() {
    let written = fixture("auth_response.json");
    let answer: AuthResponse = reads_every_field(&written);
    let session: Session = reads_every_field(&answer.session);

    assert_eq!(session.username, "ana");
    assert!(session.superadmin && session.must_change_password);
    assert_eq!(session.scopes, ["tasks:write"]);
    assert_eq!((answer.access_token.as_str(), answer.refresh_token.as_str()), ("access", "refresh"));
    assert_eq!(answer.expires_in, 900);
}

#[test]
fn a_refresh_answer_carries_the_new_pair() {
    let written = fixture("auth_refresh_response.json");
    assert_eq!(keys(&written), BTreeSet::from(["accessToken".to_string(), "refreshToken".to_string()]));
}

#[test]
fn an_organization_is_read_whole() {
    let org: Organization = reads_every_field(&fixture("organization.json"));

    assert_eq!(org.role, "admin");
    assert_eq!(org.timezone, "America/Mexico_City");
    assert!(org.done_needs_subtasks_done);
}

/// El árbol se lee entero **en cada nivel**: el espacio, sus carpetas (también
/// las de dentro), sus listas y su gente.
#[test]
fn a_space_tree_is_read_whole_at_every_level() {
    let written = fixture("space_tree.json");
    let space: SpaceTree = reads_every_field(&written);
    let rewritten = serde_json::to_value(&space).unwrap();

    for pointer in ["/folders/0", "/folders/0/folders/0", "/folders/0/lists/0", "/lists/0", "/people/0"] {
        let (server, core) = (written.pointer(pointer).unwrap(), rewritten.pointer(pointer).unwrap());
        let unknown: Vec<_> = keys(server).difference(&keys(core)).cloned().collect();
        assert!(unknown.is_empty(), "en {pointer} el core no lee: {unknown:?}");
    }
    assert!(space.is_general());
    assert_eq!(space.folders[0].lists[0].open_count, 6);
    assert_eq!(space.people[0].name.as_deref(), Some("Ana Pérez"));
}

/// El detalle de una tarea se lee entero, también lo de dentro.
///
/// Roturas que atrapa: un campo que el servidor manda y el core no lee, en la
/// tarea o en cualquiera de sus comentarios, subtareas, adjuntos o enlaces de
/// git; y leer `ref` (palabra reservada en Rust) con otro nombre.
#[test]
fn a_task_detail_is_read_whole() {
    let detail: TaskDetail = reads_every_field(&fixture("task_detail.json"));

    assert_eq!(detail.task.seq, 12);
    assert_eq!(detail.reference.as_deref(), Some("acme-7"));
    assert_eq!(detail.blocked_by[0].reference.as_deref(), Some("command-and-control-9"));
    assert_eq!(detail.comments[0].attachments[0].file_name, "captura.png");
    assert_eq!(detail.comments[0].agent.as_ref().and_then(|agent| agent.name.as_deref()), Some("foundry-ana"));
    assert_eq!(detail.git.unwrap().commits[0].released_in.as_ref().unwrap().tag, "v1.33.0");
    assert_eq!((detail.agents[0].name.as_str(), detail.agents[0].owner_name.as_str()), ("foundry-ana", "Ana Pérez"));
    assert_eq!(detail.outbound_messages[0].request_code, "req-7k2m9x");
    assert_eq!(detail.outbound_messages[0].approved_by, "Ana Pérez");
    assert_eq!(detail.outbound_messages[0].sent_url.as_deref(), Some("https://3.basecamp.com/1/buckets/2/messages/9#__recording_10"));
}

/// Go escribe `null` donde una lista no se creó, y el core lo lee como vacía.
///
/// Rotura que atrapa: que una tarea sin etiquetas ni comentarios no se pueda
/// abrir («invalid type: null, expected a sequence»).
#[test]
fn a_task_with_empty_lists_written_as_null_is_read() {
    let mut written = fixture("task_detail.json");
    for key in ["tags", "assignees", "agents", "comments", "attachments", "subtasks", "blockedBy", "decisions", "outboundMessages"] {
        written[key] = Value::Null;
    }
    let detail: TaskDetail = serde_json::from_value(written).expect("un null es una lista vacía");
    assert!(detail.tags.is_empty() && detail.comments.is_empty() && detail.blocked_by.is_empty() && detail.agents.is_empty() && detail.outbound_messages.is_empty());
}

#[derive(Deserialize)]
struct Transition {
    flow: String,
    from: String,
    to: String,
    allowed: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FlowOwner {
    project_id: String,
    visibility: String,
    flow: String,
}

#[derive(Deserialize)]
struct PriorityName {
    stored: String,
    wire: String,
}

/// Las dos máquinas de estados del core son las del servidor, par por par.
///
/// Roturas que atrapa: dejar pasar en el flujo del cliente `pendiente →
/// resuelta` (el servidor contesta 409); tratar una tarea interna con la
/// máquina estricta (botones que no hacen nada: así se murió el check de las
/// subtareas); no entender `open` y `done`.
#[test]
fn the_state_machines_are_the_servers() {
    let written = fixture("state_machines.json");
    let transitions: Vec<Transition> = serde_json::from_value(written["transitions"].clone()).unwrap();
    assert_eq!(transitions.len(), 72, "dos máquinas, seis nombres de estado");

    for t in transitions {
        let ours = can_transition(Flow::named(&t.flow), &t.from, &t.to);
        assert_eq!(ours, t.allowed, "{}: {} → {}", t.flow, t.from, t.to);
    }
}

#[derive(Deserialize)]
struct SubtaskBlock {
    from: String,
    to: String,
    open: i64,
    blocked: bool,
}

/// La regla de las subtareas abiertas es la del servidor, caso por caso.
///
/// Roturas que atrapa: dejar terminar o cerrar con subtareas abiertas (el
/// servidor contesta 409 y la pantalla lo habría ofrecido); impedir reabrir, o
/// quedarse en la columna en la que ya se está; bloquear sin ninguna abierta;
/// no entender `open` y `done`.
#[test]
fn open_subtasks_block_what_the_server_blocks() {
    let written = fixture("state_machines.json");
    let blocks: Vec<SubtaskBlock> = serde_json::from_value(written["subtaskBlocks"].clone()).unwrap();
    assert_eq!(blocks.len(), 108, "seis nombres de estado por seis, con cero, una y dos abiertas");
    assert!(blocks.iter().any(|b| b.blocked) && blocks.iter().any(|b| !b.blocked && b.open > 0));

    for b in blocks {
        assert_eq!(open_subtasks_block(&b.from, &b.to, b.open), b.blocked, "{} → {} con {} abiertas", b.from, b.to, b.open);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VerdictBlock {
    from: String,
    to: String,
    piece: bool,
    clean: bool,
    in_person: bool,
    blocked: bool,
}

/// La puerta del veredicto limpio es la del servidor, caso por caso
/// (command-and-control-606, fase 3).
///
/// Roturas que atrapa: dejar terminar o cerrar una pieza sin veredicto
/// limpio; no dejar que una persona en persona la descarte (cerrar), o
/// dejarla darla por hecha; pedírselo a una tarea que no es pieza, o a una que
/// ya lo tiene; impedir reabrir, o quedarse donde se está; no entender `open`
/// y `done`.
#[test]
fn open_pieces_need_a_clean_verdict() {
    let written = fixture("state_machines.json");
    let blocks: Vec<VerdictBlock> = serde_json::from_value(written["verdictBlocks"].clone()).unwrap();
    assert_eq!(blocks.len(), 288, "seis nombres de estado por seis, pieza o no, limpio o no, en persona o no");
    assert!(blocks.iter().any(|b| b.blocked) && blocks.iter().any(|b| !b.blocked && b.piece && !b.clean));
    assert!(blocks.iter().any(|b| b.blocked && b.in_person), "en persona también se para algo: dar por hecha sin veredicto");

    for b in blocks {
        assert_eq!(
            clean_verdict_block(&b.from, &b.to, b.piece, b.clean, b.in_person),
            b.blocked,
            "{} → {}, pieza {}, limpio {}, en persona {}",
            b.from,
            b.to,
            b.piece,
            b.clean,
            b.in_person
        );
    }
}

/// A quién le toca cada máquina.
///
/// Rotura que atrapa: darle la del cliente a una tarea interna que vive en la
/// lista de un cliente, o la interna a una que el cliente ve.
#[test]
fn each_task_gets_the_machine_the_server_gives_it() {
    let written = fixture("state_machines.json");
    let owners: Vec<FlowOwner> = serde_json::from_value(written["flows"].clone()).unwrap();
    assert_eq!(owners.len(), 6);

    for o in owners {
        assert_eq!(
            flow_for(&o.project_id, &o.visibility),
            Flow::named(&o.flow),
            "proyecto «{}», visibilidad «{}»",
            o.project_id,
            o.visibility
        );
    }
}

/// La prioridad tiene un solo nombre en el core: el que habla la API.
///
/// Rotura que atrapa: mandar o comparar `medium`, el nombre guardado, que es
/// como convivieron dos nombres para la misma prioridad (#83).
#[test]
fn a_priority_has_the_name_the_api_speaks() {
    let written = fixture("state_machines.json");
    let names: Vec<PriorityName> = serde_json::from_value(written["priorities"].clone()).unwrap();
    assert_eq!(names.len(), 5);

    for name in names {
        assert_eq!(canonical_priority(&name.stored), name.wire);
        assert_eq!(canonical_priority(&name.wire), name.wire);
    }
}

/// La marca de un documento se lee entera.
///
/// De una pestaña y de una decisión el core lee lo que hace falta para
/// leerlas y, de la pestaña, la versión de su texto (para guardarla); lo
/// demás se nombra aquí campo por campo.
///
/// Rotura que atrapa: renombrar en Go el cuerpo, la clave de la pestaña o
/// quién dejó sin efecto una decisión, y que la pantalla salga vacía o enseñe
/// como vigente lo que ya no lo es.
#[test]
fn a_doc_tab_and_a_decision_are_read_for_reading() {
    let tab: DocTab =
        reads_every_field_but(&fixture("doc_tab.json"), &["id", "createdAt", "docId", "updatedBy"]);
    // Sus títulos con identidad: a ellos llega un enlace a una sección.
    assert_eq!((tab.sections[0].id.as_str(), tab.sections[0].heading.as_str(), tab.sections[0].level, tab.sections[0].index), ("s1", "Desplegar", 2, 0));
    // Y las decisiones que la sostienen, con el nodo donde vive su registro.
    let decision = &tab.sections[0].decisions[0];
    assert_eq!((decision.owner_kind.as_deref(), decision.owner_id.as_deref()), (Some("space"), Some("s1")));
    assert_eq!(tab.key, "runbook");
    // Con qué se guarda sin pisar a nadie: si Go lo renombra, todo guardado
    // saldría sin versión y el servidor lo rechazaría.
    assert_eq!(tab.body_hash.as_deref(), Some("abc123"));
    assert!(tab.body.starts_with("## Desplegar"));
    assert_eq!(tab.updated_by_name.as_deref(), Some("Ana Pérez"));

    let decision: DocDecision = reads_every_field_but(
        &fixture("doc_decision.json"),
        &[
            "createdAt", "updatedAt", "docId", "authorId", "origin", "originTaskId", "sourceUrl", "sourceAuthor", "via",
            "supersedesId",
        ],
    );
    assert_eq!(decision.title, "La interfaz se construye con GPUI Kit");
    assert_eq!(decision.superseded_by_id.as_deref(), Some("dec2"));
    assert_eq!(decision.decided_at, "2026-09-30T00:00:00Z");
}

/// Del documento en sí se lee su cabecera: quién responde de él, cuándo se
/// revisó, si hay una revisión pedida, la línea fijada y si está sin
/// revisar. Lo demás (de qué nodo es, quién lo tocó) se nombra.
///
/// Roturas que atrapa: `maintainerName`, `reviewedAt`, `reviewRequestedAt`
/// o `stale` renombrados en Go, y una cabecera que dice «sin responsable»
/// o «nunca revisado» de un documento que tiene las dos cosas.
#[test]
fn a_doc_is_read_for_its_header() {
    let doc: DocInfo = reads_every_field_but(
        &fixture("doc.json"),
        &["createdAt", "orgId", "ownerKind", "ownerId", "body", "updatedBy", "updatedByName", "reviewedBy", "reviewRequestedBy", "changesRequestedBy"],
    );
    assert_eq!((doc.maintainer_id.as_deref(), doc.maintainer_name.as_deref()), (Some("u1"), Some("Ana Pérez")));
    assert_eq!(doc.reviewed_at.as_deref(), Some("2026-09-30T00:00:00Z"));
    assert_eq!(doc.review_requested_by_name.as_deref(), Some("Luis Gil"));
    assert_eq!(doc.review_request_note.as_deref(), Some("Cambié el runbook"));
    assert_eq!(doc.changes_requested_by_name.as_deref(), Some("Luis Gil"));
    assert_eq!(doc.changes_request_note.as_deref(), Some("Falta el paso del DNS"));
    assert!(doc.stale);
}

/// Una página abierta se lee con lo que se pinta de ella: su texto, sus
/// migas, sus hijas (la misma fila que la lista de páginas) y lo que la
/// enlaza, la versión de su texto, con la que se guarda, y sus secciones
/// con identidad, a las que llega un enlace.
///
/// Roturas que atrapa: `parentId`, `breadcrumb`, `children` o
/// `referencedFrom` renombrados en Go (el árbol sale plano, o la página sin
/// migas ni hijas, sin que nada falle); un campo nuevo de la fila del árbol
/// que el core no lee.
#[test]
fn a_doc_page_is_read_with_its_trail_its_children_and_what_links_to_it() {
    let view: DocPageView = reads_every_field_but(
        &fixture("doc_page_view.json"),
        &[
            "orgId", "page.createdAt", "page.docId", "page.orgId", "page.rank", "page.updatedBy", "page.deletedAt",
        ],
    );
    assert_eq!((view.page.id.as_str(), view.page.parent_id.as_deref()), ("p2", Some("p1")));
    assert!(view.page.body.starts_with("## Qué es"));
    assert_eq!(view.page.body_hash.as_deref(), Some("abc123"));
    assert_eq!(view.breadcrumb[0].title, "Arquitectura");
    assert_eq!(view.page.sections[0].id, "s1");
    let child = &view.children[0];
    assert_eq!((child.id.as_str(), child.parent_id.as_deref(), child.has_body, child.subpages), ("p3", Some("p2"), true, 2));
    assert_eq!(view.referenced_from[0].place.as_deref(), Some("runbook"));
    assert!(view.referenced_from[0].link.ends_with("tab=runbook"));
    assert_eq!(view.changes_requested.as_ref().map(|asked| asked.note.as_str()), Some("Falta el paso del DNS"));
}

/// Rotura que atrapa: un campo que el servidor manda y el core no lee (la
/// línea fijada sobre el tablero, cuántas páginas tiene).
#[test]
fn a_doc_mark_is_read_whole() {
    let mark: DocMark = reads_every_field(&fixture("doc_mark.json"));
    assert!(mark.written);
    assert_eq!(mark.pages, Some(3));
    assert_eq!(mark.changes_requested.as_ref().and_then(|asked| asked.by_name.as_deref()), Some("Luis Gil"));
}

/// Una línea de un canal y una de un directo se leen enteras, con su cita y
/// sus reacciones dentro.
///
/// Roturas que atrapa: `authorName`, `replyTo`, `reactions`, `mine`, `names`
/// o `gone` renombrados en Go (el mensaje saldría sin firma, sin su cita o
/// sin sus reacciones, y nada fallaría); un campo nuevo del mensaje que el
/// core todavía no lee.
#[test]
fn a_channel_line_and_a_direct_line_are_read_whole() {
    let line: ChatMessage = reads_every_field(&fixture("chat_message_response.json"));
    assert_eq!((line.id.as_str(), line.author_name.as_str(), line.kind.as_str()), ("m2", "Luis Mora", "user"));
    assert_eq!(line.via.as_deref(), Some("mcp"));
    assert_eq!(line.agent.as_ref().map(|agent| agent.name.as_str()), Some("foundry-luis"));
    assert_eq!((line.created_at.as_str(), line.updated_at.as_str()), ("2026-09-30T00:00:00Z", "2026-09-30T00:05:00Z"));
    let reaction = &line.reactions[0];
    assert_eq!((reaction.emoji.as_str(), reaction.count, reaction.mine), ("👍", 2, true));
    assert_eq!(reaction.names, ["Ana Pérez", "Luis Mora"]);
    let quote = line.reply_to.as_ref().unwrap();
    assert_eq!((quote.id.as_str(), quote.author_name.as_str(), quote.body.as_str(), quote.gone), ("m1", "Ana Pérez", "¿sale mañana?", true));
    assert_eq!(quote.agent.as_ref().map(|agent| agent.name.as_str()), Some("foundry-ana"));

    let direct: DmMessage = reads_every_field(&fixture("dm_message_response.json"));
    assert_eq!((direct.conversation_id.as_str(), direct.author_user_id.as_str(), direct.author_name.as_str()), ("c1", "u2", "Luis Mora"));
    assert_eq!(direct.reactions[0].names, ["Ana Pérez"]);
    let direct_quote = direct.reply_to.as_ref().unwrap();
    assert_eq!(direct_quote.author_name, "Ana Pérez");
    assert!(direct_quote.gone);
    assert_eq!(direct.agent.map(|agent| agent.name), Some("foundry-luis".to_string()));
}

#[test]
fn older_payloads_without_display_name_fields_still_parse_and_fall_back() {
    let legacy_dm: DmSummary = serde_json::from_str(r#"{"conversationId":"c1","orgId":"o1","userId":"u2","username":"luis","unread":1}"#).unwrap();
    assert_eq!(legacy_dm.name, None);
    assert_eq!(legacy_dm.shown_name(), "luis");

    let blank_name_dm: DmSummary =
        serde_json::from_str(r#"{"conversationId":"c1","orgId":"o1","userId":"u2","username":"luis","name":"   ","unread":0}"#).unwrap();
    assert_eq!(blank_name_dm.shown_name(), "luis");

    let legacy_chat: ChatMessage = serde_json::from_str(
        r#"{"id":"m1","spaceId":"s1","authorUserId":"u2","body":"hello","createdAt":"2026-09-30T00:00:00Z","updatedAt":"2026-09-30T00:00:00Z"}"#,
    )
    .unwrap();
    assert_eq!(legacy_chat.author_name, "");

    let legacy_direct_msg: DmMessage = serde_json::from_str(
        r#"{"id":"d1","conversationId":"c1","authorUserId":"u2","body":"hello","createdAt":"2026-09-30T00:00:00Z","updatedAt":"2026-09-30T00:00:00Z"}"#,
    )
    .unwrap();
    assert_eq!(legacy_direct_msg.author_name, "");
}

/// Lo que pinta la lista de comunicación se lee entero: la última línea de
/// un canal, lo que tiene sin leer, una conversación privada, a quién se le
/// puede escribir y el aviso de que el otro leyó.
///
/// Roturas que atrapa: `kind` de la última línea renombrado (una línea del
/// sistema saldría firmada por quien la provocó); `lastBody`, `lastAuthorId`
/// u `otherReadAt` renombrados (la fila de un directo sin su adelanto o sin
/// sus palomitas); `lastSeenAt` de una persona que el core no lee (nadie
/// saldría «activo»); `at` del aviso de lectura.
#[test]
fn what_the_conversation_list_paints_is_read_whole() {
    let latest: ChatLatest = reads_every_field(&fixture("chat_latest.json"));
    assert!(latest.is_system());
    assert_eq!((latest.author_user_id.as_str(), latest.author_name.as_str(), latest.body.as_str()), ("u2", "Luis Mora", "Grabación lista"));
    assert_eq!(latest.created_at, "2026-09-30T00:00:00Z");

    let unread: ChatUnread = reads_every_field(&fixture("chat_unread.json"));
    assert_eq!((unread.space_id.as_str(), unread.count), ("e8bd6d46-a9ab-494e-ac29-de84d80a55f4", 4));

    let direct: DmSummary = reads_every_field(&fixture("dm_summary.json"));
    assert_eq!((direct.conversation_id.as_str(), direct.org_id.as_str()), ("c1", "35d32154-922f-47dc-a6d9-051d4e78ae8a"));
    assert_eq!((direct.user_id.as_str(), direct.username.as_str(), direct.unread), ("u2", "luis", 2));
    assert_eq!(direct.shown_name(), "Luis Mora");
    assert_eq!(direct.last_body.as_deref(), Some("¿quedamos mañana?"));
    assert_eq!(direct.last_author_id.as_deref(), Some("u2"));
    assert_eq!(direct.other_read_at.as_deref(), Some("2026-09-30T00:00:00Z"));
    assert_eq!(direct.last_seen_at.as_deref(), Some("2026-09-30T00:00:00Z"));

    let person: Person = reads_every_field(&fixture("user_summary.json"));
    assert_eq!((person.id.as_str(), person.shown_name()), ("u2", "Luis Mora"));
    assert_eq!(person.last_seen_at.as_deref(), Some("2026-09-30T00:00:00Z"));

    let read: DmReadEvent = reads_every_field(&fixture("dm_read_event.json"));
    assert_eq!((read.conversation_id.as_str(), read.user_id.as_str(), read.at.as_str()), ("c1", "u2", "2026-09-30T00:00:00Z"));

    let arrived: PresenceChangedEvent = reads_every_field(&fixture("presence_changed_event.json"));
    assert_eq!((arrived.user_id.as_str(), arrived.last_seen_at.as_str()), ("u2", "2026-09-30T00:00:00Z"));
}

/// A private group: its row, a line of cac and who is in it.
///
/// Breakages it catches: `kind`, `memberCount` or `lastAuthorName` renamed in
/// Go (the row would be read as a pair, or without who spoke); `event` or its
/// parts (a line of cac without words); `owner` (nobody could remove anybody).
#[test]
fn a_group_is_read_whole() {
    let row: DmSummary = reads_every_field(&fixture("dm_group_summary.json"));
    assert!(row.is_group());
    assert_eq!((row.shown_name(), row.member_count, row.last_author_name.as_deref()), ("Mudanza", 3, Some("Luis Mora")));

    let line: DmMessage = reads_every_field(&fixture("dm_group_line.json"));
    assert_eq!(line.kind, cac_core::SYSTEM_KIND);
    let event = line.event.unwrap();
    assert_eq!((event.action.as_str(), event.name.as_str(), event.previous_name.as_str()), ("renamed", "Mudanza", "Plan"));
    assert_eq!((event.people[0].id.as_str(), event.people[0].name.as_str()), ("u1", "Ana Pérez"));

    let group: GroupInfo = reads_every_field(&fixture("dm_group_info.json"));
    assert_eq!((group.conversation_id.as_str(), group.name.as_str(), group.kind.as_str()), ("g1", "Mudanza", "group"));
    let member = &group.members[0];
    assert_eq!((member.user_id.as_str(), member.name.as_str(), member.added_by_id.as_str(), member.owner), ("u2", "Luis Mora", "u2", true));
    assert_eq!((member.joined_at.as_str(), member.last_read_at.as_deref()), ("2026-09-30T00:00:00Z", Some("2026-09-30T00:00:00Z")));
}

/// What the server published of a group, event by event. `agentName` and, of a
/// change, what it was are not read: the list is asked for again.
///
/// Breakages it catches: `conversationId` renamed in any of them (the event
/// would move nothing); `groupName` in a message (a notice without the group);
/// an event the core does not know.
#[test]
fn the_events_of_a_group_are_read_whole() {
    let written = fixture("dm_group_events.json");
    assert_eq!(keys(&written), ["changed", "message", "reaction", "read", "removed"].map(|what| format!("dm-group:{what}")).into());

    let message: DmMessageEvent = reads_every_field_but(&written["dm-group:message"], &["agentName"]);
    assert_eq!((message.conversation_id.as_str(), message.message_id.as_str(), message.actor_id.as_str()), ("g1", "m1", "u-ana"));
    assert_eq!((message.author_name.as_str(), message.group_name.as_str(), message.edited), ("ana", "Mudanza", false));
    let read: DmReadEvent = reads_every_field(&written["dm-group:read"]);
    assert_eq!((read.conversation_id.as_str(), read.user_id.as_str(), read.at.as_str()), ("g1", "u-ana", "2026-09-30T00:00:00Z"));
    for what in ["changed", "reaction", "removed"] {
        assert_eq!(written[format!("dm-group:{what}")]["conversationId"], "g1", "{what}");
    }
}

/// Lo que contesta subir un fichero a un canal o a un directo se lee entero:
/// su ruta es la que se cita en el mensaje, y su nombre y su tipo dicen
/// cómo.
///
/// Roturas que atrapa: `url` o `fileName` renombrados en Go (el fichero se
/// subiría y el mensaje saldría sin él); `contentType` renombrado (una
/// captura citada como enlace en vez de como imagen).
#[test]
fn a_file_uploaded_to_a_conversation_is_read_whole() {
    let shot: cac_core::ChatFile = reads_every_field(&fixture("chat_attachment.json"));
    assert_eq!((shot.id.as_str(), shot.file_name.as_str(), shot.content_type.as_deref()), ("f1", "captura [final].png", Some("image/png")));
    assert_eq!(shot.url, "/api/v1/task-spaces/e8bd6d46-a9ab-494e-ac29-de84d80a55f4/chat/attachments/f1/raw");
    let notes: cac_core::ChatFile = reads_every_field(&fixture("dm_attachment.json"));
    assert_eq!((notes.conversation_id.as_str(), notes.url.as_str(), notes.bytes), ("c1", "/api/v1/dm/c1/attachments/f2/raw", Some(4096)));
}

/// La bandeja de la campana, entera: cada aviso con su clase, su enlace, si
/// lo escribió un agente y su conversación, y la cuenta por conversación.
/// `updatedAt` no se lee: la bandeja no se edita, sólo se marca leída.
///
/// Rotura que atrapa: que en Go se renombre `groupKey`, `readAt`, `via` o
/// los campos de la cuenta y el panel pliegue mal, enseñe leído lo que no o
/// cuente lo cargado, sin que nada falle.
#[test]
fn the_inbox_is_read_whole() {
    let feed: InboxFeed = reads_every_field_but(&fixture("notification_feed.json"), &["items[0].updatedAt"]);
    let item = &feed.items[0];
    assert_eq!((item.kind.as_str(), item.via.as_deref(), item.group_key.as_deref()), ("chat:mention", Some("mcp"), Some("chat:e8bd6d46-a9ab-494e-ac29-de84d80a55f4")));
    assert!(item.read_at.is_some());
    assert_eq!((feed.unread, feed.groups[0].total, feed.groups[0].unread), (3, 5, 3));
}

/// La voz: el pase de un canal (con la mudanza), el de una reunión, y el
/// timbre que entra, enteros. Roturas que atrapa: un campo renombrado en Go
/// que el core deja de leer —una mudanza que no se sigue, un timbre sin
/// organización que te lleva a la que no es—.
#[test]
fn voice_entries_and_rings_are_read_whole() {
    let channel: VoiceToken = reads_every_field(&fixture("voice_token_response.json"));
    assert_eq!(channel.moved_to.unwrap().invite_id, "inv1");
    assert_eq!((channel.org_id.as_str(), channel.session_id.as_str()), ("35d32154-922f-47dc-a6d9-051d4e78ae8a", "cs1"));

    let meeting: MeetToken = reads_every_field(&fixture("meet_token_response.json"));
    assert_eq!((meeting.invite_id.as_str(), meeting.space_id.as_deref()), ("inv1", Some("p1")));

    let ring: IncomingRing = reads_every_field(&fixture("voice_ring.json"));
    assert_eq!((ring.from.id.as_str(), ring.org_id.as_str(), ring.invite_id.as_deref()), ("u2", "35d32154-922f-47dc-a6d9-051d4e78ae8a", Some("p2")));
    assert_eq!(ring.expires_at, "2026-09-30T00:00:00Z");

    // La cancelación sólo se lee por `from`: quien llamaba, o quien rechaza.
    assert!(keys(&fixture("voice_ring_cancel.json")).contains("from"));
    // Y el rechazo, por quién llamaba y a qué sala (canal o reunión).
    let declined = keys(&fixture("voice_ring_declined.json"));
    assert!(["from", "spaceId", "inviteId"].iter().all(|key| declined.contains(*key)));
}

/// Lo que el servidor escribe de las respuestas a una página compartida (con
/// todos los campos puestos) lo lee el core sin dejar ninguno: los puntos con
/// sus hilos y consenso, la espera, el enlace con su modo y sus cuentas, el de
/// la lista de la organización y el punto de fuera.
///
/// Roturas que atrapa: un campo renombrado o nuevo en Go que el core no lee
/// (`responderCount`, `lastResponseAt`, `appliedSha`, `baseHashStale`…); un
/// cambio de tipo; el destino y el sha, que sólo ve un miembro, perdidos.
#[test]
fn the_answers_to_a_shared_page_are_read_whole() {
    use cac_core::{DocShare, MemberPoints, OrgDocShare, PointWait, PublicPoint};
    let wire = fixture("doc_point_wire.json");
    let points: MemberPoints = reads_every_field(&wire["points"]);
    assert_eq!((points.cursor, points.points[0].applied_sha.as_str(), points.points[0].target.as_deref()), (7, "abc123", Some("docs/guide.md#install")));
    assert_eq!(points.points[0].consensus.counts["B"], 2);
    assert!(points.points[0].messages[0].author.external && points.points[0].messages[0].base_hash_stale);
    let files = points.points[0].messages[0].files();
    assert_eq!(files.iter().map(|f| (f.file_name.as_str(), f.url.as_str())).collect::<Vec<_>>(), [("foto.png", "/api/v1/doc-point-messages/m1/attachments/0"), ("plano.pdf", "/api/v1/doc-point-messages/m1/attachments/1")]);
    let wait: PointWait = reads_every_field(&wire["wait"]);
    assert!(wait.new && wait.points.is_some());
    let share: DocShare = reads_every_field(&wire["share"]);
    assert_eq!((share.mode.as_str(), share.roster.len(), share.task_id.as_deref(), share.response_count, share.responder_count), ("respond", 2, Some("t1"), 3, 2));
    assert!(share.accepts_answers());
    let org: OrgDocShare = reads_every_field(&wire["orgShare"]);
    assert_eq!((org.audience.as_str(), org.sees.as_str(), org.responder_count), ("Equipo de ejemplo", "link", 2));
    let public: PublicPoint = reads_every_field(&wire["publicPoint"]);
    assert_eq!((public.status.as_str(), public.consensus.state.as_str()), ("answered", "disagreement"));
}

/// Un mensaje de un servidor de antes de que cupieran varios ficheros trae
/// sólo `attachment`, sin `url`: se lee, y su fichero es el único.
///
/// Roturas que atrapa: `attachments` o `url` sin `default`; que `files()`
/// ignore el `attachment` de antes.
#[test]
fn an_answer_from_before_several_files_still_has_its_one() {
    let old: cac_core::MemberPointMessage = serde_json::from_value(serde_json::json!({
        "id": "m1", "seq": 1, "kind": "message", "author": { "name": "Ana" }, "createdAt": "2026-11-20T10:00:00Z",
        "attachment": { "fileName": "viejo.pdf", "contentType": "application/pdf", "bytes": 3 }
    }))
    .unwrap();
    assert_eq!(old.files().iter().map(|f| f.file_name.as_str()).collect::<Vec<_>>(), ["viejo.pdf"]);
}

/// Un enlace de antes (sin ninguno de los campos nuevos) se lee, y es de
/// leer: no contesta.
///
/// Roturas que atrapa: un campo nuevo sin `default` (la lista de enlaces de
/// un servidor que aún no lo manda no se abriría); que un enlace sin modo deje
/// contestar.
#[test]
fn a_share_from_before_the_answers_is_read_and_only_reads() {
    let old: cac_core::DocShare = serde_json::from_value(serde_json::json!({ "id": "s1", "pageId": "p1", "expiresAt": "2026-12-24T15:00:00Z", "createdBy": "u1", "createdByName": "Ana Ruiz", "link": "s1.firma" })).unwrap();
    assert!(!old.accepts_answers());
    assert_eq!((old.roster.len(), old.response_count, old.task_id), (0, 0, None));
}

#[test]
fn a_page_coverage_is_read_whole() {
    let coverage: DocCoverage = reads_every_field(&fixture("doc_coverage.json"));

    assert_eq!(coverage.sections[0].tasks[0].rel, "satisfies");
    assert!(coverage.sections[1].tasks.is_empty());

    let detail: TaskDetail = reads_every_field(&fixture("task_detail.json"));
    assert_eq!((detail.links[0].rel.as_str(), detail.links[0].changed), ("satisfies", true));
    assert!(detail.links[1].inherited && detail.links[1].removed);
}
