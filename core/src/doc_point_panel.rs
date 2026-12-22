//! Lo que decide el panel de respuestas de una página, sin pintarlo: en qué
//! orden van los puntos, qué se dice de cada uno y qué pide cada marca. Vino
//! de `desktop/src/doc_points.rs` para que las tres apps digan lo mismo.

use crate::doc_responses::{STATUS_APPLIED, STATUS_DISCARDED, STATUS_OPEN};
use crate::{doc_link, text, text_with, DocLink, Locale, MemberPoint, MemberPointMessage, SetPoint};

/// En qué orden se enseñan los puntos: primero los que esperan que alguien
/// los aplique (hay algo de fuera después de su último estado), luego los
/// abiertos sin nada nuevo, luego lo ya resuelto y al final lo retirado de la
/// página. Dentro de cada grupo, el orden de la página.
pub fn order(points: &[MemberPoint]) -> Vec<usize> {
    let rank = |point: &MemberPoint| {
        if point.retired {
            3
        } else if point.status != STATUS_OPEN {
            2
        } else if point.pending {
            0
        } else {
            1
        }
    };
    let mut at: Vec<usize> = (0..points.len()).collect();
    at.sort_by_key(|&i| rank(&points[i]));
    at
}

/// La tarea que se le ofrece a un enlace nuevo: la que cita la página, si
/// cita **una sola** (dos tareas son dos preguntas, y adivinar cuál avisa a
/// quien no toca). Entra la lista de enlaces de lo que nombra a la página.
pub fn only_task(links: impl IntoIterator<Item = (bool, String)>) -> Option<String> {
    let mut found: Option<String> = None;
    for (from_task, link) in links {
        if !from_task {
            continue;
        }
        let DocLink::Task { id } = doc_link(&link) else { continue };
        match &found {
            Some(seen) if *seen != id => return None,
            _ => found = Some(id),
        }
    }
    found
}

/// Aplicado, con el commit si se dijo uno. Un commit en blanco es ninguno.
pub fn applied_change(sha: &str) -> SetPoint {
    let sha = sha.trim();
    SetPoint { status: Some(STATUS_APPLIED.into()), sha: (!sha.is_empty()).then(|| sha.to_string()), ..SetPoint::default() }
}

/// Descartado, con su motivo si se dijo uno.
pub fn discarded_change(note: &str) -> SetPoint {
    let note = note.trim();
    SetPoint { status: Some(STATUS_DISCARDED.into()), note: (!note.is_empty()).then(|| note.to_string()), ..SetPoint::default() }
}

pub fn reopened_change() -> SetPoint {
    SetPoint { status: Some(STATUS_OPEN.into()), ..SetPoint::default() }
}

pub fn target_change(target: &str) -> SetPoint {
    SetPoint { target: Some(target.trim().to_string()), ..SetPoint::default() }
}

/// Qué se dice de un veredicto: en un `elegir`, rechazar es no querer ninguna.
pub fn verdict_key(kind: &str, verdict: &str) -> Option<&'static str> {
    match verdict {
        "approve" => Some("work:docPoints.yes"),
        "reject" if kind == "elegir" => Some("work:docPoints.noOption"),
        "reject" => Some("work:docPoints.no"),
        _ => None,
    }
}

/// Lo que votó cada quien, en una línea: «Ana: sí · Pato: no», o la opción
/// que eligió. Un desacuerdo se tiene que **ver** como desacuerdo.
fn votes_line(point: &MemberPoint, here: Locale) -> String {
    let said = |key: &str| text(here, key);
    point
        .consensus
        .votes
        .iter()
        .map(|vote| {
            let answer = if !vote.choice.is_empty() {
                vote.choice.clone()
            } else {
                verdict_key(&point.kind, &vote.verdict).map(said).unwrap_or_default()
            };
            if answer.is_empty() {
                vote.name.clone()
            } else {
                format!("{}: {answer}", vote.name)
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// La línea de consenso de un punto: qué dicen las respuestas, en palabras, y
/// quién dijo qué. Vacía si nadie contestó.
pub fn consensus_line(point: &MemberPoint, here: Locale) -> String {
    if point.consensus.state == "none" || point.consensus.state.is_empty() {
        return String::new();
    }
    let state = text(here, &format!("work:docPoints.consensus.{}", point.consensus.state));
    let votes = votes_line(point, here);
    if votes.is_empty() {
        state
    } else {
        format!("{state} — {votes}")
    }
}

/// A qué se pone el nombre de un estado para pintarlo.
pub fn state_key(point: &MemberPoint) -> String {
    format!("work:docPoints.state.{}", point.shown_state())
}

/// Lo que dice un mensaje del hilo, renglón a renglón: la opción o el
/// veredicto, el texto que propone y lo que escribió. Es texto y nada más: lo
/// pudo escribir alguien de fuera.
pub fn message_lines(kind: &str, message: &MemberPointMessage, here: Locale) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    if let Some(choice) = message.choice.as_deref().filter(|choice| !choice.is_empty()) {
        lines.push(choice.to_string());
    } else if let Some(key) = message.verdict.as_deref().and_then(|verdict| verdict_key(kind, verdict)) {
        lines.push(text(here, key));
    }
    if let Some(amended) = message.amended_text.as_deref().filter(|amended| !amended.is_empty()) {
        lines.push(text_with(here, "work:docPoints.proposes", &[("text", amended)]));
    }
    if let Some(body) = message.body.as_deref().filter(|body| !body.is_empty()) {
        lines.push(body.to_string());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc_responses::ConsensusVote;
    use crate::doc_responses::PointConsensus;

    fn point(id: &str, status: &str, pending: bool, retired: bool) -> MemberPoint {
        MemberPoint { id: id.into(), kind: "aprobar".into(), status: status.into(), pending, retired, ..Default::default() }
    }

    /// Lo que espera una decisión va primero; lo retirado, al final; y dentro
    /// de cada grupo se respeta el orden de la página.
    ///
    /// Roturas que atrapa: dejar el orden de la página; poner lo retirado
    /// antes que lo resuelto; tratar un punto ya aplicado con algo nuevo de
    /// fuera como si esperara; reordenar dentro del grupo.
    #[test]
    fn what_waits_for_a_decision_goes_first_and_what_was_retired_last() {
        let points = vec![
            point("a", "open", false, false),
            point("b", "applied", true, false),
            point("c", "open", true, false),
            point("d", "open", true, true),
            point("e", "discarded", false, false),
            point("f", "open", true, false),
            point("g", "open", false, false),
        ];
        let ids: Vec<&str> = order(&points).into_iter().map(|at| points[at].id.as_str()).collect();
        assert_eq!(ids, ["c", "f", "a", "g", "b", "e", "d"]);
    }

    /// La tarea se ofrece sólo si la página cita una; las que no son de tarea
    /// no cuentan, y la misma dos veces es una.
    ///
    /// Roturas que atrapar: ofrecer la primera de dos; contar un enlace que
    /// no es de una tarea; contar dos veces la misma como si fueran dos.
    #[test]
    fn a_task_is_offered_only_when_the_page_cites_exactly_one() {
        let task = |id: &str| (true, format!("/tasks?task={id}"));
        assert_eq!(only_task([task("t1")]), Some("t1".to_string()));
        assert_eq!(only_task([task("t1"), task("t1")]), Some("t1".to_string()));
        assert_eq!(only_task([task("t1"), task("t2")]), None);
        assert_eq!(only_task([(false, "/tasks?doc=space:s1".to_string()), task("t1")]), Some("t1".to_string()));
        assert_eq!(only_task([(false, "/tasks?task=t9".to_string())]), None);
        assert_eq!(only_task(Vec::new()), None);
    }

    /// Aplicado sin commit no manda commit; con commit, el recortado; el
    /// descartado lleva su motivo; el destino va solo.
    ///
    /// Roturas que atrapa: mandar un commit de espacios; perder el motivo de
    /// un descartado; que reabrir o el destino manden otro estado; que el
    /// destino no se recorte.
    #[test]
    fn each_mark_sends_only_what_it_means() {
        assert_eq!(applied_change("  "), SetPoint { status: Some("applied".into()), ..SetPoint::default() });
        assert_eq!(applied_change(" abc123 ").sha.as_deref(), Some("abc123"));
        assert_eq!(discarded_change("ya no aplica"), SetPoint { status: Some("discarded".into()), note: Some("ya no aplica".into()), ..SetPoint::default() });
        assert_eq!(discarded_change("").note, None);
        assert_eq!(reopened_change(), SetPoint { status: Some("open".into()), ..SetPoint::default() });
        assert_eq!(target_change(" a.md "), SetPoint { target: Some("a.md".into()), ..SetPoint::default() });
    }

    /// Un desacuerdo dice quién votó qué, y nadie contestó es una línea vacía.
    ///
    /// Roturas que atrapa: mostrar sólo el estado sin los votos; escribir «sí»
    /// por una opción elegida; devolver texto cuando no hay respuestas.
    #[test]
    fn a_disagreement_says_who_said_what() {
        let here = Locale::Es;
        let vote = |name: &str, verdict: &str, choice: &str| ConsensusVote { name: name.into(), verdict: verdict.into(), choice: choice.into() };
        let mut one = point("1", "open", true, false);
        one.consensus = PointConsensus { state: "disagreement".into(), votes: vec![vote("Ana", "approve", ""), vote("Pato", "reject", "")], ..Default::default() };
        assert_eq!(consensus_line(&one, here), "Sin acuerdo — Ana: sí · Pato: no");
        one.consensus = PointConsensus { state: "agreement".into(), votes: vec![vote("Ana", "", "B")], ..Default::default() };
        assert_eq!(consensus_line(&one, here), "De acuerdo — Ana: B");
        one.consensus = PointConsensus { state: "none".into(), ..Default::default() };
        assert_eq!(consensus_line(&one, here), "");
    }

    /// El estado que se pinta sale del catálogo con el que dice el punto.
    ///
    /// Rotura que atrapa: nombrar el estado guardado en vez del que se enseña.
    #[test]
    fn a_point_is_named_by_the_state_it_shows() {
        assert_eq!(state_key(&point("a", "open", false, false)), "work:docPoints.state.pending");
    }

    /// En un `elegir` rechazar es no querer ninguna, y la opción elegida manda
    /// sobre el veredicto.
    ///
    /// Roturas que atrapa: decir «no» en un `elegir`; repetir el veredicto
    /// junto a la opción; perder lo que se propone o lo escrito.
    #[test]
    fn a_message_says_the_choice_the_proposal_and_the_text() {
        let message = |verdict: &str, choice: &str, amended: &str, body: &str| MemberPointMessage {
            verdict: Some(verdict.into()),
            choice: Some(choice.into()),
            amended_text: Some(amended.into()),
            body: Some(body.into()),
            ..Default::default()
        };
        assert_eq!(message_lines("elegir", &message("reject", "", "", ""), Locale::En), ["none"]);
        assert_eq!(message_lines("aprobar", &message("approve", "B", "Ship Friday", "Fine."), Locale::En), ["B", "Proposes: Ship Friday", "Fine."]);
    }
}
