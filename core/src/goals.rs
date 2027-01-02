//! Las metas (command-and-control-606): lo que se lee de `GET /goals` y
//! `GET /goals/{id}`, cuánto llevan avanzado y cómo se dice cada estado.
//!
//! Una meta agrupa tareas («piezas») que toman las personas y los agentes.
//! Aquí no se decide nada del servidor —quién puede activar, qué piezas se
//! pueden tomar, el tope—: se lee lo que contesta y se dice con palabras. La
//! única regla propia es **a quién se le ofrece «Activar»**, y es la misma que
//! aplica el servidor (`domain.GoalOwnerInPerson`): sólo su dueño. El servidor
//! la repite y es quien manda; esto sólo evita un botón que contestaría 403.
//!
//! Lo que trae la fase 3 (el último veredicto con su `verdict`, y si la
//! fusionó quien la reclamó) es opcional: se pinta si viene y no estorba si no.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::texts::{text, text_count, text_with, Locale};
use crate::tree::SpaceTree;
use crate::Core;

/// Dónde está cada pieza, contada por estado. Espejo de `domain.GoalProgress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct GoalProgress {
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub pending: i64,
    #[serde(default)]
    pub in_progress: i64,
    #[serde(default)]
    pub resolved: i64,
    #[serde(default)]
    pub closed: i64,
}

impl GoalProgress {
    /// Las que quedan por hacer: ni hechas ni cerradas. Es la cuenta con la
    /// que el servidor se niega a dar por hecha una meta.
    pub fn open(&self) -> i64 {
        self.pending + self.in_progress
    }

    /// De 0 a 100. Una cerrada sin hacerse no avanza la meta: cuenta en el
    /// total y no en lo hecho. Sin piezas, 0 (no hay nada de que presumir).
    pub fn percent(&self) -> u8 {
        if self.total <= 0 {
            return 0;
        }
        ((self.resolved.clamp(0, self.total) * 100) / self.total) as u8
    }
}

/// Una meta, como la lista. Espejo de `domain.GoalSummary`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub id: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub org_id: String,
    #[serde(default)]
    pub space_id: String,
    #[serde(default)]
    pub seq: i64,
    /// `<espacio>-g<N>`.
    #[serde(default, rename = "ref")]
    pub reference: String,
    pub title: String,
    #[serde(default)]
    pub objective: String,
    #[serde(default)]
    pub source_kind: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub done_criterion: String,
    #[serde(default)]
    pub owner_user_id: String,
    #[serde(default)]
    pub owner_name: String,
    /// La página de especificación (`doc` de la meta), si ya hay una.
    #[serde(default)]
    pub spec_page_id: String,
    /// `draft`, `specified`, `active`, `done` o `abandoned`.
    pub status: String,
    #[serde(default)]
    pub budget_usd: f64,
    #[serde(default)]
    pub spent_usd: f64,
    #[serde(default)]
    pub wip_per_reviewer: i64,
    /// El techo de las piezas que se parten con un token: `manual`, `approve`
    /// o `auto`. Lo sube sólo el dueño en persona (command-and-control-621).
    #[serde(default)]
    pub piece_autonomy: String,
    /// Las rutas dentro de las que tiene que caer una pieza para heredar el
    /// techo. Vacío: no hereda ninguna.
    #[serde(default, deserialize_with = "crate::doc_pages::or_empty")]
    pub touch_scope: Vec<String>,
    #[serde(default)]
    pub activated_at: Option<String>,
    #[serde(default)]
    pub closed_at: Option<String>,
    #[serde(default)]
    pub created_by_id: String,
    #[serde(default)]
    pub progress: GoalProgress,
}

/// Quién tiene una pieza y hasta cuándo. Espejo de `domain.TaskClaim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PieceClaim {
    pub user_id: String,
    /// Cómo se llama a la persona (la dueña de la sesión, si es un agente).
    #[serde(default)]
    pub name: String,
    /// Una sesión de agente. Sin ella, la tiene la persona misma.
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub claimed_at: Option<String>,
    #[serde(default)]
    pub lease_until: Option<String>,
}

/// Algo que impide empezar una pieza. Espejo de `domain.TaskBlocker`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PieceBlocker {
    pub id: String,
    #[serde(default, rename = "ref")]
    pub reference: String,
    pub title: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub open: bool,
}

/// Un PR de una pieza. Espejo de `domain.GoalPiecePR`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PiecePr {
    pub number: String,
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub state: String,
    /// Quién la fusionó (su login de GitHub). Lo trae la fase 3.
    #[serde(default)]
    pub merged_by: String,
}

/// Una línea del registro de la meta. Espejo de `domain.GoalEntry`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct GoalEntry {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub goal_id: String,
    pub kind: String,
    #[serde(default)]
    pub body: String,
    /// `PASA` o `FALLA`, en un veredicto. Lo trae la fase 3.
    #[serde(default)]
    pub verdict: String,
    #[serde(default)]
    pub item_id: String,
    #[serde(default)]
    pub decision_id: String,
    #[serde(default)]
    pub usd: Option<f64>,
    #[serde(default)]
    pub author_id: String,
}

/// Una pieza como la enseña la meta. Espejo de `domain.GoalPiece`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct GoalPiece {
    pub id: String,
    #[serde(default, rename = "ref")]
    pub reference: String,
    pub title: String,
    /// `pending`, `in_progress`, `resolved` o `closed`.
    pub status: String,
    /// `manual`, `approve` o `auto`.
    #[serde(default)]
    pub autonomy: String,
    /// Lo que pidió al nacer (`goal`: lo que diga la meta). Vacío en las
    /// piezas viejas, que activar no sube nunca.
    #[serde(default)]
    pub autonomy_requested: String,
    /// Lo que corre el verificador. Con un token se congela en el primer
    /// reclamo.
    #[serde(default)]
    pub acceptance_test: String,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub touches: Vec<String>,
    #[serde(default)]
    pub reviewer_user_id: String,
    #[serde(default)]
    pub claim: Option<PieceClaim>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub blocked_by: Vec<PieceBlocker>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub pull_requests: Vec<PiecePr>,
    #[serde(default)]
    pub last_verdict: Option<GoalEntry>,
    #[serde(default)]
    pub spent_usd: f64,
    /// Una PR suya la fusionó quien la reclamó. Lo trae la fase 3.
    #[serde(default)]
    pub merged_by_launcher: bool,
}

/// La meta entera, con sus piezas y las últimas líneas de su registro.
/// Espejo de `domain.GoalDetail`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct GoalDetail {
    #[serde(flatten)]
    pub goal: Goal,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub pieces: Vec<GoalPiece>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub entries: Vec<GoalEntry>,
}

/// Las metas de un espacio.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct SpaceGoals {
    pub space_id: String,
    pub space_name: String,
    pub goals: Vec<Goal>,
}

// ─── Qué se le ofrece a quién ────────────────────────────────────────────────

/// Se ofrece «Activar»: es la persona dueña y la meta está `specified`, que es
/// de donde el servidor la deja pasar a `active` (una en borrador primero se
/// especifica). Un superadmin que no es el dueño no la activa (el
/// servidor tampoco lo deja): la meta es de una persona.
pub fn can_offer_activate(goal: &Goal, user_id: &str) -> bool {
    !user_id.is_empty() && goal.owner_user_id == user_id && goal.status == "specified"
}

/// Una meta en marcha o por empezar: lo que se enseña primero.
pub fn is_live(goal: &Goal) -> bool {
    matches!(goal.status.as_str(), "draft" | "specified" | "active")
}

/// Las metas de un espacio, las vivas primero y, dentro de cada grupo, la
/// ref más nueva delante (`seq` sube con cada meta, y la ref lo lleva dentro).
pub fn ordered(goals: &[Goal]) -> Vec<Goal> {
    let mut out = goals.to_vec();
    out.sort_by(|a, b| (!is_live(a)).cmp(&!is_live(b)).then_with(|| ref_number(&b.reference).cmp(&ref_number(&a.reference))));
    out
}

fn ref_number(reference: &str) -> i64 {
    reference.rsplit_once("-g").and_then(|(_, n)| n.parse().ok()).unwrap_or(0)
}

// ─── Lo que se dice ──────────────────────────────────────────────────────────

/// La frase de un estado de la meta. Uno que esta versión no conoce se dice
/// tal como llega, no como la clave del catálogo.
pub fn status_phrase(status: &str, locale: Locale) -> String {
    known_or_raw(locale, &format!("work:goals.status.{status}"), status)
}

fn known_or_raw(locale: Locale, key: &str, raw: &str) -> String {
    let said = text(locale, key);
    if said == key { raw.to_string() } else { said }
}

/// «3 de 8 hechas» y, si las hay, «· 1 cerrada».
pub fn progress_line(progress: &GoalProgress, locale: Locale) -> String {
    let mut line = text_with(locale, "work:goals.progress", &[("done", &progress.resolved.to_string()), ("total", &progress.total.to_string())]);
    if progress.closed > 0 {
        line.push_str(" · ");
        line.push_str(&text_count(locale, "work:goals.progressClosed", progress.closed));
    }
    line
}

/// Cuánto se ha gastado del tope: «$12.50 de $40.00». Sin tope fijado se dice
/// eso, que no es lo mismo que cero: una meta sin presupuesto no se activa.
pub fn budget_line(goal: &Goal, locale: Locale) -> String {
    if goal.budget_usd <= 0.0 {
        return text_with(locale, "work:goals.budgetNone", &[("spent", &usd(goal.spent_usd))]);
    }
    text_with(locale, "work:goals.budget", &[("spent", &usd(goal.spent_usd)), ("budget", &usd(goal.budget_usd))])
}

/// De 0 a 100, y más de 100 si se pasó: la barra se topa, la cifra no.
pub fn budget_percent(goal: &Goal) -> u32 {
    if goal.budget_usd <= 0.0 {
        return 0;
    }
    ((goal.spent_usd.max(0.0) / goal.budget_usd) * 100.0).round() as u32
}

pub fn usd(amount: f64) -> String {
    format!("${amount:.2}")
}

/// Quién tiene una pieza.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holder {
    Nobody,
    Person { name: String },
    /// Una sesión de agente que trabaja por esa persona.
    Agent { owner: String, role: String },
}

pub fn holder(piece: &GoalPiece) -> Holder {
    match &piece.claim {
        None => Holder::Nobody,
        Some(claim) if claim.session.is_empty() => Holder::Person { name: claim.name.clone() },
        Some(claim) => Holder::Agent { owner: claim.name.clone(), role: claim.role.clone() },
    }
}

/// «agente de Diego (builder)», o el nombre de la persona, o «Nadie».
pub fn holder_line(piece: &GoalPiece, locale: Locale) -> String {
    match holder(piece) {
        Holder::Nobody => text(locale, "work:goals.holder.nobody"),
        Holder::Person { name } => name,
        Holder::Agent { owner, role } if role.is_empty() => text_with(locale, "work:goals.holder.agent", &[("name", &owner)]),
        Holder::Agent { owner, role } => text_with(locale, "work:goals.holder.agentRole", &[("name", &owner), ("role", &role)]),
    }
}

/// «le quedan 1 h 20 min», o que el plazo ya pasó. Sin plazo no se dice nada:
/// una persona que reclamó una pieza no tiene reloj.
pub fn lease_line(piece: &GoalPiece, now: DateTime<Utc>, locale: Locale) -> Option<String> {
    let until = piece.claim.as_ref()?.lease_until.as_deref()?;
    let until = DateTime::parse_from_rfc3339(until).ok()?.with_timezone(&Utc);
    let minutes = (until - now).num_minutes();
    if minutes <= 0 {
        return Some(text(locale, "work:goals.leaseExpired"));
    }
    let left = if minutes >= 60 { format!("{} h {} min", minutes / 60, minutes % 60) } else { format!("{minutes} min") };
    Some(text_with(locale, "work:goals.leaseLeft", &[("time", &left)]))
}

/// En qué punto está una pieza, para decirlo: lo que **la tiene detenida**
/// importa más que su columna.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceState {
    Done,
    Closed,
    InProgress,
    /// Espera a otras: cuántas siguen abiertas.
    Blocked(usize),
    /// Un agente no la toma: espera a una persona.
    Manual,
    /// Libre: quien pida la siguiente la recibe.
    Ready,
}

pub fn piece_state(piece: &GoalPiece) -> PieceState {
    match piece.status.as_str() {
        "resolved" => PieceState::Done,
        "closed" => PieceState::Closed,
        "in_progress" => PieceState::InProgress,
        _ => {
            let open = piece.blocked_by.iter().filter(|blocker| blocker.open).count();
            if open > 0 {
                PieceState::Blocked(open)
            } else if piece.autonomy == "manual" || piece.autonomy.is_empty() {
                PieceState::Manual
            } else {
                PieceState::Ready
            }
        }
    }
}

pub fn piece_state_phrase(piece: &GoalPiece, locale: Locale) -> String {
    match piece_state(piece) {
        PieceState::Done => text(locale, "work:goals.piece.done"),
        PieceState::Closed => text(locale, "work:goals.piece.closed"),
        PieceState::InProgress => text(locale, "work:goals.piece.inProgress"),
        PieceState::Blocked(open) => text_count(locale, "work:goals.piece.blocked", open as i64),
        PieceState::Manual => text(locale, "work:goals.piece.manual"),
        PieceState::Ready => text(locale, "work:goals.piece.ready"),
    }
}

/// «#12 · abierto»; con `mergedBy`, «#12 · fusionado por ana».
pub fn pr_line(pr: &PiecePr, locale: Locale) -> String {
    let state = known_or_raw(locale, &format!("work:goals.pr.{}", pr.state), &pr.state);
    let number = if pr.number.starts_with('#') { pr.number.clone() } else { format!("#{}", pr.number) };
    let mut line = if state.is_empty() { number } else { format!("{number} · {state}") };
    if !pr.merged_by.is_empty() {
        line.push_str(" · ");
        line.push_str(&text_with(locale, "work:goals.pr.mergedBy", &[("name", &pr.merged_by)]));
    }
    line
}

/// El último veredicto: «PASA» o «FALLA» si el servidor lo dice; si no, la
/// primera línea de lo que se escribió.
pub fn verdict_line(entry: &GoalEntry, locale: Locale) -> String {
    match entry.verdict.as_str() {
        "PASA" => text(locale, "work:goals.verdict.pass"),
        "FALLA" => text(locale, "work:goals.verdict.fail"),
        _ => entry.body.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim().chars().take(120).collect(),
    }
}

/// Si el último veredicto es un «no».
pub fn verdict_failed(entry: &GoalEntry) -> bool {
    entry.verdict == "FALLA"
}

/// Lo que le falta a una meta para activarse, dicho: el servidor contesta
/// `goal-not-ready` con la lista en su mensaje («it is missing: a, b»). Otro
/// error no es de esto.
pub fn not_ready_phrase(error: &ApiError, locale: Locale) -> Option<String> {
    let ApiError::Server { code, message, .. } = error else { return None };
    if code != "goal-not-ready" {
        return None;
    }
    let (_, list) = message.split_once("missing:")?;
    let said: Vec<String> = list
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(|item| match item {
            "done criterion" => text(locale, "work:goals.missing.criterion"),
            "spec page" => text(locale, "work:goals.missing.spec"),
            "budget above 0" => text(locale, "work:goals.missing.budget"),
            "at least one open piece" => text(locale, "work:goals.missing.piece"),
            other => other.to_string(),
        })
        .collect();
    (!said.is_empty()).then(|| text_with(locale, "work:goals.notReady", &[("missing", &said.join(", "))]))
}

// ─── El servidor ─────────────────────────────────────────────────────────────

pub struct Goals {
    pub(crate) core: Core,
}

impl Core {
    pub fn goals(&self) -> Goals {
        Goals { core: self.seated() }
    }
}

impl Goals {
    /// Las metas de un espacio.
    pub async fn list(&self, space_id: &str) -> Result<Vec<Goal>, ApiError> {
        self.core.get_list(&format!("/api/v1/goals?space={space_id}")).await
    }

    /// Las metas de los espacios de la organización que tienen tareas. Un
    /// espacio que no se deja leer no tira la lista de los demás: se cuenta
    /// aparte, y quien pinta lo dice.
    pub async fn in_spaces(&self, spaces: &[SpaceTree]) -> (Vec<SpaceGoals>, Option<ApiError>) {
        let mut found = Vec::new();
        let mut first_failure = None;
        for space in spaces.iter().filter(|space| !space.is_general()) {
            match self.list(&space.id).await {
                Ok(goals) if goals.is_empty() => {}
                Ok(goals) => found.push(SpaceGoals { space_id: space.id.clone(), space_name: space.name.clone(), goals: ordered(&goals) }),
                Err(error) => {
                    first_failure.get_or_insert(error);
                }
            }
        }
        (found, first_failure)
    }

    /// Sólo la meta, para nombrarla (el chip de una pieza). El servidor
    /// contesta lo mismo que en `detail`; las piezas no se leen.
    pub async fn goal(&self, id_or_ref: &str) -> Result<Goal, ApiError> {
        self.core.get(&format!("/api/v1/goals/{id_or_ref}")).await
    }

    /// La meta con sus piezas. Acepta el id o la ref.
    pub async fn detail(&self, id_or_ref: &str) -> Result<GoalDetail, ApiError> {
        self.core.get(&format!("/api/v1/goals/{id_or_ref}")).await
    }

    /// Activarla. Desde la app va en persona, que es lo que el servidor
    /// pide: sólo su dueño, sin token. Devuelve la meta como quedó.
    pub async fn activate(&self, goal_id: &str) -> Result<GoalDetail, ApiError> {
        self.core.call("POST", &format!("/api/v1/goals/{goal_id}/status"), Some(serde_json::json!({ "status": "active" }))).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goal(status: &str, owner: &str) -> Goal {
        serde_json::from_value(serde_json::json!({
            "id": "g1", "ref": "ops-g3", "title": "Close the gaps", "status": status, "ownerUserId": owner,
            "budgetUsd": 40.0, "spentUsd": 12.5,
            "progress": { "total": 8, "pending": 3, "inProgress": 1, "resolved": 3, "closed": 1 },
        }))
        .unwrap()
    }

    fn piece(value: serde_json::Value) -> GoalPiece {
        let mut base = serde_json::json!({ "id": "p1", "title": "One gap", "status": "pending", "autonomy": "auto" });
        base.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    }

    /// Roturas que atrapa: contar una pieza cerrada sin hacerse como avance
    /// (la meta pareciera más terminada de lo que está); dividir por cero sin
    /// piezas; redondear hacia arriba y enseñar 100 % con una por hacer.
    #[test]
    fn progress_counts_only_what_was_done() {
        let p = GoalProgress { total: 8, pending: 3, in_progress: 1, resolved: 3, closed: 1 };
        assert_eq!(p.percent(), 37);
        assert_eq!(p.open(), 4);
        assert_eq!(GoalProgress::default().percent(), 0);
        assert_eq!(GoalProgress { total: 3, resolved: 2, pending: 1, ..Default::default() }.percent(), 66);
        assert_eq!(progress_line(&p, Locale::En), "3 of 8 done · 1 closed");
        assert_eq!(progress_line(&GoalProgress { closed: 2, ..p }, Locale::Es), "3 de 8 hechas · 2 cerradas");
        assert_eq!(progress_line(&p, Locale::Es), "3 de 8 hechas · 1 cerrada");
        assert_eq!(progress_line(&GoalProgress { total: 2, resolved: 2, ..Default::default() }, Locale::En), "2 of 2 done");
    }

    /// Roturas que atrapa: ofrecerle «Activar» a quien no es el dueño (el
    /// servidor contestaría 403 y el botón diría que sí), a una meta en
    /// borrador (el servidor sólo deja `specified → active`), ya en marcha o cerrada, o a quien aún no se sabe quién es (id vacío casaría con
    /// una meta sin dueño).
    #[test]
    fn activate_is_offered_only_to_the_owner_of_a_specified_goal() {
        assert!(can_offer_activate(&goal("specified", "ana"), "ana"));
        assert!(!can_offer_activate(&goal("specified", "ana"), "beto"));
        for status in ["draft", "active", "done", "abandoned"] {
            assert!(!can_offer_activate(&goal(status, "ana"), "ana"), "{status}");
        }
        assert!(!can_offer_activate(&goal("specified", ""), ""));
    }

    /// Roturas que atrapa: una frase por estado que cae a la clave del
    /// catálogo (`work:goals.status.active`), o que se pierde un estado; y un
    /// estado nuevo que no se dice como llega.
    #[test]
    fn every_goal_state_has_a_phrase_in_both_languages() {
        let said: Vec<String> = ["draft", "specified", "active", "done", "abandoned"].iter().map(|s| status_phrase(s, Locale::En)).collect();
        assert_eq!(said, ["Draft", "Specified", "Active", "Done", "Abandoned"]);
        assert_eq!(status_phrase("active", Locale::Es), "En marcha");
        assert_eq!(status_phrase("paused-by-a-newer-server", Locale::En), "paused-by-a-newer-server");
        for status in ["draft", "specified", "active", "done", "abandoned"] {
            assert!(!status_phrase(status, Locale::Es).starts_with("work:"), "{status}");
        }
    }

    /// Roturas que atrapa: decir «agente de» de una persona o al revés; perder
    /// el rol; no distinguir «nadie».
    #[test]
    fn the_holder_says_a_person_or_the_agent_working_for_them() {
        let none = piece(serde_json::json!({}));
        let person = piece(serde_json::json!({ "status": "in_progress", "claim": { "userId": "u1", "name": "Itzel" } }));
        let agent = piece(serde_json::json!({ "status": "in_progress", "claim": { "userId": "u2", "name": "Diego", "session": "s-1", "role": "builder" } }));
        let bare_agent = piece(serde_json::json!({ "status": "in_progress", "claim": { "userId": "u2", "name": "Diego", "session": "s-1" } }));
        assert_eq!(holder_line(&none, Locale::En), "Nobody");
        assert_eq!(holder_line(&person, Locale::En), "Itzel");
        assert_eq!(holder_line(&agent, Locale::En), "Diego’s agent (builder)");
        assert_eq!(holder_line(&agent, Locale::Es), "agente de Diego (builder)");
        assert_eq!(holder_line(&bare_agent, Locale::Es), "agente de Diego");
    }

    /// Roturas que atrapa: una pieza esperando a otra que ya se hizo contada
    /// como detenida; una manual dicha «libre» (nadie la tomaría); y el orden
    /// en que se contesta.
    #[test]
    fn a_piece_is_said_by_what_holds_it_back() {
        let open = serde_json::json!({ "id": "b1", "title": "B", "open": true });
        let shut = serde_json::json!({ "id": "b2", "title": "C", "open": false });
        assert_eq!(piece_state(&piece(serde_json::json!({ "blockedBy": [open, shut] }))), PieceState::Blocked(1));
        assert_eq!(piece_state(&piece(serde_json::json!({ "blockedBy": [shut] }))), PieceState::Ready);
        assert_eq!(piece_state(&piece(serde_json::json!({ "autonomy": "manual" }))), PieceState::Manual);
        assert_eq!(piece_state(&piece(serde_json::json!({ "autonomy": "approve" }))), PieceState::Ready);
        assert_eq!(piece_state(&piece(serde_json::json!({ "status": "in_progress", "autonomy": "manual" }))), PieceState::InProgress);
        assert_eq!(piece_state(&piece(serde_json::json!({ "status": "resolved" }))), PieceState::Done);
        assert_eq!(piece_state(&piece(serde_json::json!({ "status": "closed" }))), PieceState::Closed);
        assert_eq!(piece_state_phrase(&piece(serde_json::json!({ "blockedBy": [open] })), Locale::En), "Waiting for 1 piece");
        assert_eq!(piece_state_phrase(&piece(serde_json::json!({ "blockedBy": [open, open] })), Locale::En), "Waiting for 2 pieces");
    }

    /// Roturas que atrapa: el plazo vencido dicho como «le quedan 0 min»; la
    /// hora sin los minutos; decir algo de quien no tiene plazo.
    #[test]
    fn the_lease_says_how_long_is_left_or_that_it_ended() {
        let now: DateTime<Utc> = "2026-11-30T12:00:00Z".parse().unwrap();
        let held = |until: &str| piece(serde_json::json!({ "status": "in_progress", "claim": { "userId": "u", "name": "A", "session": "s", "leaseUntil": until } }));
        assert_eq!(lease_line(&held("2026-11-30T13:20:00Z"), now, Locale::En).unwrap(), "1 h 20 min left");
        assert_eq!(lease_line(&held("2026-11-30T12:45:00Z"), now, Locale::En).unwrap(), "45 min left");
        assert_eq!(lease_line(&held("2026-11-30T11:59:00Z"), now, Locale::En).unwrap(), "Lease ended");
        assert_eq!(lease_line(&piece(serde_json::json!({ "status": "in_progress", "claim": { "userId": "u", "name": "P" } })), now, Locale::En), None);
        assert_eq!(lease_line(&piece(serde_json::json!({})), now, Locale::En), None);
    }

    /// Roturas que atrapa: perder la lista de lo que falta; dejar una pieza sin
    /// traducir en inglés; tomar otro error por «no está lista».
    #[test]
    fn a_goal_that_is_not_ready_says_what_it_lacks() {
        let refused = |code: &str, message: &str| ApiError::Server { status: 409, code: code.into(), message: message.into() };
        let error = refused("goal-not-ready", "the goal cannot be activated yet; it is missing: done criterion, spec page, budget above 0, at least one open piece");
        assert_eq!(not_ready_phrase(&error, Locale::En).unwrap(), "It cannot be activated yet. Missing: a done criterion, a specification page, a budget above 0, at least one open piece");
        assert_eq!(not_ready_phrase(&error, Locale::Es).unwrap(), "Todavía no se puede activar. Falta: el criterio de terminado, la página de especificación, un presupuesto mayor que 0, al menos una pieza abierta");
        assert_eq!(not_ready_phrase(&refused("goal-owner-in-person", "x missing: a"), Locale::En), None);
        assert_eq!(not_ready_phrase(&ApiError::SessionExpired, Locale::En), None);
    }

    /// Roturas que atrapa: el gasto sin tope dicho como «de $0.00»; perder el
    /// gasto; no toparse al pasarse (la cifra dice 125 %).
    #[test]
    fn the_budget_line_says_spent_of_cap() {
        assert_eq!(budget_line(&goal("active", "a"), Locale::En), "$12.50 of $40.00");
        let mut free = goal("draft", "a");
        free.budget_usd = 0.0;
        assert_eq!(budget_line(&free, Locale::En), "$12.50 spent · no budget set");
        let mut over = goal("active", "a");
        over.spent_usd = 50.0;
        assert_eq!(budget_percent(&over), 125);
        assert_eq!(budget_percent(&free), 0);
    }

    /// Roturas que atrapa: un PR sin número con «#»; perder quién fusionó; un
    /// estado nuevo que se queda en clave.
    #[test]
    fn a_pull_request_says_its_number_state_and_who_merged_it() {
        let pr = |value: serde_json::Value| -> PiecePr { serde_json::from_value(value).unwrap() };
        assert_eq!(pr_line(&pr(serde_json::json!({ "number": "12", "state": "open" })), Locale::En), "#12 · open");
        assert_eq!(pr_line(&pr(serde_json::json!({ "number": "12", "state": "merged", "mergedBy": "ana-gh" })), Locale::En), "#12 · merged · by ana-gh");
        assert_eq!(pr_line(&pr(serde_json::json!({ "number": "12", "state": "mystery" })), Locale::En), "#12 · mystery");
    }

    /// Roturas que atrapa: pintar el veredicto de la fase 3 cuando falta (el
    /// campo no está en el JSON de hoy), o no caer a lo escrito.
    #[test]
    fn the_verdict_uses_the_server_word_when_there_is_one_and_the_text_when_not() {
        let entry = |value: serde_json::Value| -> GoalEntry { serde_json::from_value(value).unwrap() };
        assert_eq!(verdict_line(&entry(serde_json::json!({ "kind": "verdict", "verdict": "PASA", "body": "ok" })), Locale::En), "Passed");
        assert_eq!(verdict_line(&entry(serde_json::json!({ "kind": "verdict", "verdict": "FALLA" })), Locale::Es), "Falló");
        assert_eq!(verdict_line(&entry(serde_json::json!({ "kind": "verdict", "body": "\n  PASA — the test fails without the fix\nmore" })), Locale::En), "PASA — the test fails without the fix");
        assert!(verdict_failed(&entry(serde_json::json!({ "kind": "verdict", "verdict": "FALLA" }))));
        assert!(!verdict_failed(&entry(serde_json::json!({ "kind": "verdict", "body": "FALLA" }))));
    }

    /// Roturas que atrapa: las acabadas delante de las vivas; el orden por
    /// texto (g10 antes que g9).
    #[test]
    fn live_goals_come_first_and_the_newest_ref_leads() {
        let with = |reference: &str, status: &str| -> Goal {
            let mut g = goal(status, "a");
            g.reference = reference.into();
            g
        };
        let sorted: Vec<String> = ordered(&[with("ops-g9", "active"), with("ops-g2", "done"), with("ops-g10", "draft"), with("ops-g11", "abandoned")]).into_iter().map(|g| g.reference).collect();
        assert_eq!(sorted, ["ops-g10", "ops-g9", "ops-g11", "ops-g2"]);
    }

    /// Roturas que atrapa: un detalle que no se lee (la meta va aplanada con
    /// sus piezas); no tolerar a un servidor sin los campos de la fase 3.
    #[test]
    fn the_detail_reads_the_flattened_goal_with_its_pieces() {
        let detail: GoalDetail = serde_json::from_value(serde_json::json!({
            "id": "g1", "ref": "ops-g1", "title": "T", "status": "active", "progress": { "total": 1 },
            "pieces": [{ "id": "p1", "title": "P", "status": "pending", "touches": ["core/"], "blockedBy": [], "pullRequests": [] }],
            "entries": [{ "kind": "split", "body": "p1" }],
        }))
        .unwrap();
        assert_eq!(detail.goal.reference, "ops-g1");
        assert_eq!(detail.pieces[0].touches, ["core/"]);
        assert!(!detail.pieces[0].merged_by_launcher);
        assert_eq!(detail.entries.len(), 1);
    }
}
