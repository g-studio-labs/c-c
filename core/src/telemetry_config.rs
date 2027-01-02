//! La configuración de telemetría de un proyecto como la escribe una persona
//! en un formulario, y de vuelta (`lib/telemetry-config.ts`). Todo es texto,
//! porque es lo que dan las cajas; el paso a tipos se hace aquí, en un solo
//! sitio.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const OPS: [&str; 8] = ["==", "!=", ">", ">=", "<", "<=", "exists", "missing"];

/// Los operadores que no llevan valor.
pub fn no_value(op: &str) -> bool {
    op == "exists" || op == "missing"
}

/// Los que comparan números.
pub fn numeric(op: &str) -> bool {
    matches!(op, ">" | ">=" | "<" | "<=")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    pub path: String,
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthRule {
    #[serde(flatten)]
    pub condition: Condition,
    pub severity: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Heartbeat {
    pub interval_seconds: i64,
    pub grace_seconds: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_when: Option<Condition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention_days: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub health_rules: Vec<HealthRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heartbeat: Option<Heartbeat>,
}

impl TelemetryConfig {
    pub fn is_configured(&self) -> bool {
        self.heartbeat.is_some() || !self.health_rules.is_empty() || self.retention_days.is_some_and(|days| days > 0)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConditionForm {
    pub path: String,
    pub op: String,
    pub value: String,
}

impl ConditionForm {
    pub fn empty() -> ConditionForm {
        ConditionForm { path: String::new(), op: "==".into(), value: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuleForm {
    pub condition: ConditionForm,
    pub severity: String,
    pub message: String,
}

impl RuleForm {
    pub fn empty() -> RuleForm {
        RuleForm { condition: ConditionForm::empty(), severity: "warn".into(), message: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigForm {
    pub retention_days: String,
    pub rules: Vec<RuleForm>,
    pub heartbeat_on: bool,
    pub interval_seconds: String,
    pub grace_seconds: String,
    pub active_when: ConditionForm,
}

/// The value as it comes, kept as its text and written back as it was: `null`
/// or missing is empty.
pub(crate) mod raw {
    use super::{Deserialize, Serialize, Value};

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
        let value = Option::<Value>::deserialize(deserializer)?;
        Ok(value.filter(|value| !value.is_null()).map(|value| value.to_string()).unwrap_or_default())
    }

    pub fn serialize<S: serde::Serializer>(raw: &str, serializer: S) -> Result<S::Ok, S::Error> {
        serde_json::from_str::<Value>(raw).ok().serialize(serializer)
    }
}

/// Lo que se quiso decir con lo que se escribió en «valor»: `true` es el
/// booleano, `905` el número y lo demás texto. Para comparar «> 600» tiene que
/// ser número; si no lo es, `None`, y `form_errors` lo dice.
pub fn parse_value(op: &str, raw: &str) -> Option<Value> {
    if no_value(op) {
        return None;
    }
    let v = raw.trim();
    let number = || v.parse::<f64>().ok().filter(|n| n.is_finite()).map(number_value);
    if numeric(op) {
        return number();
    }
    match v {
        "true" => Some(Value::Bool(true)),
        "false" => Some(Value::Bool(false)),
        "null" => Some(Value::Null),
        _ => Some(number().unwrap_or_else(|| Value::String(v.to_string()))),
    }
}

// Un entero se manda como entero (`905`, no `905.0`).
fn number_value(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9e15 {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
    }
}

fn show_value(value: &Option<Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

fn condition_form(condition: &Condition) -> ConditionForm {
    ConditionForm { path: condition.path.clone(), op: condition.op.clone(), value: show_value(&condition.value) }
}

pub fn to_form(config: Option<&TelemetryConfig>) -> ConfigForm {
    let heartbeat = config.and_then(|config| config.heartbeat.as_ref());
    ConfigForm {
        retention_days: config.and_then(|config| config.retention_days).filter(|days| *days > 0).map(|days| days.to_string()).unwrap_or_default(),
        rules: config
            .map(|config| config.health_rules.iter().map(|rule| RuleForm { condition: condition_form(&rule.condition), severity: rule.severity.clone(), message: rule.message.clone() }).collect())
            .unwrap_or_default(),
        heartbeat_on: heartbeat.is_some(),
        interval_seconds: heartbeat.map_or_else(|| "300".into(), |hb| hb.interval_seconds.to_string()),
        grace_seconds: heartbeat.map_or_else(|| "120".into(), |hb| hb.grace_seconds.to_string()),
        active_when: heartbeat.and_then(|hb| hb.active_when.as_ref()).map_or_else(ConditionForm::empty, condition_form),
    }
}

fn to_condition(form: &ConditionForm) -> Condition {
    Condition { path: form.path.trim().to_string(), op: form.op.clone(), value: parse_value(&form.op, &form.value) }
}

pub fn from_form(form: &ConfigForm) -> TelemetryConfig {
    let days = form.retention_days.trim().parse::<i64>().unwrap_or(0);
    let heartbeat = form.heartbeat_on.then(|| Heartbeat {
        interval_seconds: form.interval_seconds.trim().parse().unwrap_or(0),
        grace_seconds: form.grace_seconds.trim().parse().unwrap_or(0),
        active_when: (!form.active_when.path.trim().is_empty()).then(|| to_condition(&form.active_when)),
    });
    TelemetryConfig {
        retention_days: (days > 0).then_some(days),
        health_rules: form
            .rules
            .iter()
            .filter(|rule| !rule.condition.path.trim().is_empty())
            .map(|rule| HealthRule { condition: to_condition(&rule.condition), severity: rule.severity.clone(), message: rule.message.trim().to_string() })
            .collect(),
        heartbeat,
    }
}

/// Los mismos límites que el servidor, dichos antes de mandar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormError {
    Retention,
    Interval,
    Grace,
    RuleMessage(usize),
    RuleNumber(usize),
    ActiveWhen,
}

pub fn form_errors(form: &ConfigForm) -> Vec<FormError> {
    let mut errors = Vec::new();
    if !form.retention_days.trim().is_empty() && !form.retention_days.trim().parse::<i64>().is_ok_and(|days| (1..=90).contains(&days)) {
        errors.push(FormError::Retention);
    }
    for (index, rule) in form.rules.iter().enumerate() {
        if rule.condition.path.trim().is_empty() {
            continue;
        }
        if rule.message.trim().is_empty() {
            errors.push(FormError::RuleMessage(index));
        }
        if numeric(&rule.condition.op) && parse_value(&rule.condition.op, &rule.condition.value).is_none() {
            errors.push(FormError::RuleNumber(index));
        }
    }
    if form.heartbeat_on {
        if !form.interval_seconds.trim().parse::<i64>().is_ok_and(|seconds| (60..=86_400).contains(&seconds)) {
            errors.push(FormError::Interval);
        }
        let grace = form.grace_seconds.trim();
        if !(grace.is_empty() || grace.parse::<i64>().is_ok_and(|seconds| (0..=86_400).contains(&seconds))) {
            errors.push(FormError::Grace);
        }
        let when = &form.active_when;
        if !when.path.trim().is_empty() && numeric(&when.op) && parse_value(&when.op, &when.value).is_none() {
            errors.push(FormError::ActiveWhen);
        }
    }
    errors
}

/// Todas las rutas hoja de un JSON, para sugerirlas al escribir una regla.
pub fn leaf_paths(value: &Value) -> Vec<String> {
    fn walk(value: &Value, prefix: &str, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    let path = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
                    walk(child, &path, out);
                }
            }
            _ if !prefix.is_empty() => out.push(prefix.to_string()),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(value, "", &mut out);
    out
}

/// Hasta seis rutas que casan con lo escrito, para elegir al teclear una
/// regla. Si lo escrito ya es una de ellas entera no hay nada que ofrecer.
pub fn path_suggestions(paths: &[String], query: &str) -> Vec<String> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<String> = paths.iter().filter(|path| query.is_empty() || path.to_lowercase().contains(&query)).cloned().collect();
    if found.len() == 1 && found[0].to_lowercase() == query {
        return Vec::new();
    }
    found.truncate(6);
    found
}

impl crate::orgs::Orgs {
    /// Las rutas del último estado de un dispositivo del proyecto, para
    /// sugerirlas. Sin dispositivo o si algo falla no hay sugerencias, y se
    /// escribe a mano: no es un error que enseñar.
    pub async fn telemetry_sample_paths(&self, project_id: &str) -> Vec<String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Device {
            device_id: String,
        }
        #[derive(Deserialize)]
        struct Detail {
            device: Option<Value>,
        }
        use crate::chat::query_escaped as q;
        let Ok(devices) = self.core.get_list::<Device>(&format!("/api/v1/telemetry/devices?projectId={}&limit=1", q(project_id))).await else { return Vec::new() };
        let Some(device) = devices.first() else { return Vec::new() };
        match self.core.get::<Detail>(&format!("/api/v1/telemetry/devices/{}/{}", q(project_id), q(&device.device_id))).await {
            Ok(Detail { device: Some(device) }) => leaf_paths(&device),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config() -> TelemetryConfig {
        serde_json::from_value(json!({
            "retentionDays": 14,
            "healthRules": [{ "path": "battery.level", "op": "<", "value": 20, "severity": "warn", "message": "low" }],
            "heartbeat": { "intervalSeconds": 300, "graceSeconds": 60, "activeWhen": { "path": "tracking", "op": "==", "value": true } }
        }))
        .unwrap()
    }

    #[test]
    fn a_saved_config_comes_back_the_same_through_the_form() {
        let original = config();
        assert_eq!(from_form(&to_form(Some(&original))), original);
    }

    #[test]
    fn the_wire_shape_is_what_the_server_reads() {
        let wire = serde_json::to_value(from_form(&to_form(Some(&config())))).unwrap();
        assert_eq!(wire["healthRules"][0]["value"], json!(20));
        assert_eq!(wire["heartbeat"]["activeWhen"]["value"], json!(true));
        assert_eq!(wire["heartbeat"]["intervalSeconds"], json!(300));
    }

    #[test]
    fn a_value_means_what_it_looks_like() {
        assert_eq!(parse_value("==", "true"), Some(json!(true)));
        assert_eq!(parse_value("==", "905"), Some(json!(905)));
        assert_eq!(parse_value("==", "idle"), Some(json!("idle")));
        assert_eq!(parse_value("exists", "x"), None);
        assert_eq!(parse_value(">", "abc"), None);
        assert_eq!(parse_value(">", ""), None);
    }

    #[test]
    fn an_empty_form_sends_an_empty_config_and_a_rule_without_path_is_dropped() {
        let mut form = to_form(None);
        form.rules.push(RuleForm::empty());
        let config = from_form(&form);
        assert_eq!(config, TelemetryConfig::default());
        assert_eq!(serde_json::to_value(&config).unwrap(), json!({}));
        assert!(!config.is_configured());
    }

    #[test]
    fn the_limits_are_told_before_sending() {
        let mut form = to_form(None);
        form.retention_days = "91".into();
        form.heartbeat_on = true;
        form.interval_seconds = "59".into();
        form.grace_seconds = "-1".into();
        form.rules.push(RuleForm { condition: ConditionForm { path: "a".into(), op: ">".into(), value: "x".into() }, severity: "warn".into(), message: " ".into() });
        form.active_when = ConditionForm { path: "b".into(), op: "<".into(), value: "".into() };
        assert_eq!(
            form_errors(&form),
            vec![FormError::Retention, FormError::RuleMessage(0), FormError::RuleNumber(0), FormError::Interval, FormError::Grace, FormError::ActiveWhen]
        );
        form.retention_days = "90".into();
        form.interval_seconds = "60".into();
        form.grace_seconds = String::new();
        form.rules.clear();
        form.active_when = ConditionForm::empty();
        assert!(form_errors(&form).is_empty());
    }

    #[test]
    fn a_project_carries_its_config_as_json_and_opens_it() {
        let project: crate::ReportProject = serde_json::from_value(json!({ "id": "p", "name": "n", "telemetryConfig": { "retentionDays": 7 } })).unwrap();
        assert_eq!(project.telemetry_config().and_then(|config| config.retention_days), Some(7));
        let bare: crate::ReportProject = serde_json::from_value(json!({ "id": "p", "name": "n", "telemetryConfig": null })).unwrap();
        assert_eq!(bare.telemetry_config(), None);
    }

    #[test]
    fn the_paths_suggested_are_the_leaves() {
        assert_eq!(leaf_paths(&json!({ "a": { "b": 1, "c": [1] }, "d": "x" })), vec!["a.b", "a.c", "d"]);
    }

    /// Roturas que atrapa: ofrecer más de seis; distinguir mayúsculas; seguir
    /// ofreciendo la ruta que ya está escrita entera.
    #[test]
    fn typing_a_rule_path_offers_at_most_six_matches() {
        let paths: Vec<String> = ["battery.level", "battery.state", "gps.lat", "gps.lng", "net.type", "net.rssi", "net.ip", "os"].into_iter().map(String::from).collect();
        assert_eq!(path_suggestions(&paths, "").len(), 6);
        assert_eq!(path_suggestions(&paths, " GPS"), ["gps.lat", "gps.lng"]);
        assert!(path_suggestions(&paths, "OS").is_empty());
        assert!(path_suggestions(&paths, "nada").is_empty());
    }
}
