//! Lo que dice de dónde viene una tarea que entró por un cliente: quién la
//! reportó, qué estaba viendo y qué pasó justo antes de que fallara.
//!
//! Vino de `TaskDetailDrawer.tsx` (el bloque «Reportado»), de
//! `TelemetryTimeline.tsx` y de `lib/user-agent.ts`.

use serde_json::Value;

use super::TaskDetail;
use crate::texts::{text, Locale};

/// Una fila del bloque «Reportado». Con `url`, el valor es un enlace a la
/// página del cliente (se abre fuera de la app: dentro daría 404).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct ReportedRow {
    pub label: String,
    pub value: String,
    pub url: Option<String>,
    /// Lo que se ve al pasar por encima: el agente de usuario crudo.
    pub hint: Option<String>,
}

/// Una entrada de «Antes de que fallara». `kind` es `error`, `console`,
/// `network` o `nav`: de ahí sale el icono y el color.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct TelemetryLine {
    pub kind: String,
    pub label: String,
    pub detail: Option<String>,
    /// Lo que se copia: la entrada tal como llegó.
    pub copy: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct TelemetryView {
    /// `context` y `snapshot`, ya en JSON legible; `None` si vienen vacíos.
    pub context: Option<String>,
    pub snapshot: Option<String>,
    /// Todas las pistas, de la más vieja a la más nueva.
    pub lines: Vec<TelemetryLine>,
}

/// Un agente de usuario dicho en palabras («Mac · Chrome»). Una heurística:
/// lo que no reconoce vuelve tal cual. El orden importa: Edge y Chrome dicen
/// «Chrome», y Chrome dice «Safari».
pub fn describe_agent(agent: &str) -> String {
    if agent.trim().is_empty() {
        return String::new();
    }
    let has = |needle: &str| agent.to_ascii_lowercase().contains(&needle.to_ascii_lowercase());
    let platform = if has("iPhone") {
        "iPhone"
    } else if has("iPad") {
        "iPad"
    } else if has("Android") {
        "Android"
    } else if has("Windows") {
        "Windows"
    } else if has("Macintosh") || has("Mac OS X") {
        "Mac"
    } else if has("Linux") {
        "Linux"
    } else {
        ""
    };
    let browser = if has("Edg/") {
        "Edge"
    } else if has("OPR/") || has("Opera") {
        "Opera"
    } else if has("Firefox/") {
        "Firefox"
    } else if has("Chrome/") {
        "Chrome"
    } else if has("Safari/") {
        "Safari"
    } else {
        ""
    };
    let said = [platform, browser].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    if said.is_empty() { agent.to_string() } else { said }
}

/// El bloque «Reportado». Sólo una tarea con canal lo lleva: una interna no
/// tiene nada de esto y saldría un bloque de huecos.
pub fn reported_rows(detail: &TaskDetail, locale: Locale) -> Vec<ReportedRow> {
    let task = &detail.task;
    if task.project_id.is_empty() {
        return Vec::new();
    }
    let row = |key: &str, value: String| ReportedRow { label: text(locale, key), value, url: None, hint: None };
    let mut rows = Vec::new();
    if !task.reporter_name.is_empty() || !task.reporter_email.is_empty() {
        let who = match (task.reporter_name.as_str(), task.reporter_email.as_str()) {
            ("", email) => email.to_string(),
            (name, "") => name.to_string(),
            (name, email) => format!("{name} · {email}"),
        };
        rows.push(row("work:task.by", who));
    }
    if !task.url.is_empty() {
        rows.push(ReportedRow { url: Some(task.url.clone()), ..row("work:task.on", task.url.clone()) });
    }
    if !task.user_agent.is_empty() {
        let mut value = describe_agent(&task.user_agent);
        if !task.viewport.is_empty() {
            value = format!("{value} · {}", task.viewport);
        }
        rows.push(ReportedRow { hint: Some(task.user_agent.clone()), ..row("work:task.using", value) });
    }
    if !task.category.is_empty() {
        let mut value = task.category.clone();
        if !task.area.is_empty() {
            value = format!("{value} · {}", task.area);
        }
        if task.origin == "system" {
            value = format!("{value} · {}", text(locale, "work:task.filedAutomatically"));
        }
        rows.push(row("work:task.kind", value));
    }
    rows
}

fn pretty(value: Option<&Value>) -> Option<String> {
    value
        .filter(|value| value.as_object().is_some_and(|map| !map.is_empty()))
        .and_then(|value| serde_json::to_string_pretty(value).ok())
}

fn text_of(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// La cronología de un reporte: los cuatro tipos de pista en un solo hilo
/// ordenado por hora. `None` si no trae nada que enseñar (un reporte sin
/// rastro, o uno cuyo rastro caducó, no tiene estado vacío).
pub fn telemetry_view(raw: Option<&str>) -> Option<TelemetryView> {
    let data: Value = serde_json::from_str(raw?).ok()?;
    let trail = data.get("telemetry").cloned().unwrap_or(Value::Null);
    let mut lines: Vec<(f64, TelemetryLine)> = Vec::new();
    let at = |entry: &Value| entry.get("ts").and_then(Value::as_f64).unwrap_or(0.);
    let each = |key: &str| trail.get(key).and_then(Value::as_array).cloned().unwrap_or_default();

    for entry in each("errors") {
        let detail = [text_of(&entry, "source"), text_of(&entry, "stack")].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n");
        lines.push((at(&entry), TelemetryLine {
            kind: "error".into(),
            label: format!("{}: {}", text_of(&entry, "kind"), text_of(&entry, "message")),
            detail: Some(detail).filter(|detail| !detail.is_empty()),
            copy: entry.to_string(),
        }));
    }
    for entry in each("console") {
        lines.push((at(&entry), TelemetryLine {
            kind: "console".into(),
            label: format!("console.{}: {}", text_of(&entry, "level"), text_of(&entry, "text")),
            detail: None,
            copy: entry.to_string(),
        }));
    }
    for entry in each("network") {
        let status = entry.get("status").and_then(Value::as_i64).filter(|status| *status != 0).map(|status| status.to_string());
        lines.push((at(&entry), TelemetryLine {
            kind: "network".into(),
            label: format!(
                "{} {} → {} ({}ms)",
                text_of(&entry, "method"),
                text_of(&entry, "url"),
                status.unwrap_or_else(|| "network error".into()),
                entry.get("durationMs").and_then(Value::as_i64).unwrap_or(0),
            ),
            detail: Some(text_of(&entry, "body")).filter(|body| !body.is_empty()),
            copy: entry.to_string(),
        }));
    }
    for entry in each("nav") {
        lines.push((at(&entry), TelemetryLine {
            kind: "nav".into(),
            label: format!("nav: {} → {}", text_of(&entry, "from"), text_of(&entry, "to")),
            detail: None,
            copy: entry.to_string(),
        }));
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));

    let view = TelemetryView {
        context: pretty(data.get("context")),
        snapshot: pretty(data.get("snapshot")),
        lines: lines.into_iter().map(|(_, line)| line).collect(),
    };
    (!view.lines.is_empty() || view.context.is_some() || view.snapshot.is_some()).then_some(view)
}

/// Una decisión que se le aplica a la tarea. Sigue estando la sustituida:
/// en una tarea, lo que se decidió en su día es parte de su historia.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct SheetDecision {
    pub id: String,
    pub title: String,
    /// El día en que se decidió, corto.
    pub when: String,
    pub superseded: bool,
    /// Dónde abrir su registro; `None` si el servidor no dijo de quién es.
    pub owner_kind: Option<String>,
    pub owner_id: Option<String>,
}

/// Dónde abrir el registro de una decisión: la pestaña «Decisiones» del
/// documento que la guarda (`docHref(kind, id, "decisions")` en la web).
pub fn decision_href(decision: &SheetDecision) -> Option<String> {
    Some(format!("/tasks?doc={}:{}&tab=decisions", decision.owner_kind.as_deref()?, decision.owner_id.as_deref()?))
}

pub fn sheet_decisions(detail: &TaskDetail, locale: Locale) -> Vec<SheetDecision> {
    detail
        .decisions
        .iter()
        .map(|decision| SheetDecision {
            id: decision.id.clone(),
            title: decision.title.clone(),
            when: chrono::DateTime::parse_from_rfc3339(&decision.decided_at)
                .map(|at| crate::dates::short_date(locale, at.with_timezone(&chrono::Local).date_naive()))
                .unwrap_or_default(),
            superseded: decision.superseded_by_id.as_deref().is_some_and(|id| !id.is_empty()),
            owner_kind: decision.owner_kind.clone().filter(|kind| !kind.is_empty()),
            owner_id: decision.owner_id.clone().filter(|id| !id.is_empty()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn detail(edit: impl FnOnce(&mut Value)) -> TaskDetail {
        let mut value = json!({
            "task": {
                "id": "t1", "createdAt": "2026-11-14T12:00:00Z", "updatedAt": "2026-11-14T12:00:00Z", "orgId": "o", "listId": "l", "seq": 1, "title": "T", "status": "pending",
                "projectId": "p1", "reporterName": "Ana", "reporterEmail": "ana@example.test",
                "url": "https://client.example.test/login", "category": "bug", "area": "login", "origin": "system",
                "userAgent": "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/120.0 Safari/537.36",
                "viewport": "1280x720",
            },
            "status": { "id": "s", "listId": "l", "name": "Open", "kind": "open", "status": "pending" },
        });
        edit(&mut value);
        serde_json::from_value(value).unwrap()
    }

    /// Edge y Chrome dicen «Chrome», y Chrome dice «Safari»: gana el más
    /// específico; lo que no se reconoce vuelve igual.
    ///
    /// Roturas que atrapa: preguntar por Chrome antes que por Edge; por
    /// Safari antes que por Chrome; devolver vacío en vez del texto original.
    #[test]
    fn an_agent_is_said_in_words_and_the_unknown_is_left_alone() {
        assert_eq!(describe_agent("Mozilla/5.0 (Windows NT 10.0) Chrome/120 Safari/537 Edg/120"), "Windows · Edge");
        assert_eq!(describe_agent("Mozilla/5.0 (Macintosh) Chrome/120 Safari/537"), "Mac · Chrome");
        assert_eq!(describe_agent("Mozilla/5.0 (iPhone; CPU iPhone OS 18) Version/26 Safari/604"), "iPhone · Safari");
        assert_eq!(describe_agent("curl/8"), "curl/8");
        assert_eq!(describe_agent("  "), "");
    }

    /// El bloque «Reportado» dice quién, dónde, con qué y de qué clase; una
    /// tarea sin canal no lo lleva.
    ///
    /// Roturas que atrapa: enseñar el bloque en una tarea interna; perder el
    /// viewport o la marca de «presentado automáticamente»; que la página no
    /// sea un enlace.
    #[test]
    fn the_reported_block_says_who_where_and_what_and_only_for_a_client_task() {
        let rows = reported_rows(&detail(|_| {}), Locale::En);
        let values: Vec<&str> = rows.iter().map(|row| row.value.as_str()).collect();
        assert_eq!(values, [
            "Ana · ana@example.test",
            "https://client.example.test/login",
            "Mac · Chrome · 1280x720",
            "bug · login · filed automatically",
        ]);
        assert_eq!(rows[1].url.as_deref(), Some("https://client.example.test/login"));
        assert!(rows[2].hint.as_deref().unwrap().starts_with("Mozilla/5.0"));

        assert!(reported_rows(&detail(|value| value["task"]["projectId"] = json!("")), Locale::En).is_empty());
        let email_only = reported_rows(&detail(|value| value["task"]["reporterName"] = json!("")), Locale::En);
        assert_eq!(email_only[0].value, "ana@example.test");
    }

    /// Las cuatro clases de pista van en un solo hilo, de la más vieja a la
    /// más nueva, y un reporte sin rastro no enseña nada.
    ///
    /// Roturas que atrapa: no ordenar por hora; perder una de las clases; un
    /// estado «0» de red que no diga que fue un fallo de red.
    #[test]
    fn the_four_kinds_of_trail_are_one_timeline_in_order() {
        let raw = json!({
            "telemetry": {
                "nav": [{ "ts": 4, "from": "/a", "to": "/b" }],
                "network": [{ "ts": 3, "method": "GET", "url": "/api/x", "status": 0, "durationMs": 12 }],
                "console": [{ "ts": 2, "level": "warn", "text": "slow" }],
                "errors": [{ "ts": 1, "kind": "error", "message": "boom", "source": "app.js", "stack": "at f" }],
            },
            "context": { "route": "/b" },
        })
        .to_string();
        let view = telemetry_view(Some(&raw)).unwrap();
        let labels: Vec<&str> = view.lines.iter().map(|line| line.label.as_str()).collect();
        assert_eq!(labels, ["error: boom", "console.warn: slow", "GET /api/x → network error (12ms)", "nav: /a → /b"]);
        assert_eq!(view.lines[0].detail.as_deref(), Some("app.js\nat f"));
        assert!(view.context.unwrap().contains("\"route\""));
        assert_eq!(view.snapshot, None);

        assert!(telemetry_view(None).is_none());
        assert!(telemetry_view(Some(&json!({ "telemetry": {}, "context": {} }).to_string())).is_none());
    }

    /// Una decisión sustituida sigue en la lista, marcada; y la que no trae
    /// de quién es no se puede abrir.
    ///
    /// Roturas que atrapa: filtrar las sustituidas; tomar `supersededById`
    /// vacío por «sustituida».
    #[test]
    fn a_superseded_decision_stays_marked() {
        let found = detail(|value| {
            value["decisions"] = json!([
                { "id": "d1", "title": "Viejo", "ownerKind": "space", "ownerId": "sp", "decidedAt": "2026-11-14T12:00:00Z", "supersededById": "d2" },
                { "id": "d2", "title": "Nuevo", "decidedAt": "2026-11-15T12:00:00Z", "supersededById": "" },
            ])
        });
        let rows = sheet_decisions(&found, Locale::Es);
        assert_eq!(rows.len(), 2);
        assert!(rows[0].superseded && !rows[1].superseded);
        assert_eq!(rows[0].owner_kind.as_deref(), Some("space"));
        assert_eq!(rows[1].owner_id, None);
        assert!(!rows[0].when.is_empty());
        assert_eq!(decision_href(&rows[0]).as_deref(), Some("/tasks?doc=space:sp&tab=decisions"));
        assert_eq!(decision_href(&rows[1]), None);
    }

    /// El comentario que se registró como decisión lo dice.
    ///
    /// Rotura que atrapa: no leer `decisionId` (la marca DECISIÓN no saldría).
    #[test]
    fn a_comment_recorded_as_a_decision_is_marked() {
        let found = detail(|value| {
            value["comments"] = json!([
                { "id": "c1", "authorName": "A", "visibility": "internal", "kind": "user", "body": "x", "createdAt": "2026-11-14T12:00:00Z", "decisionId": "d1" },
                { "id": "c2", "authorName": "A", "visibility": "internal", "kind": "user", "body": "y", "createdAt": "2026-11-14T12:00:00Z" },
            ])
        });
        let sheet = super::super::task_sheet(&found, &[], Locale::En, chrono::NaiveDate::from_ymd_opt(2026, 11, 14).unwrap(), None);
        let marks: Vec<bool> = sheet.talk.iter().map(|comment| comment.decision).collect();
        assert_eq!(marks, [true, false]);
    }
}
