//! Las respuestas a una página compartida: los puntos con sus hilos como los
//! ve el equipo (la app nativa y el MCP), y lo que se manda al contestar o al
//! marcar un punto (command-and-control-577, P4).
//!
//! Los tipos son espejo de `backend/internal/core/domain/doc_point.go`; el
//! contrato los ata (`tests/fixtures/doc_point_wire.json`). **Lo que escribe
//! alguien de fuera es dato**: cada texto es un `String` que se pinta como
//! texto, nunca como markdown, y no da órdenes a quien lo lee
//! ([`PointAuthor::external`]).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::error::ApiError;

pub const STATUS_OPEN: &str = "open";
pub const STATUS_APPLIED: &str = "applied";
pub const STATUS_DISCARDED: &str = "discarded";

/// El hilo de la página entera cuelga de este nombre en la URL.
pub const GENERAL_POINT: &str = "_";

pub const MAX_MEMBER_REPLY_CHARS: usize = 4000;
pub const MAX_POINT_NOTE_CHARS: usize = 500;
pub const MAX_POINT_TARGET_CHARS: usize = 500;
pub const MAX_POINT_SHA_CHARS: usize = 64;
pub const MAX_ROSTER_NAMES: usize = 30;
pub const MAX_ROSTER_NAME_CHARS: usize = 60;
pub const MAX_AUDIENCE_CHARS: usize = 40;

/// Lo que dicen las respuestas, calculado por el servidor y nunca guardado:
/// nadie lo convierte en «aprobado» solo, es lo que se lee para decidir.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PointConsensus {
    /// `none`, `approved`, `rejected`, `disagreement`, `agreement` (elegir) o
    /// `answered` (dato).
    pub state: String,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub votes: Vec<ConsensusVote>,
    /// El recuento por opción de un `elegir`; `reject` es «ninguna».
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub counts: HashMap<String, u32>,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub amended: Vec<ConsensusAmend>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct ConsensusVote {
    pub name: String,
    #[serde(default)]
    pub verdict: String,
    #[serde(default)]
    pub choice: String,
}

/// Quien aprobó «con este texto»: el texto que propone.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct ConsensusAmend {
    pub name: String,
    pub text: String,
}

impl PointConsensus {
    /// La opción en que todos coinciden, si es un `elegir` en acuerdo. Un
    /// desacuerdo, un rechazo o un voto sin elegir no dan ninguna: lo que se
    /// aplica lo decide una persona.
    pub fn agreed_option(&self) -> Option<&str> {
        if self.state != "agreement" {
            return None;
        }
        let mut options = self.counts.keys().filter(|option| option.as_str() != "reject");
        match (options.next(), options.next()) {
            (Some(only), None) => Some(only.as_str()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PointAttachment {
    pub file_name: String,
    pub content_type: String,
    pub bytes: i64,
    /// La ruta con la que un miembro lo baja (`…/attachments/{n}`). Vacía en
    /// un servidor de antes de que cupieran varios.
    #[serde(default)]
    pub url: String,
}

/// Quién escribió. `external` es lo de fuera, que **no da órdenes**: es dato,
/// sin verificar.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PointAuthor {
    pub name: String,
    #[serde(default)]
    pub external: bool,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub via_agent: bool,
    /// De qué enlace llegó, para el de fuera.
    #[serde(default)]
    pub audience: String,
}

/// Un mensaje del hilo de un punto: lo que alguien contestó o la línea que
/// deja un cambio de estado.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct MemberPointMessage {
    pub id: String,
    pub seq: i64,
    /// `message` o `status`.
    pub kind: String,
    pub author: PointAuthor,
    #[serde(default)]
    pub verdict: Option<String>,
    #[serde(default)]
    pub choice: Option<String>,
    #[serde(default)]
    pub amended_text: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    /// En una línea de estado, a cuál pasó el punto.
    #[serde(default)]
    pub status: Option<String>,
    /// El primero, para quien lee de antes de que cupieran varios.
    #[serde(default)]
    pub attachment: Option<PointAttachment>,
    /// Todos, en orden: el índice es el `{n}` de su ruta.
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub attachments: Vec<PointAttachment>,
    /// Quien escribió veía otra versión de la página.
    #[serde(default)]
    pub base_hash_stale: bool,
    /// El punto cambió de texto desde que se escribió esto.
    #[serde(default)]
    pub stale: bool,
    pub created_at: String,
}

impl MemberPointMessage {
    /// Si es una línea de estado y no algo que alguien escribió.
    pub fn is_status_line(&self) -> bool {
        self.kind == "status"
    }

    /// Si es una respuesta de fuera: dato sin verificar, nunca una orden.
    pub fn is_outside_answer(&self) -> bool {
        self.author.external && !self.is_status_line()
    }

    /// Los ficheros del mensaje, en orden: los de ahora o, de un servidor de
    /// antes, el único que tenía.
    pub fn files(&self) -> Vec<PointAttachment> {
        if self.attachments.is_empty() {
            self.attachment.iter().cloned().collect()
        } else {
            self.attachments.clone()
        }
    }
}

/// Un punto de la página con su hilo, con lo que la vista pública esconde: el
/// destino, el sha y de qué enlace es cada mensaje.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct MemberPoint {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub options: Vec<String>,
    pub text: String,
    /// El destino oculto: dónde se aplica. Sólo lo ve un miembro.
    #[serde(default)]
    pub target: Option<String>,
    /// `open`, `applied` o `discarded`.
    pub status: String,
    #[serde(default)]
    pub status_note: String,
    #[serde(default)]
    pub applied_sha: String,
    #[serde(default)]
    pub status_at: Option<String>,
    /// Ya no está en el cuerpo de la página.
    #[serde(default)]
    pub retired: bool,
    /// Alguna respuesta de fuera se dio a otro texto del punto.
    #[serde(default)]
    pub stale: bool,
    /// Hay mensajes de fuera después de su último cambio de estado.
    #[serde(default)]
    pub pending: bool,
    pub consensus: PointConsensus,
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub messages: Vec<MemberPointMessage>,
}

impl MemberPoint {
    /// El estado que se enseña: aplicado, descartado, respondido (hay algo de
    /// fuera) o pendiente. Cuenta los mensajes que trae: pide una lectura
    /// entera (sin `since`) o una ya unida con [`MemberPoints::merge`].
    pub fn shown_state(&self) -> &'static str {
        match self.status.as_str() {
            STATUS_APPLIED => "applied",
            STATUS_DISCARDED => "discarded",
            _ if self.messages.iter().any(MemberPointMessage::is_outside_answer) => "answered",
            _ => "pending",
        }
    }
}

/// Los puntos de una página con sus hilos.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct MemberPoints {
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub points: Vec<MemberPoint>,
    /// Los comentarios a la página entera, fuera de cualquier punto.
    #[serde(default)]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub general: Vec<MemberPointMessage>,
    /// El último `seq` del documento: se pasa como `since` la próxima vez.
    #[serde(default)]
    pub cursor: i64,
}

impl MemberPoints {
    /// Cuántos puntos esperan que alguien los aplique o los descarte: tienen
    /// una respuesta de fuera después de su último cambio de estado. Es lo
    /// que dice «N sin aplicar».
    pub fn unapplied(&self) -> usize {
        self.points.iter().filter(|point| point.pending && !point.retired).count()
    }

    /// Une una lectura con `since` a lo que ya se tenía. El servidor manda en
    /// cada punto sus campos de ahora (estado, consenso, destino) y sólo los
    /// mensajes nuevos: aquí lo primero reemplaza y lo segundo se añade, sin
    /// repetir uno ya visto (por su `seq`). Un punto que la lectura no trae se
    /// conserva: el servidor nunca borra uno. **No sirve para una lectura con
    /// `pending`**, que deja fuera los puntos al día.
    pub fn merge(&mut self, update: MemberPoints) {
        for mut incoming in update.points {
            match self.points.iter_mut().find(|point| point.id == incoming.id) {
                Some(known) => {
                    let mut messages = std::mem::take(&mut known.messages);
                    for message in std::mem::take(&mut incoming.messages) {
                        if !messages.iter().any(|seen| seen.seq == message.seq) {
                            messages.push(message);
                        }
                    }
                    // El orden por `seq` ya lo manda el servidor: sin esta línea nada cambia mientras siga haciéndolo (equivalente a propósito; es la red de seguridad).
                    messages.sort_by_key(|message| message.seq);
                    incoming.messages = messages;
                    *known = incoming;
                }
                None => self.points.push(incoming),
            }
        }
        for message in update.general {
            if !self.general.iter().any(|seen| seen.seq == message.seq) {
                self.general.push(message);
            }
        }
        self.general.sort_by_key(|message| message.seq);
        self.cursor = self.cursor.max(update.cursor);
    }
}

/// Lo que devuelve esperar respuestas: si llegó algo y, si llegó, lo nuevo
/// desde `since`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PointWait {
    #[serde(default)]
    pub new: bool,
    #[serde(default)]
    pub points: Option<MemberPoints>,
}

/// Un punto como lo ve alguien de fuera: sin destino, sin sha y sin ningún id
/// interno.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PublicPoint {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub options: Vec<String>,
    pub text: String,
    pub status: String,
    #[serde(default)]
    pub status_note: String,
    #[serde(default)]
    pub status_at: Option<String>,
    #[serde(default)]
    pub retired: bool,
    pub consensus: PointConsensus,
}

// ─── Lo que se manda ─────────────────────────────────────────────────────────

fn refused(code: &str, message: impl Into<String>) -> ApiError {
    ApiError::Server { status: 0, code: code.to_string(), message: message.into() }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// Cambiar el estado o el destino de un punto. Las reglas son las del
/// servidor, para que un «no» salga antes del viaje y con su motivo.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct SetPoint {
    pub status: Option<String>,
    pub note: Option<String>,
    pub sha: Option<String>,
    pub target: Option<String>,
}

impl SetPoint {
    pub fn validate(&self) -> Result<(), ApiError> {
        if self.status.is_none() && self.target.is_none() {
            return Err(refused("answer-empty", "say a status or a target"));
        }
        if self.status.is_none() && (self.note.is_some() || self.sha.is_some()) {
            return Err(refused("field-not-allowed", "a note or a sha goes with a status"));
        }
        if let Some(status) = &self.status {
            if ![STATUS_OPEN, STATUS_APPLIED, STATUS_DISCARDED].contains(&status.as_str()) {
                return Err(refused("bad-status", "a point is open, applied or discarded"));
            }
        }
        if self.note.as_deref().is_some_and(|note| chars(note.trim()) > MAX_POINT_NOTE_CHARS) {
            return Err(refused("too-long", "the note is longer than 500 characters"));
        }
        if let Some(sha) = self.sha.as_deref().map(str::trim).filter(|sha| !sha.is_empty()) {
            let shape = chars(sha) <= MAX_POINT_SHA_CHARS && sha.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'));
            if self.status.as_deref() != Some(STATUS_APPLIED) || !shape {
                return Err(refused("field-not-allowed", "a sha goes only with applied, and is up to 64 letters, digits and ._/-"));
            }
        }
        if self.target.as_deref().is_some_and(|target| chars(target.trim()) > MAX_POINT_TARGET_CHARS) {
            return Err(refused("too-long", "the target is longer than 500 characters"));
        }
        Ok(())
    }

    pub(crate) fn to_json(&self) -> serde_json::Value {
        serde_json::json!({ "status": self.status, "note": self.note, "sha": self.sha, "target": self.target })
    }
}

/// Qué ve de la página quien abre el enlace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum ShareSees {
    /// Las respuestas de su propio enlace.
    #[default]
    Link,
    /// Las de todos los enlaces de la página.
    Page,
}

/// Qué deja hacer un enlace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum ShareMode {
    /// Sólo leer: es lo que eran todos los enlaces de antes.
    #[default]
    Read,
    Respond,
}

impl ShareMode {
    /// El modo de lo que dice el servidor. Vacío o desconocido es leer, como
    /// `EffectiveMode` de Go: un enlace de antes nunca contesta.
    pub fn parse(mode: &str) -> ShareMode {
        if mode == "respond" {
            ShareMode::Respond
        } else {
            ShareMode::Read
        }
    }

    pub fn wire(self) -> &'static str {
        match self {
            ShareMode::Read => "read",
            ShareMode::Respond => "respond",
        }
    }
}

impl ShareSees {
    pub fn parse(sees: &str) -> ShareSees {
        if sees == "page" {
            ShareSees::Page
        } else {
            ShareSees::Link
        }
    }

    pub fn wire(self) -> &'static str {
        match self {
            ShareSees::Link => "link",
            ShareSees::Page => "page",
        }
    }
}

/// Las reglas del servidor para una lista de nombres (30, de 1 a 60 letras):
/// las mismas al crear un enlace que al cambiarle los nombres.
pub fn validate_roster(roster: &[String]) -> Result<(), ApiError> {
    if roster.len() > MAX_ROSTER_NAMES {
        return Err(refused("bad-share", "the list of names has more than 30"));
    }
    if roster.iter().any(|name| name.trim().is_empty() || chars(name.trim()) > MAX_ROSTER_NAME_CHARS) {
        return Err(refused("bad-share", "each name in the list has 1 to 60 characters"));
    }
    Ok(())
}

/// Lo que lleva un enlace nuevo además de su duración.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct ShareOptions {
    pub mode: ShareMode,
    /// Los nombres que se le ofrecen a quien responde. Una ayuda y no una
    /// valla: nadie se identifica de verdad.
    pub roster: Vec<String>,
    /// A quién va el enlace («Equipo de ejemplo»): un enlace por audiencia.
    pub audience: String,
    pub sees: ShareSees,
    /// La tarea cuyos seguidores se enteran de cada respuesta.
    pub task_id: Option<String>,
}

impl ShareOptions {
    /// Las reglas del servidor (30 nombres de 1 a 60 letras, audiencia de 40),
    /// para decirlo antes del viaje.
    pub fn validate(&self) -> Result<(), ApiError> {
        if chars(self.audience.trim()) > MAX_AUDIENCE_CHARS {
            return Err(refused("bad-share", "the audience is longer than 40 characters"));
        }
        validate_roster(&self.roster)
    }

    /// El cuerpo de crear el enlace. Un enlace de leer sin nada más es el de
    /// siempre: sólo `ttlHours`, para no cambiar lo que ya se mandaba.
    pub(crate) fn to_json(&self, ttl_hours: u32) -> serde_json::Value {
        if self == &ShareOptions::default() {
            return serde_json::json!({ "ttlHours": ttl_hours });
        }
        serde_json::json!({
            "ttlHours": ttl_hours,
            "mode": self.mode.wire(),
            "roster": self.roster,
            "audience": self.audience,
            "sees": self.sees.wire(),
            "taskId": self.task_id,
        })
    }
}

/// Las reglas de una respuesta de un miembro: algo que decir o un fichero, y
/// no más de 4000 letras.
pub fn validate_member_reply(body: &str, has_file: bool) -> Result<(), ApiError> {
    let body = body.trim();
    if body.is_empty() && !has_file {
        return Err(refused("answer-empty", "the reply is empty"));
    }
    if chars(body) > MAX_MEMBER_REPLY_CHARS {
        return Err(refused("too-long", "the reply is longer than 4000 characters"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(seq: i64, external: bool) -> MemberPointMessage {
        MemberPointMessage { id: format!("m{seq}"), seq, kind: "message".into(), author: PointAuthor { name: "X".into(), external, ..Default::default() }, ..Default::default() }
    }

    fn point(id: &str, status: &str, pending: bool, messages: Vec<MemberPointMessage>) -> MemberPoint {
        MemberPoint { id: id.into(), kind: "aprobar".into(), status: status.into(), pending, messages, ..Default::default() }
    }

    /// Unir una lectura con `since` reemplaza lo de ahora del punto, añade
    /// sólo los mensajes nuevos y no repite uno que ya estaba.
    ///
    /// Roturas que atrapa: perder los mensajes de antes (la lectura sólo trae
    /// los nuevos); repetir uno al volver a leer lo mismo; dejar el estado
    /// viejo del punto; que el cursor retroceda; perder un punto que la
    /// lectura no trae.
    #[test]
    fn merging_a_since_read_keeps_the_old_messages_and_takes_the_new_state() {
        let mut have = MemberPoints { points: vec![point("1", "open", true, vec![message(1, true)]), point("2", "open", false, vec![])], general: vec![message(2, true)], cursor: 2 };
        let update = MemberPoints {
            points: vec![point("1", "applied", false, vec![message(1, true), message(3, false)])],
            general: vec![message(2, true), message(4, true)],
            cursor: 4,
        };
        have.merge(update.clone());
        have.merge(update);
        let one = &have.points[0];
        assert_eq!((one.status.as_str(), one.pending), ("applied", false));
        assert_eq!(one.messages.iter().map(|m| m.seq).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(have.points.len(), 2);
        assert_eq!(have.general.iter().map(|m| m.seq).collect::<Vec<_>>(), [2, 4]);
        assert_eq!(have.cursor, 4);
        have.merge(MemberPoints { cursor: 1, ..Default::default() });
        assert_eq!(have.cursor, 4);
    }

    /// «N sin aplicar» cuenta los que esperan una decisión: con algo de fuera
    /// después de su último estado, y vivos.
    ///
    /// Roturas que atrapa: contar los que ya se marcaron; contar uno retirado
    /// de la página; contar todos.
    #[test]
    fn unapplied_counts_the_points_waiting_for_a_decision() {
        let mut retired = point("3", "open", true, vec![]);
        retired.retired = true;
        let points = MemberPoints { points: vec![point("1", "open", true, vec![]), point("2", "applied", false, vec![]), retired], ..Default::default() };
        assert_eq!(points.unapplied(), 1);
    }

    /// El estado que se enseña: pendiente hasta que llega algo de fuera, y lo
    /// que escribe el equipo no lo vuelve respondido.
    ///
    /// Roturas que atrapa: «respondido» por un mensaje del equipo; «aplicado»
    /// que se pierde por haber respuestas; una línea de estado contada como
    /// respuesta.
    #[test]
    fn the_shown_state_needs_an_answer_from_outside() {
        assert_eq!(point("1", "open", false, vec![]).shown_state(), "pending");
        assert_eq!(point("1", "open", false, vec![message(1, false)]).shown_state(), "pending");
        assert_eq!(point("1", "open", true, vec![message(1, true)]).shown_state(), "answered");
        let mut line = message(2, true);
        line.kind = "status".into();
        assert_eq!(point("1", "open", false, vec![line]).shown_state(), "pending");
        assert_eq!(point("1", "applied", false, vec![message(1, true)]).shown_state(), "applied");
        assert_eq!(point("1", "discarded", false, vec![]).shown_state(), "discarded");
    }

    /// Sólo un acuerdo en una opción da opción acordada: ni un rechazo, ni un
    /// desacuerdo, ni un acuerdo contado con «ninguna» de por medio.
    ///
    /// Roturas que atrapa: tomar la opción más votada de un desacuerdo; leer
    /// `reject` como una opción; dar opción en un `aprobar`.
    #[test]
    fn only_an_agreement_names_an_option() {
        let consensus = |state: &str, counts: &[(&str, u32)]| PointConsensus { state: state.into(), counts: counts.iter().map(|(k, v)| (k.to_string(), *v)).collect(), ..Default::default() };
        assert_eq!(consensus("agreement", &[("B", 2)]).agreed_option(), Some("B"));
        assert_eq!(consensus("disagreement", &[("A", 1), ("B", 1)]).agreed_option(), None);
        assert_eq!(consensus("rejected", &[("reject", 2)]).agreed_option(), None);
        assert_eq!(consensus("agreement", &[("A", 1), ("B", 1)]).agreed_option(), None);
        assert_eq!(consensus("approved", &[]).agreed_option(), None);
        assert_eq!(consensus("disagreement", &[("B", 2)]).agreed_option(), None);
    }

    /// Marcar un punto sigue las reglas del servidor: hace falta estado o
    /// destino; nota y sha van con un estado; el sha sólo con `applied` y con
    /// su forma; los topes.
    ///
    /// Roturas que atrapa: dejar pasar un PATCH vacío; un sha con un estado
    /// que no es `applied`; un sha con espacios o signos; una nota o un
    /// destino de más de 500; un estado inventado; rechazar un sha de 64.
    #[test]
    fn setting_a_point_follows_the_servers_rules() {
        let set = |status: Option<&str>, note: Option<&str>, sha: Option<&str>, target: Option<&str>| SetPoint { status: status.map(String::from), note: note.map(String::from), sha: sha.map(String::from), target: target.map(String::from) };
        let code = |s: SetPoint| match s.validate() {
            Err(ApiError::Server { code, .. }) => code,
            Ok(()) => "ok".into(),
            other => panic!("{other:?}"),
        };
        assert_eq!(code(set(None, None, None, None)), "answer-empty");
        assert_eq!(code(set(None, Some("x"), None, Some("t"))), "field-not-allowed");
        assert_eq!(code(set(Some("done"), None, None, None)), "bad-status");
        assert_eq!(code(set(Some("open"), None, Some("abc123"), None)), "field-not-allowed");
        assert_eq!(code(set(Some("applied"), None, Some("a b"), None)), "field-not-allowed");
        assert_eq!(code(set(Some("applied"), None, Some(&"a".repeat(65)), None)), "field-not-allowed");
        assert_eq!(code(set(Some("applied"), None, Some(&"a".repeat(64)), None)), "ok");
        assert_eq!(code(set(Some("applied"), Some(&"n".repeat(501)), None, None)), "too-long");
        assert_eq!(code(set(None, None, None, Some(&"t".repeat(501)))), "too-long");
        assert_eq!(code(set(Some("applied"), Some("hecho"), Some("v1.2/ab-c_d.e"), Some("doc#h"))), "ok");
        assert_eq!(code(set(Some("applied"), None, Some("  "), None)), "ok");
    }

    /// Un enlace sin opciones manda lo de siempre; con ellas, todo con los
    /// nombres del servidor; y los topes de nombres y de audiencia salen
    /// antes del viaje.
    ///
    /// Roturas que atrapa: cambiar el cuerpo de un enlace de leer (el
    /// servidor de antes ya lo lee igual, pero la prueba de crear lo fija);
    /// perder el modo, la audiencia o `taskId` al mandar; 31 nombres o uno de
    /// 61; una audiencia de 41; un nombre vacío.
    #[test]
    fn a_share_sends_what_it_was_given_and_checks_its_caps() {
        assert_eq!(ShareOptions::default().to_json(24), serde_json::json!({ "ttlHours": 24 }));
        let options = ShareOptions { mode: ShareMode::Respond, roster: vec!["Ana".into()], audience: "Equipo".into(), sees: ShareSees::Page, task_id: Some("t1".into()) };
        assert_eq!(options.to_json(168), serde_json::json!({ "ttlHours": 168, "mode": "respond", "roster": ["Ana"], "audience": "Equipo", "sees": "page", "taskId": "t1" }));
        assert!(options.validate().is_ok());
        let bad = |options: ShareOptions| options.validate().is_err();
        assert!(bad(ShareOptions { roster: (0..31).map(|n| format!("n{n}")).collect(), ..Default::default() }));
        assert!(!bad(ShareOptions { roster: (0..30).map(|n| format!("n{n}")).collect(), ..Default::default() }));
        assert!(bad(ShareOptions { roster: vec!["x".repeat(61)], ..Default::default() }));
        assert!(bad(ShareOptions { roster: vec!["  ".into()], ..Default::default() }));
        assert!(bad(ShareOptions { audience: "a".repeat(41), ..Default::default() }));
        assert!(!bad(ShareOptions { audience: "a".repeat(40), ..Default::default() }));
    }

    /// Un modo que no se conoce es leer: un enlace de antes, o uno de una
    /// versión que aún no existe, nunca contesta.
    ///
    /// Rotura que atrapa: que un modo vacío o raro deje contestar.
    #[test]
    fn a_link_that_does_not_say_respond_only_reads() {
        assert_eq!(ShareMode::parse(""), ShareMode::Read);
        assert_eq!(ShareMode::parse("write"), ShareMode::Read);
        assert_eq!(ShareMode::parse("respond"), ShareMode::Respond);
        assert_eq!(ShareSees::parse(""), ShareSees::Link);
        assert_eq!(ShareSees::parse("page"), ShareSees::Page);
    }

    /// Una respuesta de un miembro necesita algo que decir o un fichero, y
    /// cabe en 4000 letras (se cuentan letras, no bytes).
    ///
    /// Roturas que atrapa: dejar pasar una respuesta vacía; contar bytes (una
    /// respuesta en castellano se rechazaría de menos); no aceptar el fichero
    /// solo.
    #[test]
    fn a_member_reply_needs_something_and_fits() {
        assert!(validate_member_reply("  ", false).is_err());
        assert!(validate_member_reply("", true).is_ok());
        assert!(validate_member_reply(&"á".repeat(4000), false).is_ok());
        assert!(validate_member_reply(&"á".repeat(4001), false).is_err());
    }
}
