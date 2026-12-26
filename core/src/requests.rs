//! «Por atender»: lo que los agentes esperan de una persona, con su botón
//! (command-and-control-500/504).
//!
//! Vino de `app/src/lib/requests.ts`, `store/agent-requests.store.ts` y del
//! manejo de `request:*` en `use-report-events.ts`. El contrato es el del
//! backend (`domain/request.go`): aquí se describe, se pide y se decide qué
//! se manda al contestar.
//!
//! - **El servidor contesta los pedidos de todas las organizaciones** de quien
//!   pregunta, y aquí se reparten (command-and-control-527): la lista, el
//!   número y «Resueltos» son de la organización que se mira, y de los
//!   abiertos tuyos en las otras se avisa (`elsewhere`) para que no se pierda
//!   ninguno. Lo de fuera se guarda entero y se reparte al cambiar de
//!   organización, sin volver a pedir.
//! - **El número es tuyo aunque mires «Equipo»**: se cuenta aparte de la
//!   lista, sobre los abiertos de todos, con `canAnswer`.
//! - **«Espera a Ana» sale de los mismos abiertos de todos**: la lista de
//!   «Mi trabajo» (`GET /api/v1/tasks/`) no trae la marca, y el tablero del
//!   backend sí; aquí se deduce de lo que ya se pide para el número, y la
//!   mueven los mismos eventos.
//! - **`request:open` es un agente pidiendo que se mire ya**: la pantalla se
//!   pone delante con el pedido resaltado y se le dice al servidor que se
//!   enseñó (`/opened` con el `nonce`), que es lo que el MCP espera para decir
//!   `delivered`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::doc_edit::DocLeave;
use crate::error::ApiError;
use crate::stream::ServerEvent;
use crate::texts::{text, text_with, Locale};
use crate::Core;

/// Qué se le pide a la persona.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    ApproveMessage,
    Test,
    Decide,
    Run,
    Obtain,
    /// Uno que esta versión no conoce: se enseña sin botones.
    #[default]
    #[serde(other)]
    Unknown,
}

impl RequestKind {
    /// Cómo lo llama el servidor; uno desconocido no se puede pedir.
    pub fn wire(self) -> Option<&'static str> {
        Some(match self {
            RequestKind::ApproveMessage => "approve_message",
            RequestKind::Test => "test",
            RequestKind::Decide => "decide",
            RequestKind::Run => "run",
            RequestKind::Obtain => "obtain",
            RequestKind::Unknown => return None,
        })
    }

    pub const ALL: [RequestKind; 5] = [RequestKind::ApproveMessage, RequestKind::Test, RequestKind::Decide, RequestKind::Run, RequestKind::Obtain];

    pub fn label(self, locale: Locale) -> String {
        let key = match self {
            RequestKind::ApproveMessage => "work:requests.kind.approve_message",
            RequestKind::Test => "work:requests.kind.test",
            RequestKind::Decide => "work:requests.kind.decide",
            RequestKind::Run => "work:requests.kind.run",
            RequestKind::Obtain => "work:requests.kind.obtain",
            RequestKind::Unknown => return String::new(),
        };
        text(locale, key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "lowercase")]
pub enum RequestStatus {
    #[default]
    Open,
    Answered,
    Withdrawn,
}

/// Una opción de «decidir», con su consecuencia.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestOption {
    pub label: String,
    pub consequence: String,
    pub recommended: bool,
}

/// Lo que el agente dejó, según el tipo (`domain.RequestBody`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestBody {
    pub draft: String,
    pub destination: String,
    pub destination_url: String,
    pub url: String,
    pub steps: Vec<String>,
    pub expected: String,
    pub question: String,
    pub options: Vec<RequestOption>,
    pub command: String,
    /// `where` en el cable: `camelCase` se come el guion bajo.
    pub where_: String,
    pub undo: String,
    pub what: String,
    pub from: String,
    /// Ficheros de texto con su contenido, en cualquier tipo
    /// (command-and-control-567). Un pedido viejo no los trae.
    pub files: Vec<RequestFile>,
}

/// Un fichero adjunto a un pedido (`domain.RequestFile`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestFile {
    pub name: String,
    /// Vacío en la lista de pedidos: el contenido sólo viaja en el detalle
    /// (`files_of`), para no bajar hasta 1 MB por pedido con cada evento.
    pub content: String,
    /// `apply` (junto al comando), `undo` (bajo «Para deshacer») o vacío.
    pub role: String,
    /// Bytes del contenido, también en la lista.
    pub size: i64,
}

/// Dónde va un fichero en la tarjeta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum RequestFileSlot {
    Apply,
    Undo,
    Other,
}

impl RequestFile {
    /// Un papel que esta versión no conoce va aparte, no junto al comando:
    /// copiar como «lo que se corre» algo que no lo es sería peor.
    pub fn slot(&self) -> RequestFileSlot {
        match self.role.as_str() {
            "apply" => RequestFileSlot::Apply,
            "undo" => RequestFileSlot::Undo,
            _ => RequestFileSlot::Other,
        }
    }

    /// Si su contenido está aquí o hay que pedirlo (`Requests::files_of`).
    /// Un fichero vacío no existe: el servidor lo rechaza.
    pub fn has_content(&self) -> bool {
        !self.content.is_empty()
    }
}

/// Lo que se contesta (`domain.RequestAnswer`). Lo que no va, no se manda:
/// el servidor valida por tipo con lo que llega.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestAnswer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved: Option<bool>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub final_text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub works: Option<bool>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub screenshot_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub option: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub output: String,
    /// A `run` the person will not run; `reason` says why.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub declined: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestPerson {
    pub id: String,
    pub name: String,
}

/// Lo que una clase 4 trae para contestarse sin preguntar «¿qué dice?»
/// (`domain.RequestContext`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestContext {
    pub why: String,
    pub checked: String,
    pub if_yes: String,
    pub if_no: String,
    pub why_not_agent: String,
    pub links: Vec<String>,
    /// The ask in one line and what the agent would do. Older requests have neither.
    pub question: String,
    pub recommendation: String,
}

impl RequestContext {
    pub fn is_empty(&self) -> bool {
        self.why.is_empty() && self.checked.is_empty() && self.if_yes.is_empty() && self.if_no.is_empty() && self.why_not_agent.is_empty() && self.links.is_empty() && self.question.is_empty() && self.recommendation.is_empty()
    }
}

/// Where the card's one-line question came from: what was not used is still
/// shown further down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestionSource {
    Context,
    Body,
    Summary,
}

/// La marca «no debió llegarme» de un pedido.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestMisrouted {
    pub reason: String,
    pub note: String,
    pub at: String,
}

/// Por qué un pedido no debió llegarle a quien lo recibió. Es un conjunto
/// **cerrado** y son las categorías de la línea base de la 605: la 603 y la
/// 602 las cuentan, así que no se añade una sin cambiar también el servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum MisroutedReason {
    OursToDecide,
    AlreadyAnswered,
    OutOfScope,
    LowerClass,
    WrongPerson,
}

impl MisroutedReason {
    pub const ALL: [MisroutedReason; 5] =
        [MisroutedReason::OursToDecide, MisroutedReason::AlreadyAnswered, MisroutedReason::OutOfScope, MisroutedReason::LowerClass, MisroutedReason::WrongPerson];

    pub fn wire(self) -> &'static str {
        match self {
            MisroutedReason::OursToDecide => "ours_to_decide",
            MisroutedReason::AlreadyAnswered => "already_answered",
            MisroutedReason::OutOfScope => "out_of_scope",
            MisroutedReason::LowerClass => "lower_class",
            MisroutedReason::WrongPerson => "wrong_person",
        }
    }

    pub fn from_wire(wire: &str) -> Option<MisroutedReason> {
        Self::ALL.into_iter().find(|reason| reason.wire() == wire)
    }

    pub fn label(self, locale: Locale) -> String {
        text(locale, &format!("work:requests.misrouted.reason.{}", self.wire()))
    }
}

/// Cómo está la organización con el mapa de autoridad: `off` no calcula nada,
/// `shadow` calcula y guarda la clase sin cambiar lo que le llega a nadie, y
/// `enforce` aplica.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "lowercase")]
pub enum PolicyMode {
    #[default]
    Off,
    Shadow,
    Enforce,
}

/// Una regla del mapa de autoridad (`domain.AuthorityRuleView`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct AuthorityRule {
    pub id: String,
    pub action: String,
    pub surface: String,
    pub class: i64,
    pub locked: bool,
    pub promotable: bool,
    pub owner_kind: String,
    pub fallback_after_minutes: i64,
    pub source: String,
    pub why: String,
    pub owner_user_ids: Vec<String>,
}

/// Qué se le ofrece a quien mira una regla del mapa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum RuleChange {
    /// No es admin: el botón no existe.
    Hidden,
    /// Fija: ni se baja ni se suelta, el botón sale apagado y dice por qué.
    Locked,
    Open,
}

/// Quién puede cambiar una regla. El servidor lo vuelve a exigir (admin y en
/// persona); esto sólo decide qué se pinta.
pub fn rule_change(rule: &AuthorityRule, can_manage: bool) -> RuleChange {
    match (can_manage, rule.locked) {
        (false, _) => RuleChange::Hidden,
        (true, true) => RuleChange::Locked,
        (true, false) => RuleChange::Open,
    }
}

/// Lo que se manda para reemplazar una regla por otra de otra clase: todo lo
/// demás se queda igual, `supersedes` dice cuál reemplaza y el porqué es
/// obligatorio. Sin clase válida, sin cambio o sin porqué, no hay nada que mandar.
pub fn rule_replacement(org_id: &str, rule: &AuthorityRule, class: i64, why: &str) -> Option<serde_json::Value> {
    let why = why.trim();
    if !(1..=4).contains(&class) || class == rule.class || why.is_empty() || rule.locked {
        return None;
    }
    Some(serde_json::json!({
        "orgId": org_id,
        "action": rule.action,
        "surface": rule.surface,
        "class": class,
        "locked": rule.locked,
        "promotable": rule.promotable,
        "ownerKind": rule.owner_kind,
        "ownerUserIds": rule.owner_user_ids,
        "fallbackAfterMinutes": rule.fallback_after_minutes,
        "source": rule.source,
        "why": why,
        "supersedes": rule.id,
    }))
}

/// Lo que se hizo sin pedir permiso (`domain.ActionRecordView`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct ActionRecord {
    pub id: String,
    pub org_id: String,
    pub task_id: String,
    pub action: String,
    pub surface: String,
    pub class: i64,
    pub summary: String,
    pub backup: String,
    pub revert: String,
    pub verified: String,
    pub links: Vec<String>,
    pub by: RequestPerson,
    pub created_at: String,
}

/// Something of the task's that the card names, with where it opens when it has a place to.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestContextLink {
    pub title: String,
    pub url: String,
}

/// What the server reads from the request's task, only while it is open
/// (command-and-control-779).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestTaskContext {
    /// `where` on the wire: where the task stands, from its handoff.
    pub where_: String,
    pub where_at: Option<String>,
    pub requirements: Vec<RequestContextLink>,
    pub pages: Vec<RequestContextLink>,
    pub decisions: Vec<RequestContextLink>,
    pub prs: Vec<RequestContextLink>,
}

impl RequestTaskContext {
    /// Requirements, pages, decisions or PRs: the handoff alone links nothing.
    pub fn has_links(&self) -> bool {
        !(self.requirements.is_empty() && self.pages.is_empty() && self.decisions.is_empty() && self.prs.is_empty())
    }
}

/// A question asked from the card and what came back. It never answers the request.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestQuestion {
    pub id: String,
    pub text: String,
    pub asked_at: String,
    /// The linked computer's message state: pending, choose, offered, taken, answered, orphaned.
    pub state: String,
    pub session_name: String,
    /// The session that got it is the one that made the request.
    pub by_creator: bool,
    pub reply: Option<RequestReply>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestReply {
    pub text: String,
    pub session_name: String,
    pub at: String,
}

/// Where the agent searched before asking.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestSource {
    /// thread, hub, cerebro or cac.
    pub kind: String,
    pub name: String,
    pub url: String,
    pub date: String,
    pub found: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct SourceCheck {
    pub verdict: String,
    pub what: String,
    pub at: String,
}

/// What arrived after the check: a comment or a page.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestChange {
    pub kind: String,
    pub who: String,
    pub title: String,
    pub url: String,
    pub excerpt: String,
    pub at: String,
}

/// «Source-checked»: computed by the server, never stored as a mark.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestSeal {
    /// pending, checked, failed or stale.
    pub state: String,
    pub sources: Vec<RequestSource>,
    pub check: Option<SourceCheck>,
    pub change: Option<RequestChange>,
}

pub const SEAL_CHECKED: &str = "checked";
pub const SEAL_FAILED: &str = "failed";
pub const SEAL_STALE: &str = "stale";

/// The group of the inbox a request waits in before anything of its deliverable is built.
pub const STAGE_START: &str = "start";

/// La tarea de la que cuelga.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestTask {
    pub id: String,
    pub r#ref: String,
    pub title: String,
    pub priority: String,
    pub status: String,
}

/// Los ficheros del detalle de un pedido y la versión de la que son.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestFiles {
    pub version: i64,
    pub files: Vec<RequestFile>,
}

/// What the person wrote on the Basecamp thread that does not answer the request
/// (`domain.ThreadComment`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct RequestThreadComment {
    pub excerpt: String,
    pub url: String,
    pub at: String,
}

/// Un pedido tal como lo leen las apps (`domain.RequestView`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct AgentRequest {
    pub id: String,
    /// `req-…`: lo que se copia para seguirlo desde la terminal.
    pub code: String,
    pub org_id: String,
    pub task: RequestTask,
    pub kind: RequestKind,
    pub summary: String,
    pub body: RequestBody,
    pub version: i64,
    pub status: RequestStatus,
    pub requested_of: RequestPerson,
    pub requested_by: RequestPerson,
    pub via: String,
    pub created_at: String,
    pub answer: Option<RequestAnswer>,
    pub answered_by: Option<RequestPerson>,
    pub answered_at: Option<String>,
    pub answered_via: String,
    pub published_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    /// Quien mira es a quien se le pidió y sigue abierto. En «Equipo» se ven
    /// los de los demás sin poder contestarlos por ellos.
    pub can_answer: bool,
    /// Lo que declaró el pedido y lo que calculó el mapa de autoridad
    /// (command-and-control-605). Un pedido de antes no trae nada de esto, y
    /// `class` en 0 quiere decir «sin clase».
    pub action: String,
    pub surface: String,
    pub class: i64,
    pub rule_id: String,
    pub context: Option<RequestContext>,
    pub routed_reason: String,
    pub misrouted: Option<RequestMisrouted>,
    /// Only while open (command-and-control-779).
    pub task_context: Option<RequestTaskContext>,
    pub stage: String,
    pub deliverable: Option<RequestTask>,
    /// Why it was withdrawn; empty for requests withdrawn without saying.
    pub withdraw_reason: String,
    pub withdraw_note: String,
    pub questions: Vec<RequestQuestion>,
    pub seal: Option<RequestSeal>,
    /// `task_done`: maybe no longer needed; it stays answerable.
    pub doubt: String,
    /// The server stores «I will not run it»; an older one does not send this.
    pub can_decline: bool,
    pub thread_comment: Option<RequestThreadComment>,
    /// Which session recorded an answer said in chat.
    pub answered_session: String,
}

/// Las clases de acción: 1 actúa solo, 2 actúa y avisa, 3 pregunta al dueño
/// interno, 4 aprobación humana.
pub const CLASS_OWNER: i64 = 3;
pub const CLASS_HUMAN: i64 = 4;

impl AgentRequest {
    /// La clase para quien lo recibe. **Sin clase cuenta como 4**: los pedidos
    /// de antes del mapa, y los que traen un número que esta versión no
    /// conoce, siguen siendo de una persona; esconderlos sería perderlos.
    pub fn effective_class(&self) -> i64 {
        match self.class {
            1..=4 => self.class,
            _ => CLASS_HUMAN,
        }
    }

    /// Si hace falta una persona: las clases 3 y 4. Es lo que enseña «Míos».
    pub fn needs_a_person(&self) -> bool {
        self.effective_class() >= CLASS_OWNER
    }

    /// Si el pedido declaró su acción y por eso lleva clase de verdad.
    pub fn has_class(&self) -> bool {
        (1..=4).contains(&self.class)
    }

    /// Una clase 4 hacia fuera (TCG o un cliente): se contesta en persona,
    /// con el botón, no desde la terminal. El servidor lo exige sólo en
    /// `enforce`; en sombra el aviso sería mentira (la terminal sigue
    /// pudiendo), así que sólo sale con el mapa mandando.
    pub fn answers_in_person(&self, mode: PolicyMode) -> bool {
        mode == PolicyMode::Enforce && self.effective_class() == CLASS_HUMAN && (self.surface.starts_with("tcg:") || self.surface.starts_with("client:"))
    }

    /// The deliverable whose start-up group this goes in, if it is in one.
    pub fn starting(&self) -> Option<&RequestTask> {
        self.deliverable.as_ref().filter(|_| self.status == RequestStatus::Open && self.stage == STAGE_START)
    }

    fn context_text(&self, pick: impl Fn(&RequestContext) -> &str) -> Option<&str> {
        self.context.as_ref().map(|context| pick(context).trim()).filter(|text| !text.is_empty())
    }

    /// The ask in one line, and where it was taken from.
    pub fn question(&self) -> (&str, QuestionSource) {
        if let Some(question) = self.context_text(|context| &context.question) {
            (question, QuestionSource::Context)
        } else if !self.body.question.trim().is_empty() {
            (&self.body.question, QuestionSource::Body)
        } else {
            (&self.summary, QuestionSource::Summary)
        }
    }

    /// What the agent would do. In a decision the recommended option says it
    /// when the request does not.
    pub fn recommendation(&self) -> Option<&str> {
        self.context_text(|context| &context.recommendation)
            .or_else(|| (self.kind == RequestKind::Decide).then(|| self.body.options.iter().find(|option| option.recommended).map(|option| option.label.as_str())).flatten())
    }

    /// «If you say no» is only for what a yes would set in motion: approving
    /// and running. A decision says each consequence in its option.
    pub fn if_no(&self) -> Option<&str> {
        matches!(self.kind, RequestKind::ApproveMessage | RequestKind::Run).then(|| self.context_text(|context| &context.if_no)).flatten()
    }

    /// Something arrived after the sources were checked: approving the text as
    /// it is gets refused.
    pub fn seal_stale(&self) -> bool {
        self.seal.as_ref().is_some_and(|seal| seal.state == SEAL_STALE)
    }

    /// What cac withdrew on its own can be brought back.
    pub fn can_reopen(&self) -> bool {
        self.status == RequestStatus::Withdrawn && matches!(self.withdraw_reason.as_str(), "task_done" | "already_published")
    }

    /// «command-and-control-12 · Título», o sólo el título.
    pub fn task_line(&self) -> String {
        [self.task.r#ref.as_str(), self.task.title.as_str()].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(" · ")
    }
}

/// De quién se miran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum RequestScope {
    #[default]
    Mine,
    Team,
}

impl RequestScope {
    fn query(self) -> &'static str {
        match self {
            RequestScope::Mine => "mine",
            RequestScope::Team => "team",
        }
    }
}

/// Los pedidos abiertos que te esperan en una organización que no se mira.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct RequestsElsewhere {
    pub org_id: String,
    pub org_name: String,
    pub count: i64,
}

/// «N pedidos más en G Studio».
pub fn elsewhere_label(elsewhere: &RequestsElsewhere, locale: Locale) -> String {
    let phrase = crate::texts::text_count(locale, "work:requests.elsewhere", elsewhere.count);
    phrase.replace("{{org}}", &elsewhere.org_name)
}

/// Qué estado se mira. `All` es la bandeja de siempre: los abiertos y, debajo,
/// «Resueltos» plegado. `Resolved` son esos mismos (contestados y retirados)
/// sin pliegue; `Withdrawn`, sólo los retirados.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum RequestStatusFilter {
    #[default]
    All,
    Open,
    Resolved,
    Withdrawn,
}

impl RequestStatusFilter {
    /// Si hay lista de abiertos, y con qué estado se piden los de abajo.
    fn shows_open(self) -> bool {
        matches!(self, RequestStatusFilter::All | RequestStatusFilter::Open)
    }

    fn closed_query(self) -> Option<&'static str> {
        match self {
            RequestStatusFilter::All => Some("closed"),
            RequestStatusFilter::Open => None,
            RequestStatusFilter::Resolved => Some("closed"),
            RequestStatusFilter::Withdrawn => Some("withdrawn"),
        }
    }

    fn admits(self, status: RequestStatus) -> bool {
        match self {
            RequestStatusFilter::All => status != RequestStatus::Open,
            RequestStatusFilter::Open => false,
            RequestStatusFilter::Resolved => status != RequestStatus::Open,
            RequestStatusFilter::Withdrawn => status == RequestStatus::Withdrawn,
        }
    }
}

/// Los filtros de la bandeja, además de «Míos / Equipo». Van al servidor en
/// la misma consulta que el cursor: la página siguiente es de lo filtrado.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct RequestFilter {
    /// Código, resumen, título o ref de la tarea.
    pub text: String,
    /// Vacío: todos los tipos.
    pub kinds: Vec<RequestKind>,
    pub status: RequestStatusFilter,
}

impl RequestFilter {
    fn query(&self) -> String {
        let mut out = String::new();
        let text = self.text.trim();
        if !text.is_empty() {
            out.push_str("&q=");
            out.push_str(&crate::chat::query_escaped(text));
        }
        let kinds: Vec<&str> = self.kinds.iter().filter_map(|kind| kind.wire()).collect();
        if !kinds.is_empty() {
            out.push_str("&kind=");
            out.push_str(&kinds.join(","));
        }
        out
    }

    /// Si un pedido que llega por un evento entra en lo filtrado. El texto se
    /// mira en lo que se tiene (código, resumen, título); la ref, no.
    fn admits(&self, request: &AgentRequest) -> bool {
        if !self.kinds.is_empty() && !self.kinds.contains(&request.kind) {
            return false;
        }
        let text = self.text.trim().to_lowercase();
        text.is_empty() || [&request.code, &request.summary, &request.task.title, &request.task.r#ref].iter().any(|field| field.to_lowercase().contains(&text))
    }

    pub fn is_active(&self) -> bool {
        !self.text.trim().is_empty() || !self.kinds.is_empty() || self.status != RequestStatusFilter::All
    }
}

/// Cómo va una lista por páginas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct RequestPaging {
    /// Llegó la primera página.
    pub loaded: bool,
    /// Hay una página en camino (la primera o la siguiente).
    pub loading: bool,
    /// La última petición falló: se dice, y se reintenta a mano.
    pub failed: bool,
    /// El servidor dijo que hay más.
    pub more: bool,
}

/// «Por atender», como lo pinta una pantalla.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct RequestsState {
    pub scope: RequestScope,
    pub filter: RequestFilter,
    pub open: Vec<AgentRequest>,
    /// Contestados y retirados: «Resueltos», plegados. Sólo se piden al
    /// desplegarlos (o al filtrar por uno de esos estados), y por páginas.
    pub closed: Vec<AgentRequest>,
    /// `false` mientras la lista de este filtro no ha llegado.
    pub loaded: bool,
    /// La última carga falló: lo que hubiera se queda.
    pub failed: bool,
    /// Las páginas de los abiertos y de los de abajo.
    pub open_paging: RequestPaging,
    pub closed_paging: RequestPaging,
    /// «Resueltos» desplegado. Con un filtro de estado cerrado no hay pliegue:
    /// la lista se enseña siempre.
    pub resolved_open: bool,
    /// Cuántos abiertos te esperan **a ti**, mires el filtro que mires.
    pub mine_count: i64,
    /// Lo tuyo abierto en las otras organizaciones, para el aviso de arriba.
    pub elsewhere: Vec<RequestsElsewhere>,
    /// A quién espera cada tarea con pedidos abiertos, por id de tarea.
    pub waiting_on: HashMap<String, Vec<String>>,
    /// Si es la pantalla que se tiene delante.
    pub on_screen: bool,
    /// El pedido que hay que resaltar: al que llevó un agente o un aviso.
    pub highlight: Option<String>,
    /// Cómo está la organización que se mira con el mapa de autoridad. Sin
    /// saberlo (`off`) no se promete que la clase filtre nada.
    pub policy_mode: PolicyMode,
    /// Si el modo se leyó de verdad. Sin leerlo (el GET falló o aún no llegó)
    /// el chip no enseña la clase: una clase sin «sombra» da a entender que
    /// ya filtra, y la organización podría estar en sombra.
    pub policy_known: bool,
    /// Quién mira (el id de la sesión): de él depende «No debió llegarme», que
    /// el servidor acepta de a quien se le pidió en cualquier estado.
    pub me: String,
    /// Las reglas vigentes de esa organización: de ellas sale «Te llega
    /// porque…» y la pantalla «Mapa de autoridad».
    pub rules: Vec<AuthorityRule>,
    /// Lo que los agentes hicieron solos (clase 2) en los últimos días.
    pub actions: Vec<ActionRecord>,
}

impl RequestsState {
    /// «No debió llegarme» es de a quien se le pidió, también ya contestado.
    pub fn can_mark_misrouted(&self, request: &AgentRequest) -> bool {
        !self.me.is_empty() && request.requested_of.id == self.me
    }

    /// Si el chip de clase se pinta: con clase y con el modo conocido.
    pub fn shows_class(&self, request: &AgentRequest) -> bool {
        self.policy_known && request.has_class()
    }

    /// La regla que decidió la clase de un pedido, si se conoce.
    pub fn rule_of(&self, request: &AgentRequest) -> Option<&AuthorityRule> {
        (!request.rule_id.is_empty()).then(|| self.rules.iter().find(|rule| rule.id == request.rule_id)).flatten()
    }
}

/// La clase en una palabra, para el chip.
pub fn class_label(class: i64, locale: Locale) -> String {
    text(locale, &format!("work:requests.class.{}", class.clamp(1, 4)))
}

/// «Te llega porque…»: la regla y de dónde sale. Sin regla, lo que se sabe:
/// que llegó por el camino de antes (sin clase) o que el mapa no tenía fila.
pub fn because_line(request: &AgentRequest, rule: Option<&AuthorityRule>, locale: Locale) -> Option<String> {
    if !request.has_class() {
        return None;
    }
    Some(match rule {
        Some(rule) if !rule.source.is_empty() => text_with(locale, "work:requests.because.rule", &[("action", &rule.action), ("source", &rule.source)]),
        Some(rule) => text_with(locale, "work:requests.because.ruleNoSource", &[("action", &rule.action)]),
        None => text(locale, "work:requests.because.noRule"),
    })
}

/// La sombra se dice en el chip: la clase se calcula pero todavía no filtra.
pub fn class_is_shadow(mode: PolicyMode, request: &AgentRequest) -> bool {
    mode == PolicyMode::Shadow && request.has_class()
}

/// La captura que se adjuntó a un pedido de prueba.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Screenshot {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub file_name: String,
}

/// Lo que se pulsó, antes de volverlo respuesta.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum AnswerDraft {
    /// Aprobar tal cual, o con el texto editado.
    Approve { edited: Option<String>, original: String },
    Reject { reason: String },
    Works { note: String, screenshot_url: String },
    Fails { note: String, screenshot_url: String },
    Choose { option: String, note: String },
    Done { note: String, output: String },
    /// «I will not run it»: the reason is required.
    Decline { reason: String },
}

/// Lo que se manda al contestar, o `None` si falta lo que el tipo exige:
/// rechazar pide motivo, «no funciona» pide nota, y editar pide texto.
///
/// Un texto «editado» igual al borrador no es una edición: se aprueba tal
/// cual, y el pedido no dice «aprobado con cambios» sin haberlos.
pub fn build_answer(draft: &AnswerDraft) -> Option<RequestAnswer> {
    let trim = |text: &str| text.trim().to_string();
    let base = RequestAnswer::default();
    Some(match draft {
        AnswerDraft::Approve { edited: None, .. } => RequestAnswer { approved: Some(true), ..base },
        AnswerDraft::Approve { edited: Some(edited), original } => {
            let edited = trim(edited);
            if edited.is_empty() {
                return None;
            }
            if edited == original.trim() {
                RequestAnswer { approved: Some(true), ..base }
            } else {
                RequestAnswer { approved: Some(true), final_text: edited, ..base }
            }
        }
        AnswerDraft::Reject { reason } => {
            let reason = trim(reason);
            if reason.is_empty() {
                return None;
            }
            RequestAnswer { approved: Some(false), reason, ..base }
        }
        AnswerDraft::Works { note, screenshot_url } => RequestAnswer { works: Some(true), note: trim(note), screenshot_url: trim(screenshot_url), ..base },
        AnswerDraft::Fails { note, screenshot_url } => {
            let note = trim(note);
            if note.is_empty() {
                return None;
            }
            RequestAnswer { works: Some(false), note, screenshot_url: trim(screenshot_url), ..base }
        }
        AnswerDraft::Choose { option, note } => RequestAnswer { option: option.clone(), note: trim(note), ..base },
        // La salida se pega como salió: sólo sobra el final en blanco.
        AnswerDraft::Done { note, output } => RequestAnswer { output: output.trim_end().to_string(), note: trim(note), ..base },
        AnswerDraft::Decline { reason } => {
            let reason = trim(reason);
            if reason.is_empty() {
                return None;
            }
            RequestAnswer { declined: true, reason, ..base }
        }
    })
}

/// Cómo quedó un pedido cerrado, en una línea (`Outcome` de `RequestCard.tsx`).
pub fn request_outcome(request: &AgentRequest, locale: Locale) -> String {
    let answer = request.answer.clone().unwrap_or_default();
    if request.status == RequestStatus::Withdrawn {
        let reason = match request.withdraw_reason.as_str() {
            "" => return text(locale, "work:requests.outcome.withdrawn"),
            // The person can give this one too, from the doubt mark.
            "already_done" => return text(locale, "work:requests.outcome.alreadyDone"),
            own @ ("task_done" | "already_published") => {
                let reason = text(locale, &format!("work:requests.outcome.withdrawReason.{own}"));
                return text_with(locale, "work:requests.outcome.retiredItself", &[("reason", &reason)]);
            }
            known @ ("agent_resolved" | "plan_changed" | "replaced" | "badly_made") => known,
            _ => "other",
        };
        let reason = text(locale, &format!("work:requests.outcome.withdrawReason.{reason}"));
        return text_with(locale, "work:requests.outcome.withdrawnBecause", &[("reason", &reason)]);
    }
    match request.kind {
        RequestKind::ApproveMessage if answer.approved == Some(true) => {
            text(locale, if answer.edited { "work:requests.outcome.approvedEdited" } else { "work:requests.outcome.approved" })
        }
        RequestKind::ApproveMessage => text_with(locale, "work:requests.outcome.rejected", &[("reason", &answer.reason)]),
        RequestKind::Test if answer.works == Some(true) => text(locale, "work:requests.outcome.works"),
        RequestKind::Test => text_with(locale, "work:requests.outcome.fails", &[("note", &answer.note)]),
        RequestKind::Decide => text_with(locale, "work:requests.outcome.chose", &[("option", &answer.option)]),
        RequestKind::Run if answer.declined => text_with(locale, "work:requests.outcome.declined", &[("reason", &answer.reason)]),
        _ => text(locale, "work:requests.outcome.done"),
    }
}

/// The start-up requests first, together by deliverable and in the order they
/// were asked for; the rest after, in the server's order. Deliverables go by
/// their oldest request.
fn start_first(open: Vec<AgentRequest>) -> Vec<AgentRequest> {
    let asked = |request: &AgentRequest| chrono::DateTime::parse_from_rfc3339(&request.created_at).ok();
    let (mut start, rest): (Vec<_>, Vec<_>) = open.into_iter().partition(|request| request.starting().is_some());
    start.sort_by_key(asked);
    let mut deliverables: Vec<String> = Vec::new();
    for request in &start {
        if let Some(deliverable) = request.starting() {
            if !deliverables.contains(&deliverable.id) {
                deliverables.push(deliverable.id.clone());
            }
        }
    }
    start.sort_by_key(|request| deliverables.iter().position(|id| request.starting().is_some_and(|deliverable| &deliverable.id == id)));
    start.extend(rest);
    start
}

/// «Espera a Ana, Luis»: la marca de una tarea con pedidos abiertos.
pub fn waiting_label(names: &[String], locale: Locale) -> Option<String> {
    (!names.is_empty()).then(|| text_with(locale, "work:board.waitingOn", &[("names", &names.join(", "))]))
}

/// A quién espera cada tarea, sin repetir a nadie, en el orden en que se
/// pidió (`OpenRequestsOfTasks` del backend).
fn waiting_of(open: &[AgentRequest]) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for request in open.iter().filter(|request| request.status == RequestStatus::Open) {
        let names = out.entry(request.task.id.clone()).or_default();
        if !names.contains(&request.requested_of.name) {
            names.push(request.requested_of.name.clone());
        }
    }
    out
}

/// Lo de `request:open`.
#[derive(Deserialize)]
struct OpenAsk {
    #[serde(default)]
    code: String,
    #[serde(default)]
    nonce: String,
}

/// Una página como la contesta el servidor cuando se le pide con cursor. Un
/// servidor de antes contesta la lista entera, sin cursor: es la última.
#[derive(Deserialize)]
#[serde(untagged)]
enum PageWire {
    Page {
        #[serde(default)]
        requests: Vec<AgentRequest>,
        #[serde(default)]
        next: String,
    },
    List(Vec<AgentRequest>),
}

impl PageWire {
    fn split(self) -> (Vec<AgentRequest>, String) {
        match self {
            PageWire::Page { requests, next } => (requests, next),
            PageWire::List(requests) => (requests, String::new()),
        }
    }
}

/// De cuántos en cuántos. Los abiertos son pocos y mandan; los resueltos se
/// leen hacia atrás, a ratos.
const OPEN_PAGE: usize = 50;
const CLOSED_PAGE: usize = 20;
/// El tope del servidor por página (`repository.MaxRequestPage`).
const MAX_PAGE: usize = 100;

/// Lo que hay detrás de la pantalla.
#[derive(Default)]
pub(crate) struct RequestsData {
    /// Lo que se pinta: sale de lo de abajo y de la organización que se mira
    /// (`project`), nunca se escribe a mano.
    state: RequestsState,
    /// Los abiertos de este filtro, de todas las organizaciones.
    all_open: Vec<AgentRequest>,
    /// Los de abajo, de la organización que se mira (`closed_org`): se piden
    /// por páginas, y una página de todas no diría cuántos son de ésta.
    all_closed: Vec<AgentRequest>,
    closed_org: Option<String>,
    /// Los pedidos sueltos a los que llevó un enlace y que no estaban en lo
    /// cargado (un resuelto de hace meses): se enseñan igual.
    linked: Vec<AgentRequest>,
    /// Dónde sigue cada lista; vacío: no hay más.
    open_next: String,
    closed_next: String,
    /// Los abiertos de todos: de aquí salen el número y las marcas.
    team_open: Vec<AgentRequest>,
    /// Cuál de las cargas de cada lista es la vigente: una que llega tarde (de
    /// otro filtro, o adelantada por un evento) no pisa a la de después.
    /// Quien sube el turno deja huérfana la respuesta que estaba en camino, y
    /// por eso se encarga de lo que ésta habría hecho: pedir otra vez y bajar
    /// el «cargando» al llegar. Una respuesta tirada nunca deja nada puesto.
    list_turn: u64,
    /// Hay una carga entera (`load`) en camino: un evento que llega mientras
    /// no la adelanta con una lista a medias, la vuelve a pedir.
    list_loading: bool,
    closed_turn: u64,
    marks_turn: u64,
    /// El resaltado que ya se buscó: se busca (y abre «Resueltos») una vez.
    revealed: Option<String>,
    /// Lo del mapa de autoridad, por organización: se reparte como lo demás.
    policy: HashMap<String, OrgPolicy>,
    policy_turn: u64,
}

/// Lo que se sabe del mapa de autoridad de una organización.
#[derive(Default, Clone)]
struct OrgPolicy {
    mode: PolicyMode,
    known: bool,
    rules: Vec<AuthorityRule>,
    actions: Vec<ActionRecord>,
}

#[derive(Deserialize)]
struct ModeWire {
    #[serde(default)]
    mode: PolicyMode,
}

/// Cuántos días atrás llega «Lo que hicieron solos».
const ACTIONS_DAYS: i64 = 7;

impl RequestsData {
    /// Si la lista de abajo se tiene que pedir: plegada, no.
    fn wants_closed(&self) -> bool {
        match self.state.filter.status {
            RequestStatusFilter::All => self.state.resolved_open,
            RequestStatusFilter::Open => false,
            RequestStatusFilter::Resolved | RequestStatusFilter::Withdrawn => true,
        }
    }

    fn reset_closed(&mut self) {
        self.closed_turn += 1;
        self.all_closed.clear();
        self.closed_next.clear();
        self.closed_org = None;
        self.state.closed_paging = RequestPaging::default();
    }
}

pub struct Requests {
    core: Core,
}

impl Core {
    pub fn requests(&self) -> Requests {
        Requests { core: self.clone() }
    }
}

impl Requests {
    fn data(&self) -> std::sync::MutexGuard<'_, RequestsData> {
        self.core.inner.requests.lock().expect("requests lock")
    }

    pub fn state(&self) -> RequestsState {
        self.data().state.clone()
    }

    fn change(&self, edit: impl FnOnce(&mut RequestsData)) {
        self.change_with(edit)
    }

    fn change_with<R>(&self, edit: impl FnOnce(&mut RequestsData) -> R) -> R {
        // La organización se lee antes de coger el candado: así no hay dos
        // candados anidados en ningún orden.
        let orgs = self.core.orgs().state();
        let me = self.core.session().map(|session| session.id).unwrap_or_default();
        let (state, out) = {
            let mut data = self.data();
            let out = edit(&mut data);
            data.state.me = me;
            Self::project(&mut data, &orgs);
            (data.state.clone(), out)
        };
        self.core.inner.listener.requests_changed(state);
        out
    }

    /// Se cambió de organización (o llegaron las organizaciones): los abiertos
    /// y el número se reparten de otra manera, sin volver a pedirlos; los de
    /// abajo son de una organización, y si se estaban mirando se piden los de
    /// la nueva.
    pub(crate) fn org_changed(&self) {
        let here = self.core.orgs().state().current_org_id;
        let reload = self.change_with(|data| {
            let moved = data.closed_org.is_some() && data.closed_org != here;
            if moved {
                data.reset_closed();
            }
            moved && data.wants_closed()
        });
        if reload {
            let requests = self.core.requests();
            tokio::spawn(async move { requests.closed_page(true).await });
        }
        let unknown = here.as_ref().is_some_and(|org| !self.data().policy.contains_key(org));
        if unknown {
            let requests = self.core.requests();
            tokio::spawn(async move { requests.refresh_policy().await });
        }
    }

    /// Reparte lo guardado según la organización que se mira.
    fn project(data: &mut RequestsData, orgs: &crate::orgs::OrgsState) {
        let here = orgs.current_org_id.as_deref();
        let mine_here = |request: &&AgentRequest| Some(request.org_id.as_str()) == here;
        let (linked_open, linked_closed): (Vec<&AgentRequest>, Vec<&AgentRequest>) = data.linked.iter().filter(mine_here).partition(|request| request.status == RequestStatus::Open);
        let policy = here.and_then(|org| data.policy.get(org)).cloned().unwrap_or_default();
        // «Míos» enseña sólo lo que necesita a una persona (clases 3 y 4), pero
        // sólo cuando el mapa manda. En sombra la clase se calcula y nada más
        // cambia: esconder un pedido de clase 1 ó 2 que el servidor sigue
        // pidiendo sería perderlo.
        let enforced = policy.mode == PolicyMode::Enforce;
        let wanted = |request: &&AgentRequest| !(enforced && data.state.scope == RequestScope::Mine) || request.needs_a_person();
        let mut open: Vec<AgentRequest> = data.all_open.iter().filter(mine_here).filter(wanted).cloned().collect();
        for request in linked_open {
            // Un enlace se enseña aunque el filtro no lo deje pasar: es lo que se pidió ver.
            if !open.iter().any(|listed| listed.code == request.code) {
                open.push(request.clone());
            }
        }
        let mut closed: Vec<AgentRequest> = linked_closed.into_iter().filter(|request| !data.all_closed.iter().any(|listed| listed.code == request.code)).cloned().collect();
        closed.extend(data.all_closed.iter().filter(mine_here).cloned());
        data.state.open = start_first(open);
        data.state.closed = closed;
        data.state.mine_count = data.team_open.iter().filter(mine_here).filter(|request| request.can_answer).filter(|request| !enforced || request.needs_a_person()).count() as i64;
        data.state.policy_mode = policy.mode;
        data.state.policy_known = policy.known;
        data.state.rules = policy.rules;
        data.state.actions = policy.actions;
        let mut elsewhere: Vec<RequestsElsewhere> = Vec::new();
        for request in data.team_open.iter().filter(|request| request.can_answer && Some(request.org_id.as_str()) != here) {
            match elsewhere.iter_mut().find(|entry| entry.org_id == request.org_id) {
                Some(entry) => entry.count += 1,
                None => {
                    // Sin su nombre no se avisa: un uuid no dice nada.
                    let Some(org_name) = orgs.orgs.iter().find(|org| org.id == request.org_id).map(|org| org.name.clone()) else { continue };
                    elsewhere.push(RequestsElsewhere { org_id: request.org_id.clone(), org_name, count: 1 });
                }
            }
        }
        data.state.elsewhere = elsewhere;
        data.state.waiting_on = waiting_of(&data.team_open);
    }

    /// Pone «Por atender» delante, con ese pedido resaltado si se da. Es de
    /// «Trabajo»: deja comunicación, Plataforma y la documentación. Con texto
    /// sin guardar en un documento no se va (se pregunta, `doc_edit`), y
    /// devuelve `false`.
    pub fn show(&self, highlight: Option<String>) -> bool {
        if self.core.docs().held_back(DocLeave::AllWork) {
            return false;
        }
        self.core.docs().close_now();
        self.core.docs().leave_module();
        self.core.comms().leave();
        self.core.platform().leave();
        self.core.overview().leave();
        self.core.notes().leave();
        let highlight = highlight.map(|code| code.to_lowercase());
        self.change(|data| {
            data.state.on_screen = true;
            if data.state.highlight != highlight {
                data.revealed = None;
            }
            data.state.highlight = highlight;
        });
        true
    }

    /// Volver a las tareas. Lo cargado se queda para la vuelta.
    pub fn leave(&self) {
        if self.data().state.on_screen {
            self.change(|data| {
                data.state.on_screen = false;
                data.state.highlight = None;
                data.revealed = None;
            });
        }
    }

    /// Cambia de filtro y trae el suyo. Lo de antes no se enseña mientras:
    /// los de otro filtro no son lo que se pidió.
    pub async fn set_scope(&self, scope: RequestScope) {
        if self.data().state.scope == scope {
            return;
        }
        self.change(|data| {
            data.state.scope = scope;
            Self::forget_lists(data);
        });
        self.load().await;
    }

    /// Cambia los filtros: se vuelve a la primera página de lo filtrado.
    pub async fn set_filter(&self, filter: RequestFilter) {
        if self.data().state.filter == filter {
            return;
        }
        self.change(|data| {
            data.state.filter = filter;
            Self::forget_lists(data);
        });
        self.load().await;
    }

    fn forget_lists(data: &mut RequestsData) {
        data.list_turn += 1;
        data.list_loading = false;
        data.all_open.clear();
        data.open_next.clear();
        data.linked.clear();
        data.state.open_paging = RequestPaging::default();
        data.state.loaded = false;
        data.reset_closed();
    }

    /// Despliega o pliega «Resueltos». Desplegarlo la primera vez pide su
    /// primera página; plegado no se pide nada.
    pub async fn set_resolved_open(&self, open: bool) {
        let first = self.change_with(|data| {
            data.state.resolved_open = open;
            open && data.wants_closed() && !data.state.closed_paging.loaded && !data.state.closed_paging.loading
        });
        if first {
            self.closed_page(true).await;
        }
    }

    fn list_path(scope: RequestScope, filter: &RequestFilter, status: &str, limit: usize, cursor: &str, org: Option<&str>) -> String {
        let mut path = format!("/api/v1/requests?scope={}&status={status}{}&limit={limit}&cursor={}", scope.query(), filter.query(), crate::chat::query_escaped(cursor));
        if let Some(org) = org {
            path.push_str("&orgId=");
            path.push_str(&crate::chat::query_escaped(org));
        }
        path
    }

    async fn fetch(&self, path: &str) -> Result<(Vec<AgentRequest>, String), ApiError> {
        self.core.get::<PageWire>(path).await.map(PageWire::split)
    }

    /// Trae la primera página de los abiertos del filtro de ahora y, si
    /// «Resueltos» está desplegado, la primera de los de abajo. Es la carga
    /// entera: al entrar, al cambiar de filtro, al volver de una caída.
    pub async fn load(&self) {
        let (scope, filter, turn) = self.change_with(|data| {
            data.list_turn += 1;
            data.list_loading = true;
            data.state.open_paging.loading = data.state.filter.status.shows_open();
            (data.state.scope, data.state.filter.clone(), data.list_turn)
        });
        let open = match filter.status.shows_open() {
            true => Some(self.fetch(&Self::list_path(scope, &filter, "open", OPEN_PAGE, "", None)).await),
            false => None,
        };
        let applied = self.change_with(|data| {
            if data.list_turn != turn || data.state.scope != scope || data.state.filter != filter {
                return false;
            }
            data.list_loading = false;
            match open {
                Some(Err(_)) => {
                    data.state.failed = true;
                    data.state.open_paging.loading = false;
                    return true;
                }
                Some(Ok((requests, next))) => {
                    data.state.open_paging = RequestPaging { loaded: true, loading: false, failed: false, more: !next.is_empty() };
                    data.all_open = requests;
                    data.open_next = next;
                }
                None => {
                    data.state.open_paging = RequestPaging { loaded: true, ..Default::default() };
                    data.all_open.clear();
                    data.open_next.clear();
                }
            }
            data.state.loaded = true;
            data.state.failed = false;
            data.reset_closed();
            true
        });
        if !applied {
            return;
        }
        if self.data().wants_closed() {
            self.closed_page(true).await;
        }
        self.reveal().await;
        self.refresh_policy().await;
    }

    /// La página siguiente de lo que se está leyendo: de los abiertos si les
    /// quedan, y si no, de los de abajo. Una sola petición por lista a la vez:
    /// el scroll pide muchas veces seguidas, y la segunda no sale.
    pub async fn load_more(&self) {
        let (open_more, closed_first) = {
            let data = self.data();
            let paging = data.state.open_paging;
            (data.state.filter.status.shows_open() && paging.loaded && paging.more, !data.state.closed_paging.loaded)
        };
        if open_more {
            self.open_page().await;
        } else if self.data().wants_closed() {
            self.closed_page(closed_first).await;
        }
    }

    async fn open_page(&self) {
        let Some((scope, filter, cursor, turn)) = self.change_with(|data| {
            let paging = &mut data.state.open_paging;
            if paging.loading || !paging.more || data.open_next.is_empty() {
                return None;
            }
            paging.loading = true;
            paging.failed = false;
            Some((data.state.scope, data.state.filter.clone(), data.open_next.clone(), data.list_turn))
        }) else {
            return;
        };
        let page = self.fetch(&Self::list_path(scope, &filter, "open", OPEN_PAGE, &cursor, None)).await;
        self.change(|data| {
            if data.list_turn != turn || data.open_next != cursor {
                return;
            }
            let paging = &mut data.state.open_paging;
            paging.loading = false;
            match page {
                Ok((requests, next)) => {
                    paging.more = !next.is_empty();
                    for request in requests {
                        if !data.all_open.iter().any(|listed| listed.code == request.code) {
                            data.all_open.push(request);
                        }
                    }
                    data.open_next = next;
                }
                Err(_) => paging.failed = true,
            }
        });
    }

    /// Una página de los de abajo: la primera (`first`) o la siguiente.
    async fn closed_page(&self, first: bool) {
        let here = self.core.orgs().state().current_org_id;
        let Some((scope, filter, status, cursor, turn)) = self.change_with(|data| {
            let paging = data.state.closed_paging;
            let status = data.state.filter.status.closed_query()?;
            if paging.loading || (!first && (!paging.more || data.closed_next.is_empty())) {
                return None;
            }
            if first {
                data.reset_closed();
            }
            data.closed_org = here.clone();
            data.state.closed_paging.loading = true;
            data.state.closed_paging.failed = false;
            Some((data.state.scope, data.state.filter.clone(), status, data.closed_next.clone(), data.closed_turn))
        }) else {
            return;
        };
        // Sin organización no hay de cuál pedirlos.
        let page = match here.as_deref() {
            Some(org) => self.fetch(&Self::list_path(scope, &filter, status, CLOSED_PAGE, &cursor, Some(org))).await,
            None => Ok((Vec::new(), String::new())),
        };
        self.change(|data| {
            if data.closed_turn != turn || data.closed_next != cursor {
                return;
            }
            let paging = &mut data.state.closed_paging;
            paging.loading = false;
            match page {
                Ok((requests, next)) => {
                    paging.loaded = true;
                    paging.more = !next.is_empty();
                    for request in requests {
                        match data.all_closed.iter_mut().find(|listed| listed.code == request.code) {
                            Some(listed) => *listed = request,
                            None => data.all_closed.push(request),
                        }
                    }
                    data.closed_next = next;
                }
                Err(_) => paging.failed = true,
            }
        });
    }

    /// El pedido al que llevó un enlace, si no está en lo cargado: se pide
    /// suelto por su código, y si está resuelto se despliega «Resueltos». Una
    /// vez por enlace: que luego se conteste no vuelve a abrir nada.
    async fn reveal(&self) {
        let Some((code, scope, filter)) = self.change_with(|data| {
            let code = data.state.highlight.clone()?;
            if data.revealed.as_ref() == Some(&code) {
                return None;
            }
            data.revealed = Some(code.clone());
            if data.state.open.iter().any(|request| request.code == code) {
                return None;
            }
            if data.state.closed.iter().any(|request| request.code == code) {
                data.state.resolved_open = true;
                return None;
            }
            Some((code, data.state.scope, data.state.filter.clone()))
        }) else {
            return;
        };
        let Ok(request) = self.core.get::<AgentRequest>(&format!("/api/v1/requests/{}", crate::chat::query_escaped(&code))).await else { return };
        let first = self.change_with(|data| {
            if data.state.highlight.as_deref() != Some(code.as_str()) {
                return false;
            }
            // El enlace se enseña con el filtro con el que se abrió, aunque
            // éste no lo deje pasar: es lo que se pidió ver. Cambiar de
            // filtro lo suelta (`forget_lists`), también si cambia mientras
            // llegaba: puesto ahora, se quedaría pegado a uno que no lo pidió.
            if data.state.scope != scope || data.state.filter != filter {
                return false;
            }
            let closed = request.status != RequestStatus::Open;
            data.linked.retain(|listed| listed.code != request.code);
            data.linked.push(request);
            if closed {
                data.state.resolved_open = true;
            }
            closed && data.wants_closed() && !data.state.closed_paging.loaded && !data.state.closed_paging.loading
        });
        if first {
            self.closed_page(true).await;
        }
    }

    /// El número y las marcas «espera a…», de los abiertos de todos. Un fallo
    /// deja los de antes: son un extra, no algo por lo que interrumpir.
    pub async fn refresh_marks(&self) {
        let turn = {
            let mut data = self.data();
            data.marks_turn += 1;
            data.marks_turn
        };
        let Ok(open) = self.core.get_list::<AgentRequest>("/api/v1/requests?scope=team&status=open").await else { return };
        self.change(|data| {
            if data.marks_turn != turn {
                return;
            }
            data.team_open = open;
        });
    }

    /// El modo, las reglas y lo que los agentes hicieron solos en la
    /// organización que se mira. Un fallo deja lo de antes: es un extra, y
    /// sin él los pedidos se enseñan como siempre.
    pub async fn refresh_policy(&self) {
        let Some(org) = self.core.orgs().state().current_org_id else { return };
        let turn = {
            let mut data = self.data();
            data.policy_turn += 1;
            data.policy_turn
        };
        let escaped = crate::chat::query_escaped(&org);
        let since = (chrono::Utc::now() - chrono::Duration::days(ACTIONS_DAYS)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let mode = self.core.get::<ModeWire>(&format!("/api/v1/authority/mode?orgId={escaped}")).await;
        let rules = self.core.get_list::<AuthorityRule>(&format!("/api/v1/authority/rules?orgId={escaped}")).await;
        let actions = self.core.get_list::<ActionRecord>(&format!("/api/v1/actions?orgId={escaped}&since={}&limit=50", crate::chat::query_escaped(&since))).await;
        self.change(|data| {
            if data.policy_turn != turn {
                return;
            }
            let entry = data.policy.entry(org.clone()).or_default();
            if let Ok(mode) = mode {
                entry.mode = mode.mode;
                entry.known = true;
            }
            if let Ok(rules) = rules {
                entry.rules = rules;
            }
            if let Ok(actions) = actions {
                entry.actions = actions.into_iter().filter(|action| action.class == 2).collect();
            }
        });
    }

    /// «No debió llegarme»: la marca la guarda el servidor (sólo la persona
    /// a quien se le pidió) y el pedido se queda donde estaba, con la marca.
    pub async fn mark_misrouted(&self, code: &str, reason: MisroutedReason, note: &str) -> Result<AgentRequest, ApiError> {
        let body = serde_json::json!({ "reason": reason.wire(), "note": note.trim() });
        let done: AgentRequest = self.core.call("POST", &format!("/api/v1/requests/{code}/misrouted"), Some(body)).await?;
        self.change(|data| Self::replace(data, &done));
        Ok(done)
    }

    /// Cambiar una regla del mapa: escribe la nueva con `supersedes` y vuelve a
    /// leer el mapa. Lo mira el servidor (admin, en persona, regla no fija);
    /// aquí sólo se niega lo que no tiene nada que mandar.
    pub async fn replace_rule(&self, rule: &AuthorityRule, class: i64, why: &str) -> Result<(), ApiError> {
        let org = self.core.orgs().state().current_org_id.unwrap_or_default();
        let Some(body) = rule_replacement(&org, rule, class, why) else {
            return Err(ApiError::Storage("nothing to replace".into()));
        };
        match self.core.call::<serde_json::Value>("POST", "/api/v1/authority/rules", Some(body)).await {
            Ok(_) => {}
            Err(error) => {
                // Otra persona ya la reemplazó: sin releer, la regla vieja se queda en pantalla y cada reintento da el mismo 409.
                if matches!(&error, ApiError::Server { code, .. } if code == "authority-rule-replaced") {
                    self.refresh_policy().await;
                }
                return Err(error);
            }
        }
        self.refresh_policy().await;
        Ok(())
    }

    /// Si un pedido cerrado entra en la lista de abajo tal como se mira.
    fn closed_admits(&self, data: &RequestsData, request: &AgentRequest) -> bool {
        let mine = self.core.session().map(|session| session.id).unwrap_or_default();
        data.state.filter.status.admits(request.status)
            && data.state.filter.admits(request)
            && (data.state.scope == RequestScope::Team || request.requested_of.id == mine)
            && (data.closed_org.is_none() || data.closed_org.as_deref() == Some(request.org_id.as_str()))
    }

    /// Contesta. Sale bien → pasa a «Resueltos» en el acto, y baja el número
    /// y la marca de su tarea; el evento que manda el servidor lo confirma.
    /// Lo que el tipo exige y falta (`build_answer`) ni se manda.
    pub async fn answer(&self, code: &str, draft: AnswerDraft) -> Result<AgentRequest, ApiError> {
        let Some(answer) = build_answer(&draft) else {
            return Err(ApiError::Server { status: 400, code: "request-invalid".into(), message: "missing what this kind needs".into() });
        };
        // A decline has its own route: a server without it answers 404 and
        // stores nothing, where /answer would save a bare «done».
        let (route, body) = match answer.declined {
            true => ("decline", serde_json::json!({ "reason": answer.reason })),
            false => ("answer", serde_json::to_value(&answer).unwrap_or_default()),
        };
        let done: AgentRequest = match self.core.call("POST", &format!("/api/v1/requests/{code}/{route}"), Some(body)).await {
            Ok(done) => done,
            Err(error) => {
                // «not-found» is a server that has the route and not the request.
                if answer.declined && matches!(&error, ApiError::Server { status: 404, code, .. } if code != "not-found") {
                    let message = "this server cannot store a decline yet".into();
                    return Err(ApiError::Server { status: 404, code: "request-decline-unsupported".into(), message });
                }
                // The card did not know yet: read it again so it shows what changed.
                if matches!(&error, ApiError::Server { code, .. } if code == "source-check-stale") {
                    self.open_changed().await;
                }
                return Err(error);
            }
        };
        self.settle(done.clone());
        Ok(done)
    }

    /// «Preguntar»: the question goes to a session through the linked computer.
    /// It answers nothing; the card shows the thread the server sends back.
    pub async fn ask(&self, code: &str, question: &str) -> Result<AgentRequest, ApiError> {
        let body = serde_json::json!({ "text": question.trim() });
        let done: AgentRequest = self.core.call("POST", &format!("/api/v1/requests/{code}/questions"), Some(body)).await?;
        self.change(|data| Self::replace(data, &done));
        Ok(done)
    }

    /// «No longer needed» on a doubtful request: it is withdrawn as already done.
    pub async fn no_longer_needed(&self, code: &str) -> Result<AgentRequest, ApiError> {
        let body = serde_json::json!({ "reason": "already_done" });
        let done: AgentRequest = self.core.call("POST", &format!("/api/v1/requests/{code}/withdraw"), Some(body)).await?;
        self.settle(done.clone());
        Ok(done)
    }

    /// «Still needed»: the server drops the doubt.
    pub async fn still_needed(&self, code: &str) -> Result<AgentRequest, ApiError> {
        let done: AgentRequest = self.core.call("POST", &format!("/api/v1/requests/{code}/keep"), None).await?;
        self.change(|data| Self::replace(data, &done));
        Ok(done)
    }

    /// Brings back what cac withdrew on its own.
    pub async fn reopen(&self, code: &str) -> Result<AgentRequest, ApiError> {
        let done: AgentRequest = self.core.call("POST", &format!("/api/v1/requests/{code}/reopen"), None).await?;
        self.change(|data| {
            data.all_closed.retain(|listed| listed.code != done.code);
            data.linked.retain(|listed| listed.code != done.code);
        });
        self.open_changed().await;
        Ok(done)
    }

    fn replace(data: &mut RequestsData, done: &AgentRequest) {
        for list in [&mut data.all_open, &mut data.all_closed, &mut data.linked, &mut data.team_open] {
            for listed in list.iter_mut().filter(|listed| listed.code == done.code) {
                *listed = done.clone();
            }
        }
    }

    /// Sube la captura de un pedido de prueba a la tarea del pedido
    /// (`RequestCard.tsx` la sube a la tarea, no al pedido) y devuelve su ruta
    /// y su nombre para mandarla con la respuesta. Sólo imágenes: un HEIC se
    /// pasó a JPEG antes, y uno que no se pudo es de lo que el servidor guarda
    /// como un fichero, no de lo que se enseña como captura.
    pub async fn attach_screenshot(&self, task_id: &str, file_name: &str, bytes: Vec<u8>) -> Result<Screenshot, ApiError> {
        crate::task::attachment_fits(bytes.len() as u64)?;
        if crate::task::image_type(&bytes).is_none() {
            return Err(ApiError::Server { status: 400, code: "not-an-image".into(), message: "That file is not an image".into() });
        }
        let (content_type, body) = crate::task::multipart(file_name, &bytes);
        self.core.upload(&format!("/api/v1/tasks/{task_id}/attachments"), &content_type, body).await
    }

    /// Un pedido que se cerró: sale de los abiertos y entra arriba en los de
    /// abajo, si es de lo que se mira. Entra como suelto (arriba, mientras
    /// ninguna página lo traiga): así la primera página, si llega después, no
    /// se lo lleva.
    fn settle(&self, done: AgentRequest) {
        let admitted = {
            let data = self.data();
            self.closed_admits(&data, &done)
        };
        self.change(|data| {
            data.all_open.retain(|request| request.code != done.code);
            data.all_closed.retain(|request| request.code != done.code);
            data.linked.retain(|request| request.code != done.code || request.status != RequestStatus::Open);
            data.team_open.retain(|request| request.code != done.code);
            if admitted {
                data.linked.retain(|request| request.code != done.code);
                data.linked.push(done);
            }
        });
    }

    /// Los ficheros de un pedido con su contenido, que la lista no trae: se
    /// piden al detalle por su código.
    /// Con la versión que trae el detalle: si el pedido se rehízo después de
    /// la lista, el contenido es de la nueva.
    pub async fn files_of(&self, code: &str) -> Result<RequestFiles, ApiError> {
        let request: AgentRequest = self.core.get(&format!("/api/v1/requests/{code}")).await?;
        Ok(RequestFiles { version: request.version, files: request.body.files })
    }

    /// Abre la tarea del pedido, en su organización.
    pub async fn open_task(&self, request: &AgentRequest) -> bool {
        self.core.inbox().open(&format!("/tasks?task={}", request.task.id), &request.org_id).await
    }

    /// Un pedido nuevo o rehecho: se vuelven a pedir los abiertos, tantos
    /// como se tenían (no se pierde lo que el scroll ya trajo), sin tocar los
    /// de abajo. Si la carga entera aún está en camino, puede haber salido
    /// antes del pedido: se vuelve a pedir entera. Si la lista no se enseña o
    /// nunca se pidió, sólo el número: no se sube el turno de nadie.
    async fn open_changed(&self) {
        enum Next {
            Marks,
            Load,
            Open(RequestScope, RequestFilter, u64, usize, bool),
        }
        let next = self.change_with(|data| {
            if !data.state.filter.status.shows_open() {
                return Next::Marks;
            }
            if data.list_loading {
                return Next::Load;
            }
            if !data.state.loaded {
                return Next::Marks;
            }
            data.list_turn += 1;
            Next::Open(data.state.scope, data.state.filter.clone(), data.list_turn, data.all_open.len(), data.state.open_paging.loading)
        });
        let (scope, filter, turn, count, paging_was_loading) = match next {
            Next::Marks => return self.refresh_marks().await,
            Next::Load => return self.reload_with_list().await,
            Next::Open(scope, filter, turn, count, loading) => (scope, filter, turn, count, loading),
        };
        let limit = count.clamp(OPEN_PAGE, MAX_PAGE);
        let path = Self::list_path(scope, &filter, "open", limit, "", None);
        let (open, _) = tokio::join!(self.fetch(&path), self.refresh_marks());
        self.change(|data| {
            if data.list_turn != turn || data.state.scope != scope || data.state.filter != filter {
                return;
            }
            // La página siguiente que estuviera en camino se tiró al subir el
            // turno: lo suyo es esto, y el scroll puede volver a pedir.
            let paging = &mut data.state.open_paging;
            paging.loading = false;
            match open {
                Ok((requests, next)) => {
                    paging.failed = false;
                    paging.more = !next.is_empty();
                    data.all_open = requests;
                    data.open_next = next;
                }
                // Lo cargado sigue valiendo, y su cursor también. Si se tiró
                // una página, se dice como su fallo: «Reintentar» la pide.
                Err(_) => paging.failed |= paging_was_loading,
            }
        });
    }

    /// Un pedido contestado o retirado en otro sitio: sale de los abiertos y,
    /// si los de abajo están cargados, se pide suelto para ponerlo arriba.
    async fn closed_elsewhere(&self, code: String) {
        let closed_loaded = self.change_with(|data| {
            data.all_open.retain(|request| request.code != code);
            data.state.closed_paging.loaded
        });
        let fetched = async {
            if !closed_loaded {
                return None;
            }
            self.core.get::<AgentRequest>(&format!("/api/v1/requests/{}", crate::chat::query_escaped(&code))).await.ok()
        };
        let (done, _) = tokio::join!(fetched, self.refresh_marks());
        if let Some(done) = done.filter(|done| done.status != RequestStatus::Open) {
            self.settle(done);
        }
    }

    /// Un agente pidió que se mire ya: delante, resaltado, y el «lo
    /// enseñé» que espera el MCP. Sin enseñarlo (un documento a medio
    /// escribir) no se dice que se enseñó.
    async fn open_asked(&self, ask: OpenAsk) {
        if ask.code.is_empty() || ask.nonce.is_empty() {
            return;
        }
        let code = ask.code.to_lowercase();
        // La lista sólo trae la organización que se mira: se cambia a la del
        // pedido antes de enseñarlo, o su tarjeta no estaría y se diría
        // «enseñé» de algo que nadie tiene delante.
        let Some(org_id) = self.org_of(&code).await else { return };
        if Some(org_id.as_str()) != self.core.orgs().state().current_org_id.as_deref() && !self.core.switch_org(&org_id).await {
            return;
        }
        if !self.show(Some(code.clone())) {
            return;
        }
        self.core.inner.listener.show_request(code.clone());
        let path = format!("/api/v1/requests/{code}/opened");
        let _ = self.core.call_ok("POST", &path, Some(serde_json::json!({ "nonce": ask.nonce }))).await;
        self.reload_with_list().await;
    }

    /// De qué organización es un pedido, mirando lo guardado y, si no está
    /// (uno recién creado), lo que dice el servidor.
    async fn org_of(&self, code: &str) -> Option<String> {
        let find = |data: &RequestsData| {
            data.team_open.iter().chain(&data.all_open).chain(&data.all_closed).chain(&data.linked).find(|request| request.code == code).map(|request| request.org_id.clone())
        };
        if let Some(org_id) = find(&self.data()) {
            return Some(org_id);
        }
        self.refresh_marks().await;
        find(&self.data())
    }

    async fn reload_with_list(&self) {
        tokio::join!(self.refresh_marks(), self.load());
    }

    pub(crate) fn server_event(&self, event: &ServerEvent) {
        match event.event.as_str() {
            "request:created" | "request:updated" => {
                let requests = self.core.requests();
                tokio::spawn(async move { requests.open_changed().await });
            }
            "request:answered" | "request:withdrawn" => {
                let code = serde_json::from_str::<OpenAsk>(&event.data).map(|ask| ask.code.to_lowercase()).unwrap_or_default();
                let requests = self.core.requests();
                tokio::spawn(async move { requests.closed_elsewhere(code).await });
            }
            "request:open" => {
                let Ok(ask) = serde_json::from_str::<OpenAsk>(&event.data) else { return };
                let requests = self.core.requests();
                tokio::spawn(async move { requests.open_asked(ask).await });
            }
            _ => {}
        }
    }

    /// Al entrar, y al volver de una caída: lo que pasó sin stream no llegó.
    pub(crate) async fn refresh(&self) {
        if self.data().state.loaded {
            self.reload_with_list().await;
        } else {
            self.refresh_marks().await;
        }
    }

    /// Al salir: los pedidos de una persona no son de la siguiente.
    pub(crate) fn clear(&self) {
        self.change(|data| *data = RequestsData::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(code: &str, task: &str, of: &str) -> AgentRequest {
        AgentRequest {
            code: code.into(),
            task: RequestTask { id: task.into(), ..Default::default() },
            requested_of: RequestPerson { id: of.to_lowercase(), name: of.into() },
            ..Default::default()
        }
    }

    /// Lo que se manda por cada botón. Roturas que atrapa: rechazar sin
    /// motivo; «no funciona» sin nota; aprobar «editado» con el mismo texto
    /// (diría «con cambios» sin haberlos); un editado vacío que aprueba
    /// nada; recortar el principio de la salida pegada (su sangría es parte
    /// de ella); mandar campos de otro tipo.
    #[test]
    fn each_button_sends_what_its_kind_needs() {
        let draft = "Hola equipo".to_string();
        assert_eq!(build_answer(&AnswerDraft::Approve { edited: None, original: draft.clone() }), Some(RequestAnswer { approved: Some(true), ..Default::default() }));
        assert_eq!(build_answer(&AnswerDraft::Approve { edited: Some("  Hola equipo \n".into()), original: draft.clone() }), Some(RequestAnswer { approved: Some(true), ..Default::default() }), "sin cambios no es editar");
        assert_eq!(build_answer(&AnswerDraft::Approve { edited: Some("Hola, equipo".into()), original: draft.clone() }).unwrap().final_text, "Hola, equipo");
        assert_eq!(build_answer(&AnswerDraft::Approve { edited: Some("  ".into()), original: draft }), None);
        assert_eq!(build_answer(&AnswerDraft::Reject { reason: " ".into() }), None);
        assert_eq!(build_answer(&AnswerDraft::Reject { reason: " tono ".into() }), Some(RequestAnswer { approved: Some(false), reason: "tono".into(), ..Default::default() }));
        let fails = |note: &str, shot: &str| AnswerDraft::Fails { note: note.into(), screenshot_url: shot.into() };
        assert_eq!(build_answer(&fails("", "")), None);
        assert_eq!(build_answer(&fails("", "/api/v1/tasks/t1/attachments/a1/raw")), None);
        assert_eq!(build_answer(&fails("sale 18:40", "")).unwrap().works, Some(false));
        assert_eq!(build_answer(&AnswerDraft::Works { note: "".into(), screenshot_url: "".into() }), Some(RequestAnswer { works: Some(true), ..Default::default() }));
        // La captura viaja con la respuesta, y una vacía no se manda.
        let shot = "/api/v1/tasks/t1/attachments/a1/raw";
        assert_eq!(build_answer(&fails("sale 18:40", shot)).unwrap().screenshot_url, shot);
        assert_eq!(build_answer(&AnswerDraft::Works { note: "".into(), screenshot_url: shot.into() }).unwrap().screenshot_url, shot);
        let sent = serde_json::to_value(build_answer(&fails("sale 18:40", "")).unwrap()).unwrap();
        assert!(sent.get("screenshotUrl").is_none(), "{sent}");
        assert_eq!(build_answer(&AnswerDraft::Choose { option: "B".into(), note: "".into() }), Some(RequestAnswer { option: "B".into(), ..Default::default() }));
        let done = build_answer(&AnswerDraft::Done { note: "".into(), output: "  ok\n  hecho\n\n".into() }).unwrap();
        assert_eq!(done.output, "  ok\n  hecho");
        assert_eq!(serde_json::to_value(&done).unwrap(), serde_json::json!({ "output": "  ok\n  hecho" }), "sólo lo que va");
    }

    /// Los ficheros de un pedido llegan con su contenido exacto y cada uno va
    /// a su sitio; uno viejo sin `files` se lee igual (command-and-control-567).
    ///
    /// Roturas que atrapa: perder `files` al leer el cable; poner un `undo`
    /// junto al comando; poner junto al comando un papel desconocido.
    #[test]
    fn the_files_of_a_request_arrive_whole_and_each_goes_to_its_place() {
        let body: RequestBody = serde_json::from_value(serde_json::json!({
            "command": "pegar", "where": "Supabase",
            "files": [
                { "name": "apply.sql", "content": "update t set x = 1;\n", "role": "apply" },
                { "name": "restore.sql", "content": "update t set x = 0;\n", "role": "undo" },
                { "name": "notes.md", "content": "# n" },
                { "name": "later.sql", "content": "x", "role": "verify" }
            ]
        }))
        .unwrap();
        assert_eq!(body.files[0], RequestFile { name: "apply.sql".into(), content: "update t set x = 1;\n".into(), role: "apply".into(), size: 0 });
        let slots: Vec<RequestFileSlot> = body.files.iter().map(RequestFile::slot).collect();
        assert_eq!(slots, [RequestFileSlot::Apply, RequestFileSlot::Undo, RequestFileSlot::Other, RequestFileSlot::Other]);
        let old: RequestBody = serde_json::from_value(serde_json::json!({ "command": "make", "where": "gstd" })).unwrap();
        assert!(old.files.is_empty());
    }

    /// La marca de cada tarea. Roturas que atrapa: repetir a la misma persona
    /// con dos pedidos; contar los cerrados; juntar las de dos tareas.
    #[test]
    fn each_task_says_who_it_waits_on_once() {
        let mut closed = request("req-3", "t1", "Luis");
        closed.status = RequestStatus::Answered;
        let open = [request("req-1", "t1", "Ana"), request("req-2", "t1", "Ana"), closed, request("req-4", "t2", "Luis"), request("req-5", "t1", "Bea")];
        let waiting = waiting_of(&open);
        assert_eq!(waiting.get("t1"), Some(&vec!["Ana".to_string(), "Bea".to_string()]));
        assert_eq!(waiting.get("t2"), Some(&vec!["Luis".to_string()]));
        assert_eq!(waiting_label(&waiting["t1"], Locale::Es).as_deref(), Some("Espera a Ana, Bea"));
        assert_eq!(waiting_label(&[], Locale::Es), None);
    }

    /// Cómo quedó. Roturas que atrapa: decir «aprobado» de uno retirado;
    /// «con cambios» sin `edited`; un rechazo sin su motivo.
    #[test]
    fn a_closed_request_says_how_it_ended() {
        let mut approved = request("req-1", "t1", "Ana");
        approved.kind = RequestKind::ApproveMessage;
        approved.status = RequestStatus::Answered;
        approved.answer = Some(RequestAnswer { approved: Some(true), ..Default::default() });
        assert_eq!(request_outcome(&approved, Locale::Es), "Aprobado");
        approved.answer.as_mut().unwrap().edited = true;
        assert_eq!(request_outcome(&approved, Locale::Es), "Aprobado con cambios");
        approved.answer = Some(RequestAnswer { approved: Some(false), reason: "tono".into(), ..Default::default() });
        assert_eq!(request_outcome(&approved, Locale::Es), "Rechazado: tono");
        approved.status = RequestStatus::Withdrawn;
        assert_eq!(request_outcome(&approved, Locale::Es), "Retirado por el agente");
    }

    /// Lo que manda el servidor se lee entero. Roturas que atrapa: perder
    /// `where` (palabra reservada) o `ref`; un tipo nuevo que rompe la lista
    /// entera en vez de llegar como desconocido.
    #[test]
    fn the_wire_reads_where_ref_and_unknown_kinds() {
        let raw = serde_json::json!({
            "id": "1", "code": "req-ab12", "orgId": "o1", "kind": "run", "summary": "s", "status": "open", "canAnswer": true,
            "task": { "id": "t1", "ref": "cac-12", "title": "T", "priority": "high", "status": "in_progress", "link": "/tasks?task=t1" },
            "body": { "command": "ls", "where": "gstd" }, "requestedOf": { "id": "u1", "name": "Ana" }, "requestedBy": { "id": "u2", "name": "Bot" },
            "createdAt": "2026-11-24T10:00:00Z", "updatedAt": "2026-11-24T10:00:00Z", "version": 1, "link": "/requests?open=req-ab12"
        });
        let request: AgentRequest = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!((request.kind, request.body.where_.as_str(), request.task.r#ref.as_str()), (RequestKind::Run, "gstd", "cac-12"));
        assert_eq!(request.task_line(), "cac-12 · T");
        let mut other = raw;
        other["kind"] = serde_json::json!("sign");
        assert_eq!(serde_json::from_value::<AgentRequest>(other).unwrap().kind, RequestKind::Unknown);
    }

    fn classed(code: &str, class: i64) -> AgentRequest {
        AgentRequest { class, ..request(code, "t1", "Ana") }
    }

    fn project_with(mode: PolicyMode, scope: RequestScope, open: Vec<AgentRequest>) -> RequestsData {
        let mut data = RequestsData { all_open: open.clone(), team_open: open, ..Default::default() };
        data.state.scope = scope;
        data.policy.insert("org-1".into(), OrgPolicy { mode, known: true, ..Default::default() });
        for request in data.all_open.iter_mut().chain(data.team_open.iter_mut()) {
            request.org_id = "org-1".into();
            request.can_answer = true;
        }
        let orgs = crate::orgs::OrgsState { current_org_id: Some("org-1".into()), ..Default::default() };
        Requests::project(&mut data, &orgs);
        data
    }

    fn codes(requests: &[AgentRequest]) -> Vec<&str> {
        requests.iter().map(|request| request.code.as_str()).collect()
    }

    /// «Míos» enseña sólo las clases 3 y 4 cuando el mapa manda, y el número
    /// del panel cuenta lo mismo; «Equipo» lo enseña todo, y en sombra o
    /// apagado nada se esconde (el servidor sigue pidiendo esos pedidos).
    ///
    /// Roturas que atrapa: dejar pasar las clases 1 y 2 en `enforce`; contar
    /// en el número lo que la lista esconde; filtrar también «Equipo»;
    /// filtrar en sombra (un pedido que el servidor sigue esperando
    /// desaparecería).
    #[test]
    fn mine_shows_only_classes_three_and_four() {
        let all = vec![classed("req-1", 1), classed("req-2", 2), classed("req-3", 3), classed("req-4", 4)];
        let enforce = project_with(PolicyMode::Enforce, RequestScope::Mine, all.clone());
        assert_eq!(codes(&enforce.state.open), ["req-3", "req-4"]);
        assert_eq!(enforce.state.mine_count, 2, "el número cuenta lo mismo que la lista");
        assert_eq!(codes(&project_with(PolicyMode::Enforce, RequestScope::Team, all.clone()).state.open), ["req-1", "req-2", "req-3", "req-4"]);
        for mode in [PolicyMode::Shadow, PolicyMode::Off] {
            let kept = project_with(mode, RequestScope::Mine, all.clone());
            assert_eq!(kept.state.open.len(), 4, "{mode:?} no esconde nada");
            assert_eq!(kept.state.mine_count, 4);
        }
    }

    /// Un pedido sin clase (de antes del mapa, o con un número que esta
    /// versión no conoce) cuenta como 4: sigue siendo de una persona.
    ///
    /// Roturas que atrapa: tratar el 0 como clase baja (los viejos
    /// desaparecerían de «Míos» al encender `enforce`); aceptar un 7 como
    /// clase; dar clase de verdad (y chip) a uno que no la declaró.
    #[test]
    fn a_request_without_class_counts_as_four() {
        for class in [0, 5, 7, -1] {
            let request = classed("req-1", class);
            assert_eq!(request.effective_class(), CLASS_HUMAN, "clase {class}");
            assert!(request.needs_a_person());
            assert!(!request.has_class(), "no declaró su acción: sin chip");
        }
        let kept = project_with(PolicyMode::Enforce, RequestScope::Mine, vec![classed("req-1", 0)]);
        assert_eq!(codes(&kept.state.open), ["req-1"]);
        assert!(classed("req-2", 2).has_class() && !classed("req-2", 2).needs_a_person());
    }

    fn a_rule(locked: bool) -> AuthorityRule {
        AuthorityRule { id: "r1".into(), action: "message.team".into(), surface: "team:*".into(), class: 3, locked, promotable: true, owner_kind: "users".into(), owner_user_ids: vec!["u1".into()], fallback_after_minutes: 60, source: "fuente".into(), ..Default::default() }
    }

    /// Roturas que atrapa: el botón a quien no es admin; una regla fija que se
    /// ofrece abierta; una abierta que sale apagada.
    #[test]
    fn only_an_admin_is_offered_the_change_and_a_locked_rule_is_not_open() {
        assert_eq!(rule_change(&a_rule(false), false), RuleChange::Hidden);
        assert_eq!(rule_change(&a_rule(true), false), RuleChange::Hidden);
        assert_eq!(rule_change(&a_rule(true), true), RuleChange::Locked);
        assert_eq!(rule_change(&a_rule(false), true), RuleChange::Open);
    }

    /// Roturas que atrapa: perder `supersedes`; mandar sin porqué; mandar
    /// una clase fuera de 1 a 4 o la misma; tocar una fija; soltar los demás
    /// campos (dueños, relevo, fuente) al reemplazar.
    #[test]
    fn a_replacement_carries_supersedes_and_the_why_and_keeps_the_rest() {
        let body = rule_replacement("o1", &a_rule(false), 2, "  porque sí  ").unwrap();
        assert_eq!(body["supersedes"], "r1");
        assert_eq!(body["why"], "porque sí");
        assert_eq!(body["class"], 2);
        assert_eq!(body["orgId"], "o1");
        assert_eq!(body["ownerUserIds"], serde_json::json!(["u1"]));
        assert_eq!(body["fallbackAfterMinutes"], 60);
        assert_eq!((body["action"].as_str(), body["surface"].as_str(), body["source"].as_str(), body["promotable"].as_bool()), (Some("message.team"), Some("team:*"), Some("fuente"), Some(true)));
        assert!(rule_replacement("o1", &a_rule(false), 2, "   ").is_none());
        assert!(rule_replacement("o1", &a_rule(false), 3, "igual").is_none());
        assert!(rule_replacement("o1", &a_rule(false), 5, "fuera").is_none());
        assert!(rule_replacement("o1", &a_rule(false), 0, "fuera").is_none());
        assert!(rule_replacement("o1", &a_rule(true), 4, "fija").is_none());
    }

    /// Las cinco razones son el conjunto cerrado de la línea base y cada una
    /// viaja con el nombre que el servidor espera.
    ///
    /// Roturas que atrapa: añadir o quitar una razón sin tocar el servidor; un
    /// nombre distinto en el cable; una razón sin frase en el catálogo; que
    /// una desconocida se pueda mandar.
    #[test]
    fn misrouted_reasons_are_the_closed_set() {
        let wires: Vec<&str> = MisroutedReason::ALL.iter().map(|reason| reason.wire()).collect();
        assert_eq!(wires, ["ours_to_decide", "already_answered", "out_of_scope", "lower_class", "wrong_person"]);
        for reason in MisroutedReason::ALL {
            assert_eq!(MisroutedReason::from_wire(reason.wire()), Some(reason));
            for locale in [Locale::Es, Locale::En] {
                let label = reason.label(locale);
                assert!(!label.is_empty() && !label.contains("requests.misrouted"), "{reason:?} sin frase en {locale:?}: {label}");
            }
        }
        assert_eq!(MisroutedReason::from_wire("because"), None);
    }

    /// «Te llega porque…» nombra la regla y su fuente; sin regla lo dice; un
    /// pedido sin clase no inventa un porqué.
    ///
    /// Roturas que atrapa: esconder la fuente; dar un porqué a un pedido que
    /// no pasó por el mapa; buscar la regla por otra cosa que su id.
    #[test]
    fn the_because_line_names_the_rule_and_its_source() {
        let rule = AuthorityRule { id: "r1".into(), action: "message.tcg".into(), class: 4, source: "R-739".into(), ..Default::default() };
        let other = AuthorityRule { id: "r2".into(), action: "merge".into(), source: "otra".into(), ..Default::default() };
        let state = RequestsState { rules: vec![other, rule], ..Default::default() };
        let request = AgentRequest { class: 4, rule_id: "r1".into(), ..Default::default() };
        let line = because_line(&request, state.rule_of(&request), Locale::Es).unwrap();
        assert!(line.contains("message.tcg") && line.contains("R-739"), "{line}");
        assert!(!line.contains("otra"));
        let lost = AgentRequest { class: 4, rule_id: "gone".into(), ..Default::default() };
        assert!(state.rule_of(&lost).is_none());
        assert!(because_line(&lost, None, Locale::Es).unwrap().contains("no tiene regla"));
        assert_eq!(because_line(&classed("req-0", 0), None, Locale::Es), None);
    }

    /// Una clase 4 hacia TCG o un cliente se contesta en persona sólo en
    /// `enforce`; la interna, o una clase 3, no.
    #[test]
    fn an_outward_class_four_is_answered_in_person() {
        let outward = |class, surface: &str| AgentRequest { class, surface: surface.into(), ..Default::default() };
        let enforce = PolicyMode::Enforce;
        assert!(outward(4, "tcg:basecamp").answers_in_person(enforce));
        assert!(outward(4, "client:acme").answers_in_person(enforce));
        assert!(!outward(4, "dwit:prod").answers_in_person(enforce));
        assert!(!outward(3, "tcg:basecamp").answers_in_person(enforce));
        for mode in [PolicyMode::Shadow, PolicyMode::Off] {
            assert!(!outward(4, "tcg:basecamp").answers_in_person(mode), "{mode:?}: la terminal todavía puede contestar");
        }
    }

    /// El chip dice «sombra» sólo mientras la organización esté en sombra y
    /// el pedido tenga clase.
    #[test]
    fn the_class_says_shadow_only_while_the_organization_is_in_shadow() {
        assert!(class_is_shadow(PolicyMode::Shadow, &classed("a", 4)));
        assert!(!class_is_shadow(PolicyMode::Enforce, &classed("a", 4)));
        assert!(!class_is_shadow(PolicyMode::Off, &classed("a", 4)));
        assert!(!class_is_shadow(PolicyMode::Shadow, &classed("a", 0)));
    }

    /// «No debió llegarme» es de a quien se le pidió, abierto o ya contestado.
    ///
    /// Roturas que atrapa: pedirlo sólo con el pedido abierto; dejarlo a
    /// quien no es el destinatario.
    #[test]
    fn marking_a_request_as_misrouted_is_for_whoever_it_was_asked_of() {
        let state = RequestsState { me: "ana".into(), ..Default::default() };
        let mut request = AgentRequest { requested_of: RequestPerson { id: "ana".into(), name: "Ana".into() }, ..Default::default() };
        assert!(state.can_mark_misrouted(&request));
        request.status = RequestStatus::Answered;
        assert!(state.can_mark_misrouted(&request), "ya contestado también");
        request.requested_of.id = "luis".into();
        assert!(!state.can_mark_misrouted(&request));
        assert!(!RequestsState::default().can_mark_misrouted(&AgentRequest::default()), "sin saber quién mira, no");
    }

    /// Sin leer el modo (el GET falló, o aún no llegó) el chip no enseña la
    /// clase: sin «sombra» daría a entender que ya filtra.
    ///
    /// Roturas que atrapa: `shows_class` sin mirar `policy_known`; la
    /// proyección que da el modo por sabido sin haberlo leído.
    #[test]
    fn the_class_chip_waits_for_a_mode_that_was_really_read() {
        let mut data = project_with(PolicyMode::Shadow, RequestScope::Mine, vec![classed("req-4", 4)]);
        assert!(data.state.policy_known && data.state.shows_class(&classed("req-4", 4)));
        assert!(!data.state.shows_class(&classed("req-0", 0)), "sin clase no hay chip");
        data.policy.insert("org-1".into(), OrgPolicy::default());
        Requests::project(&mut data, &crate::orgs::OrgsState { current_org_id: Some("org-1".into()), ..Default::default() });
        assert!(!data.state.policy_known && !data.state.shows_class(&classed("req-4", 4)), "el modo no se leyó: sin chip");
    }

    /// What the card says up front. Breakages caught: losing the fallback of an
    /// old request, taking the recommended option outside a decision, offering
    /// «if you say no» in a decision.
    #[test]
    fn the_card_says_its_question_recommendation_and_no() {
        let mut old = AgentRequest { kind: RequestKind::Decide, summary: "summary".into(), ..Default::default() };
        old.body.options = vec![RequestOption { label: "Keep".into(), consequence: "slow".into(), recommended: false }, RequestOption { label: "Drop".into(), consequence: "fast".into(), recommended: true }];
        assert_eq!(old.question(), ("summary", QuestionSource::Summary));
        assert_eq!(old.recommendation(), Some("Drop"));
        old.body.question = "which?".into();
        assert_eq!(old.question(), ("which?", QuestionSource::Body));
        let context = RequestContext { question: "one line?".into(), recommendation: "do it".into(), if_no: "nothing moves".into(), ..Default::default() };
        let new = AgentRequest { context: Some(context), ..old.clone() };
        assert_eq!((new.question(), new.recommendation(), new.if_no()), (("one line?", QuestionSource::Context), Some("do it"), None));
        for (kind, shown) in [(RequestKind::ApproveMessage, true), (RequestKind::Run, true), (RequestKind::Test, false), (RequestKind::Obtain, false)] {
            assert_eq!(AgentRequest { kind, ..new.clone() }.if_no(), shown.then_some("nothing moves"), "{kind:?}");
        }
        assert_eq!(AgentRequest { kind: RequestKind::Run, ..old }.recommendation(), None);
    }

    /// Breakages caught: a decline without reason that answers; a decline sent
    /// as done; the outcome of a decline or of a withdrawal hiding why.
    #[test]
    fn declining_needs_its_reason_and_the_outcome_says_why() {
        assert_eq!(build_answer(&AnswerDraft::Decline { reason: "  ".into() }), None);
        let answer = build_answer(&AnswerDraft::Decline { reason: " not today ".into() }).unwrap();
        assert_eq!(serde_json::to_value(&answer).unwrap(), serde_json::json!({ "declined": true, "reason": "not today" }));
        let mut run = AgentRequest { kind: RequestKind::Run, status: RequestStatus::Answered, answer: Some(answer), ..Default::default() };
        assert_eq!(request_outcome(&run, Locale::Es), "No se va a correr: not today");
        run.status = RequestStatus::Withdrawn;
        assert_eq!(request_outcome(&run, Locale::Es), "Retirado por el agente");
        for (wire, said) in [("agent_resolved", "lo resolvió el agente"), ("already_done", "ya estaba hecho"), ("plan_changed", "cambió el plan"), ("replaced", "lo reemplazó otro pedido"), ("badly_made", "estaba mal hecho"), ("other", "otro motivo"), ("something_new", "otro motivo")] {
            run.withdraw_reason = wire.into();
            let who = if wire == "already_done" { "Retirado" } else { "Retirado por el agente" };
            assert_eq!(request_outcome(&run, Locale::Es), format!("{who}: {said}"));
        }
    }

    /// Breakages caught: the newest start-up request first; two deliverables
    /// interleaved; a `rest` or closed one moving into the start-up group; the
    /// rest losing the server's order.
    #[test]
    fn start_up_requests_go_first_by_deliverable_and_age() {
        let of = |code: &str, stage: &str, deliverable: &str, at: &str| AgentRequest {
            stage: stage.into(),
            deliverable: Some(RequestTask { id: deliverable.into(), ..Default::default() }),
            created_at: at.into(),
            ..request(code, "t1", "Ana")
        };
        let ordered = start_first(vec![
            of("rest-new", "rest", "d1", "2026-12-26T10:00:00Z"),
            of("d1-second", "start", "d1", "2026-12-26T09:00:00.5Z"),
            of("d2-first", "start", "d2", "2026-12-26T08:00:00Z"),
            of("rest-old", "rest", "d1", "2026-12-20T10:00:00Z"),
            of("d1-first", "start", "d1", "2026-12-26T07:00:00Z"),
            of("d2-second", "start", "d2", "2026-12-26T09:00:00Z"),
        ]);
        assert_eq!(codes(&ordered), ["d1-first", "d1-second", "d2-first", "d2-second", "rest-new", "rest-old"]);
        let mut closed = of("closed", "start", "d1", "2026-12-26T07:00:00Z");
        closed.status = RequestStatus::Answered;
        assert!(closed.starting().is_none());
    }

    /// Breakages caught: losing the task's context, `where` or a withdrawal's
    /// reason when reading the wire.
    #[test]
    fn the_task_context_reads_from_the_wire() {
        let request: AgentRequest = serde_json::from_value(serde_json::json!({
            "code": "req-1", "stage": "start", "deliverable": { "id": "d1", "ref": "demo-1", "title": "Import", "link": "/tasks?task=d1" },
            "taskContext": { "where": "Rehearsed", "whereAt": "2026-12-26T10:00:00Z", "prs": [{ "title": "#8", "url": "https://example.test/8" }], "decisions": [{ "title": "Keep 30 days" }] },
            "context": { "question": "q", "recommendation": "r" }, "withdrawReason": "replaced", "withdrawNote": "by req-2"
        }))
        .unwrap();
        let task = request.task_context.as_ref().unwrap();
        assert_eq!((task.where_.as_str(), task.where_at.as_deref(), task.prs[0].url.as_str(), task.decisions[0].url.as_str()), ("Rehearsed", Some("2026-12-26T10:00:00Z"), "https://example.test/8", ""));
        assert!(task.has_links() && !RequestTaskContext { where_: "x".into(), ..Default::default() }.has_links());
        assert_eq!(request.starting().map(|d| d.title.as_str()), Some("Import"));
        assert_eq!((request.withdraw_reason.as_str(), request.withdraw_note.as_str()), ("replaced", "by req-2"));
        let context = request.context.unwrap();
        assert_eq!((context.question.as_str(), context.recommendation.as_str(), context.is_empty()), ("q", "r", false));
    }

    /// Breakages caught: losing a field of the seal, the thread or the doubt on
    /// the wire; offering to reopen what an agent withdrew; a self-retirement
    /// blamed on the agent.
    #[test]
    fn the_seal_the_questions_and_the_retirements_read_from_the_wire() {
        let request: AgentRequest = serde_json::from_value(serde_json::json!({
            "code": "req-1", "doubt": "task_done",
            "questions": [{ "id": "q1", "text": "why?", "askedAt": "2026-12-26T10:14:00Z", "state": "answered", "sessionName": "import", "byCreator": true, "reply": { "text": "because", "sessionName": "import", "at": "2026-12-26T10:16:00Z" } }],
            "seal": { "state": "stale", "sources": [{ "kind": "thread", "name": "Sales", "url": "https://example.test/t", "date": "2026-12-26", "found": "nothing" }],
                "check": { "verdict": "PASA", "what": "read", "at": "2026-12-26T09:48:00Z" }, "change": { "kind": "comment", "who": "Marta", "excerpt": "leave them", "at": "2026-12-26T11:20:00Z" } }
        }))
        .unwrap();
        let question = &request.questions[0];
        assert_eq!((question.text.as_str(), question.state.as_str(), question.session_name.as_str(), question.by_creator, question.reply.as_ref().unwrap().text.as_str()), ("why?", "answered", "import", true, "because"));
        let seal = request.seal.as_ref().unwrap();
        assert_eq!((seal.sources[0].found.as_str(), seal.check.as_ref().unwrap().verdict.as_str(), seal.change.as_ref().unwrap().who.as_str()), ("nothing", "PASA", "Marta"));
        assert!(request.seal_stale() && request.doubt == "task_done");
        let mut gone = AgentRequest { status: RequestStatus::Withdrawn, ..Default::default() };
        for (reason, said) in [("task_done", "Se retiró solo: la tarea se terminó"), ("already_published", "Se retiró solo: ese mensaje ya se publicó")] {
            gone.withdraw_reason = reason.into();
            assert!(gone.can_reopen());
            assert_eq!(request_outcome(&gone, Locale::Es), said);
        }
        gone.withdraw_reason = "replaced".into();
        assert!(!gone.can_reopen());
        gone.status = RequestStatus::Open;
        gone.withdraw_reason = "task_done".into();
        assert!(!gone.can_reopen());
    }

    /// La respuesta del servidor se lee con sus nombres de cable.
    #[test]
    fn the_class_fields_read_from_the_wire() {
        let request: AgentRequest = serde_json::from_value(serde_json::json!({
            "code": "req-1", "action": "message.tcg", "surface": "tcg:basecamp", "class": 4, "ruleId": "r1", "routedReason": "relay",
            "context": { "why": "p", "ifYes": "y", "ifNo": "n", "links": ["/tasks"] },
            "misrouted": { "reason": "lower_class", "at": "2026-11-30T00:00:00Z" }
        }))
        .unwrap();
        assert_eq!((request.class, request.rule_id.as_str(), request.routed_reason.as_str()), (4, "r1", "relay"));
        let context = request.context.unwrap();
        assert_eq!((context.if_yes.as_str(), context.if_no.as_str(), context.links.len()), ("y", "n", 1));
        assert_eq!(request.misrouted.unwrap().reason, "lower_class");
        let bare: AgentRequest = serde_json::from_value(serde_json::json!({ "code": "req-2" })).unwrap();
        assert!(bare.context.is_none() && bare.misrouted.is_none() && !bare.has_class());
    }
}
