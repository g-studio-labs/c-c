//! Los puntos por responder de la página abierta. Qué son, en qué orden van y
//! qué se dice de cada uno es del core (`doc_point_panel`). Aquí no se guarda
//! nada: cada lectura va al servidor, así que nada de una persona queda para
//! la siguiente.

use cac_core::doc_point_panel::{applied_change, consensus_line, discarded_change, message_lines, order, reopened_change, state_key};
use cac_core::doc_responses::STATUS_OPEN;
use cac_core::{error_phrase, local_moment, text, text_with, ApiError, Core, Locale, MemberPoint, MemberPointMessage, NodeKind, SetPoint};

use crate::{CacCore, CacError};

#[derive(Debug, Clone, uniffi::Record)]
pub struct DocPointMessageRow {
    pub name: String,
    pub when: String,
    /// Texto plano: nunca se pinta como markdown.
    pub lines: Vec<String>,
    /// «sin verificar», «por un agente», «visto con otra versión».
    pub notes: Vec<String>,
    /// Sólo la línea de un cambio de estado.
    pub status_line: Option<String>,
    pub id: String,
    /// Lo que adjuntó; el índice es el `index` de `doc_point_file`.
    pub files: Vec<DocPointFile>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DocPointFile {
    pub name: String,
    /// «Abrir foto.png».
    pub label: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DocPointCard {
    pub id: String,
    pub text: String,
    pub state: String,
    pub consensus: String,
    /// El motivo y el commit de la última marca.
    pub details: Vec<String>,
    pub open: bool,
    pub retired: bool,
    /// Espera que alguien lo aplique o lo descarte.
    pub pending: bool,
    pub messages: Vec<DocPointMessageRow>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DocPointsView {
    pub points: Vec<DocPointCard>,
    /// Los comentarios a la página entera.
    pub general: Vec<DocPointMessageRow>,
    pub unapplied: Option<String>,
    /// No se pudieron leer: no es lo mismo que no tener.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum DocPointMark {
    Applied { sha: String },
    Discarded { note: String },
    Reopened,
}

fn message_row(kind: &str, message: &MemberPointMessage, locale: Locale) -> DocPointMessageRow {
    let name = if message.author.name.trim().is_empty() { text(locale, "work:docs.someone") } else { message.author.name.clone() };
    let status_line = message.is_status_line().then(|| {
        let state = text(locale, &format!("work:docPoints.state.{}", message.status.as_deref().unwrap_or("pending")));
        text_with(locale, "work:docPoints.statusLine", &[("name", &name), ("state", &state)])
    });
    let notes = [
        (message.is_outside_answer(), "work:docPoints.unverified"),
        (message.author.via_agent, "work:docPoints.viaAgent"),
        (message.base_hash_stale || message.stale, "work:docPoints.staleMessage"),
    ];
    DocPointMessageRow {
        when: local_moment(&message.created_at, locale, &chrono::Local),
        lines: if status_line.is_some() { Vec::new() } else { message_lines(kind, message, locale) },
        notes: notes.iter().filter(|(shown, _)| *shown).map(|(_, key)| text(locale, key)).collect(),
        status_line,
        name,
        id: message.id.clone(),
        files: message.files().iter().map(|file| DocPointFile { name: file.file_name.clone(), label: text_with(locale, "work:docPoints.attachment", &[("name", &file.file_name)]) }).collect(),
    }
}

fn card(point: &MemberPoint, locale: Locale) -> DocPointCard {
    let details = [("work:docPoints.noteIs", "note", &point.status_note), ("work:docPoints.shaIs", "sha", &point.applied_sha)];
    DocPointCard {
        id: point.id.clone(),
        text: point.text.clone(),
        state: text(locale, &state_key(point)),
        consensus: consensus_line(point, locale),
        details: details.iter().filter(|(_, _, value)| !value.is_empty()).map(|(key, name, value)| text_with(locale, key, &[(name, value)])).collect(),
        open: point.status == STATUS_OPEN,
        retired: point.retired,
        pending: point.pending && !point.retired,
        messages: point.messages.iter().map(|message| message_row(&point.kind, message, locale)).collect(),
    }
}

/// La página abierta, si hay una: la portada no tiene puntos.
fn open_page(core: &Core) -> Option<(NodeKind, String, String)> {
    let state = core.docs().state();
    let target = state.target?;
    Some((target.kind, target.id, state.page_id?))
}

fn said(result: Result<(), ApiError>, fallback: &str, locale: Locale) -> Option<String> {
    result.err().map(|error| error_phrase(locale, &error, Some(fallback)))
}

#[uniffi::export]
impl CacCore {
    /// Nada si no hay una página abierta.
    pub async fn doc_points(&self, locale: Locale) -> Option<DocPointsView> {
        self.run(move |core| async move {
            let (kind, owner, page) = open_page(&core)?;
            Some(match core.doc_shares().list_points(kind, &owner, &page, 0, false, None).await {
                Ok(read) => DocPointsView {
                    points: order(&read.points).into_iter().map(|at| card(&read.points[at], locale)).collect(),
                    general: read.general.iter().map(|message| message_row("", message, locale)).collect(),
                    unapplied: (read.unapplied() > 0).then(|| text_with(locale, "work:docPoints.unapplied", &[("count", &read.unapplied().to_string())])),
                    problem: None,
                },
                Err(error) => DocPointsView { points: Vec::new(), general: Vec::new(), unapplied: None, problem: Some(error_phrase(locale, &error, Some("work:docPoints.errLoad"))) },
            })
        })
        .await
    }

    /// Contesta en un punto, o en la página entera con `point_id` vacío.
    /// Devuelve por qué no se mandó.
    pub async fn reply_doc_point(&self, point_id: String, body: String, locale: Locale) -> Option<String> {
        self.run(move |core| async move {
            let (kind, owner, page) = open_page(&core)?;
            let sent = core.doc_shares().reply_point(kind, &owner, &page, &point_id, body.trim(), None).await;
            said(sent.map(|_| ()), "work:docPoints.errReply", locale)
        })
        .await
    }

    /// Los bytes de un adjunto de un mensaje.
    pub async fn doc_point_file(&self, message_id: String, index: u32) -> Result<Vec<u8>, CacError> {
        self.run(move |core| async move { Ok(core.doc_shares().point_message_attachment(&message_id, index as usize).await?) }).await
    }

    /// Devuelve por qué no se cambió.
    pub async fn mark_doc_point(&self, point_id: String, mark: DocPointMark, locale: Locale) -> Option<String> {
        self.run(move |core| async move {
            let (kind, owner, page) = open_page(&core)?;
            let change: SetPoint = match mark {
                DocPointMark::Applied { sha } => applied_change(&sha),
                DocPointMark::Discarded { note } => discarded_change(&note),
                DocPointMark::Reopened => reopened_change(),
            };
            let set = core.doc_shares().set_point(kind, &owner, &page, &point_id, &change).await;
            said(set.map(|_| ()), "work:docPoints.errSet", locale)
        })
        .await
    }
}
