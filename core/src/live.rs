//! «En vivo», arriba del resumen (command-and-control-670).
//!
//! Dos cosas, para ver que se está trabajando sin abrir cada tarea:
//!
//! - **Fijados**: lo que alguien fijó en un espacio de la organización —una
//!   página de avance, una tarea, una lista, una meta— con cómo va: la última
//!   edición y la primera sección de una página, las tareas por estado de una
//!   lista o meta, el último «dónde quedó».
//! - **Trabajando ahora**: las tareas reclamadas por una sesión con el plazo
//!   vivo. El servidor sólo las manda vivas, pero un plazo vence sin evento:
//!   la vista descarta las que ya vencieron al pintarse.
//!
//! El panel no sondea: se relee con los eventos de tareas (un reclamo es un
//! `task:update`) y con `pin:changed` (un pin nuevo o quitado, o una página
//! fijada que se guardó).

use chrono::{DateTime, TimeZone, Utc};
use serde::Deserialize;

use crate::inbox::time_ago;
use crate::texts::{text, text_with, Locale};

/// Cuántos de cada parte se enseñan.
const SHOWN_PINS: usize = 8;
const SHOWN_WORKING: usize = 8;
/// Cuánto del «dónde quedó» cabe en una fila: su primera línea, cortada.
const HANDOFF_MAX: usize = 160;

/// Qué se fija. Lo mismo que `domain.PinKind` en el servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "snake_case")]
pub enum PinKind {
    #[default]
    DocPage,
    Task,
    List,
    Goal,
}

impl PinKind {
    pub fn wire(self) -> &'static str {
        match self {
            PinKind::DocPage => "doc_page",
            PinKind::Task => "task",
            PinKind::List => "list",
            PinKind::Goal => "goal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct PinCounts {
    pub open: i64,
    pub in_progress: i64,
    pub done: i64,
}

/// Un pin tal como lo contesta `GET /api/v1/pins` (`domain.PinView`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct Pinned {
    pub id: String,
    pub space_id: String,
    pub space_name: String,
    pub kind: PinKind,
    pub target_id: String,
    pub pinned_by: String,
    pub title: String,
    pub doc_kind: String,
    pub doc_owner: String,
    pub updated_at: Option<String>,
    pub updated_by: String,
    pub excerpt: String,
    #[serde(rename = "ref")]
    pub task_ref: String,
    pub status: String,
    pub counts: Option<PinCounts>,
    pub handoff: String,
    pub handoff_at: Option<String>,
    pub handoff_by: String,
    pub handoff_task: String,
}

/// Una tarea reclamada ahora (`domain.WorkingNow`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct WorkingClaim {
    pub task_id: String,
    #[serde(rename = "ref")]
    pub task_ref: String,
    pub title: String,
    pub space_name: String,
    pub user_name: String,
    pub role: String,
    pub session: String,
    pub claimed_at: Option<String>,
    pub lease_until: Option<String>,
    pub handoff: String,
}

/// Una fila del panel.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct LiveRow {
    pub key: String,
    /// «Página», «Tarea»… o quién trabaja.
    pub label: String,
    pub title: String,
    /// El espacio, la referencia y lo último que pasó.
    pub meta: String,
    /// La primera sección o el último «dónde quedó». Vacío si no hay.
    pub detail: String,
    /// La ruta de la app que la abre (`/tasks?task=…`).
    pub link: String,
    /// Sólo en los fijados: con qué se quita.
    pub pin_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct LiveCard {
    /// Todavía no contestó el servidor.
    pub loading: bool,
    pub title: String,
    pub pinned_title: String,
    pub pinned_empty: String,
    pub working_title: String,
    pub working_empty: String,
    pub unpin: String,
    pub pinned: Vec<LiveRow>,
    pub working: Vec<LiveRow>,
}

/// La ruta que abre lo fijado: una página por su documento, una tarea por su
/// id, una lista por su nodo y una meta en su pantalla.
pub fn pin_link(pin: &Pinned) -> String {
    match pin.kind {
        PinKind::DocPage => format!("/tasks?doc={}:{}&page={}", pin.doc_kind, pin.doc_owner, pin.target_id),
        PinKind::Task => format!("/tasks?task={}", pin.target_id),
        PinKind::List => format!("/tasks?doc=list:{}", pin.target_id),
        PinKind::Goal => format!("/goals?goal={}", pin.target_id),
    }
}

/// El pin de algo entre los leídos, si está fijado en algún espacio.
pub fn pin_id_for(pins: &[Pinned], kind: PinKind, target_id: &str) -> Option<String> {
    pins.iter().find(|pin| pin.kind == kind && pin.target_id == target_id).map(|pin| pin.id.clone())
}

/// La primera línea de un «dónde quedó», sin marcas de lista, cortada.
pub fn handoff_line(handoff: &str) -> String {
    let line = handoff.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let line = line.trim_start_matches(['-', '*', ' ']).trim();
    if line.chars().count() > HANDOFF_MAX {
        let cut: String = line.chars().take(HANDOFF_MAX - 1).collect();
        format!("{}…", cut.trim_end())
    } else {
        line.to_string()
    }
}

/// A task's state, said: with the name it is stored under or the app's.
pub fn status_label(locale: Locale, raw: &str) -> String {
    match raw {
        "pending" | "open" => text(locale, "work:status.open"),
        "in_progress" => text(locale, "work:status.in_progress"),
        "resolved" | "done" => text(locale, "work:status.done"),
        "closed" => text(locale, "work:status.closed"),
        other => other.to_string(),
    }
}

fn joined(parts: &[String]) -> String {
    parts.iter().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
}

fn pinned_row<Z: TimeZone>(pin: &Pinned, now: &DateTime<Z>, locale: Locale) -> LiveRow {
    let mut meta = vec![pin.space_name.clone()];
    let mut detail = String::new();
    match pin.kind {
        PinKind::DocPage => {
            if let Some(at) = &pin.updated_at {
                let when = time_ago(at, now, locale);
                meta.push(if pin.updated_by.is_empty() {
                    when
                } else {
                    text_with(locale, "common:admin.live.editedBy", &[("name", &pin.updated_by), ("when", &when)])
                });
            }
            detail = pin.excerpt.clone();
        }
        PinKind::Task => {
            meta.push(pin.task_ref.clone());
            meta.push(status_label(locale, &pin.status));
            detail = handoff_line(&pin.handoff);
        }
        PinKind::List | PinKind::Goal => {
            let counts = pin.counts.unwrap_or_default();
            meta.push(text_with(
                locale,
                "common:admin.live.counts",
                &[("open", &counts.open.to_string()), ("inProgress", &counts.in_progress.to_string()), ("done", &counts.done.to_string())],
            ));
            let line = handoff_line(&pin.handoff);
            if !line.is_empty() {
                detail = if pin.handoff_task.is_empty() { line } else { format!("{}: {line}", pin.handoff_task) };
            }
        }
    }
    LiveRow {
        key: format!("pin-{}", pin.id),
        label: text(locale, &format!("common:admin.live.kind.{}", pin.kind.wire())),
        title: pin.title.clone(),
        meta: joined(&meta),
        detail,
        link: pin_link(pin),
        pin_id: Some(pin.id.clone()),
    }
}

/// Quién: «agente de José (builder)» si lo tiene una sesión con papel.
fn holder(claim: &WorkingClaim, locale: Locale) -> String {
    match (claim.session.is_empty(), claim.role.is_empty()) {
        (true, _) => claim.user_name.clone(),
        (false, true) => text_with(locale, "work:goals.holder.agent", &[("name", &claim.user_name)]),
        (false, false) => text_with(locale, "work:goals.holder.agentRole", &[("name", &claim.user_name), ("role", &claim.role)]),
    }
}

fn expired<Z: TimeZone>(claim: &WorkingClaim, now: &DateTime<Z>) -> bool {
    claim
        .lease_until
        .as_deref()
        .and_then(|until| DateTime::parse_from_rfc3339(until).ok())
        .is_some_and(|until| until.with_timezone(&Utc) < now.with_timezone(&Utc))
}

fn working_row<Z: TimeZone>(claim: &WorkingClaim, now: &DateTime<Z>, locale: Locale) -> LiveRow {
    let since = claim
        .claimed_at
        .as_deref()
        .map(|at| text_with(locale, "common:admin.live.since", &[("when", &time_ago(at, now, locale))]))
        .unwrap_or_default();
    LiveRow {
        key: format!("working-{}", claim.task_id),
        label: holder(claim, locale),
        title: claim.title.clone(),
        meta: joined(&[claim.space_name.clone(), claim.task_ref.clone(), since]),
        detail: handoff_line(&claim.handoff),
        link: format!("/tasks?task={}", claim.task_id),
        pin_id: None,
    }
}

/// El panel entero, listo para pintar.
pub fn live_card<Z: TimeZone>(pins: &[Pinned], working: &[WorkingClaim], loaded: bool, now: &DateTime<Z>, locale: Locale) -> LiveCard {
    LiveCard {
        loading: !loaded,
        title: text(locale, "common:admin.live.title"),
        pinned_title: text(locale, "common:admin.live.pinned"),
        pinned_empty: text(locale, "common:admin.live.noPins"),
        working_title: text(locale, "common:admin.live.workingNow"),
        working_empty: text(locale, "common:admin.live.nobodyWorking"),
        unpin: text(locale, "common:admin.live.unpin"),
        pinned: pins.iter().take(SHOWN_PINS).map(|pin| pinned_row(pin, now, locale)).collect(),
        working: working.iter().filter(|claim| !expired(claim, now)).take(SHOWN_WORKING).map(|claim| working_row(claim, now, locale)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-07T12:00:00Z").unwrap().with_timezone(&Utc)
    }

    fn pins() -> Vec<Pinned> {
        serde_json::from_value(serde_json::json!([
            { "id": "p1", "spaceId": "s1", "spaceName": "Producto", "kind": "doc_page", "targetId": "pg1", "title": "Avance",
              "docKind": "space", "docOwner": "s1", "updatedAt": "2026-12-07T11:29:30.123456Z", "updatedBy": "Ana", "excerpt": "Hoy · Salió" },
            { "id": "p2", "spaceId": "s1", "spaceName": "Producto", "kind": "task", "targetId": "t1", "title": "Subir",
              "ref": "prod-2", "status": "in_progress", "handoff": "- Hecho el backend\n- Falta la app" },
            { "id": "p3", "spaceId": "s1", "spaceName": "Producto", "kind": "list", "targetId": "l1", "title": "Sprint",
              "counts": { "open": 3, "inProgress": 1, "done": 2 }, "handoff": "Nuevo", "handoffTask": "prod-2" },
            { "id": "p4", "spaceId": "s1", "spaceName": "Producto", "kind": "goal", "targetId": "g1", "title": "Lanzar" }
        ]))
        .unwrap()
    }

    /// Lo que el servidor contesta se lee entero. Roturas que atrapa: no
    /// leer `ref` (es palabra reservada en Rust y va renombrada); no leer
    /// el tipo en `snake_case`; perder las cuentas de una lista.
    #[test]
    fn the_server_answer_is_read() {
        let pins = pins();
        assert_eq!(pins.iter().map(|pin| pin.kind).collect::<Vec<_>>(), [PinKind::DocPage, PinKind::Task, PinKind::List, PinKind::Goal]);
        assert_eq!(pins[1].task_ref, "prod-2");
        assert_eq!(pins[2].counts, Some(PinCounts { open: 3, in_progress: 1, done: 2 }));
        let claim: WorkingClaim = serde_json::from_value(serde_json::json!({ "taskId": "t1", "ref": "cac-1", "userName": "José" })).unwrap();
        assert_eq!(claim.task_ref, "cac-1");
    }

    /// Cada fijado dice lo suyo y lleva a donde vive. Roturas que atrapa: una
    /// página sin quién la editó ni cuándo; la primera sección perdida; una
    /// tarea sin referencia o con el estado crudo; el handoff entero en vez
    /// de su primera línea, o con la marca de lista; una lista sin sus
    /// cuentas o sin decir de qué tarea es el handoff; el enlace que no abre
    /// cada cosa en su sitio.
    #[test]
    fn each_pin_says_how_it_goes_and_where_it_lives() {
        let card = live_card(&pins(), &[], true, &now(), Locale::Es);
        let rows = &card.pinned;
        assert_eq!(rows[0].label, "Página");
        assert_eq!(rows[0].meta, "Producto · editada por Ana hace 30 minutos");
        assert_eq!(rows[0].detail, "Hoy · Salió");
        assert_eq!(rows[0].link, "/tasks?doc=space:s1&page=pg1");
        assert_eq!(rows[1].meta, "Producto · prod-2 · En curso");
        assert_eq!(rows[1].detail, "Hecho el backend");
        assert_eq!(rows[1].link, "/tasks?task=t1");
        assert_eq!(rows[2].meta, "Producto · 3 abiertas · 1 en curso · 2 hechas");
        assert_eq!(rows[2].detail, "prod-2: Nuevo");
        assert_eq!(rows[2].link, "/tasks?doc=list:l1");
        assert_eq!((rows[3].link.as_str(), rows[3].detail.as_str()), ("/goals?goal=g1", ""));
        assert_eq!(rows[3].pin_id.as_deref(), Some("p4"));
        assert_eq!(pin_id_for(&pins(), PinKind::Task, "t1").as_deref(), Some("p2"));
        assert_eq!(pin_id_for(&pins(), PinKind::List, "t1"), None, "el mismo id con otro tipo no es ese pin");
        assert!(!card.loading);
    }

    /// Quién trabaja ahora. Roturas que atrapa: enseñar un reclamo cuyo plazo
    /// ya venció (vence sin evento); no decir que es un agente ni su papel;
    /// perder desde cuándo.
    #[test]
    fn working_now_names_the_agent_and_drops_expired_leases() {
        let claims: Vec<WorkingClaim> = serde_json::from_value(serde_json::json!([
            { "taskId": "t1", "ref": "cac-1", "title": "Pins", "spaceName": "cac", "userName": "José", "role": "builder", "session": "s1",
              "claimedAt": "2026-12-07T11:00:00Z", "leaseUntil": "2026-12-07T13:00:00Z", "handoff": "Backend hecho" },
            { "taskId": "t2", "ref": "cac-2", "title": "Vieja", "userName": "José", "session": "s2", "leaseUntil": "2026-12-07T11:59:00Z" },
            { "taskId": "t3", "ref": "cac-3", "title": "Sin papel", "userName": "Ana", "session": "s3", "leaseUntil": "2026-12-07T12:30:00Z" }
        ]))
        .unwrap();
        let card = live_card(&[], &claims, true, &now(), Locale::Es);
        let keys: Vec<&str> = card.working.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(keys, ["working-t1", "working-t3"]);
        assert_eq!(card.working[0].label, "agente de José (builder)");
        assert_eq!(card.working[0].meta, "cac · cac-1 · desde hace 1 hora");
        assert_eq!(card.working[0].detail, "Backend hecho");
        assert_eq!(card.working[1].label, "agente de Ana");
        assert_eq!(card.working[0].link, "/tasks?task=t1");
    }

    /// Antes de que conteste se dice «cargando». Roturas que atrapa: decir
    /// «nada fijado» antes de saberlo.
    #[test]
    fn it_says_loading_until_the_server_answered() {
        assert!(live_card(&[], &[], false, &now(), Locale::Es).loading);
    }

    /// Roturas que atrapa: un handoff larguísimo que rompe la fila; uno que
    /// empieza con líneas vacías.
    #[test]
    fn a_handoff_is_its_first_line_cut() {
        assert_eq!(handoff_line("\n\n  * Uno\nDos"), "Uno");
        let long = handoff_line(&"palabra ".repeat(60));
        assert!(long.ends_with('…') && long.chars().count() <= HANDOFF_MAX, "{long}");
    }
}
