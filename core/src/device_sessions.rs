//! Signed-in devices: what a person sees under «Devices» and can close, and
//! what this client says about itself so it shows up there with a name.

use serde::{Deserialize, Serialize};

use crate::dates::{date_and_time, short_date};
use crate::error::ApiError;
use crate::texts::{text, text_with, Locale};
use crate::Core;

/// What this client says it is. The server keeps it on the session; it is a
/// label for its owner, never something that grants anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Device {
    /// `desktop`, `android` or `ios`. The web is told apart by the server.
    pub kind: String,
    pub name: String,
    pub os: String,
    pub version: String,
}

/// One signed-in device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct DeviceSession {
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub device_os: String,
    #[serde(default)]
    pub version: String,
    pub signed_in_at: String,
    pub last_used_at: String,
    #[serde(default)]
    pub current: bool,
}

/// The same, with what is said of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct DeviceRow {
    #[serde(flatten)]
    pub session: DeviceSession,
    pub title: String,
    pub details: String,
}

fn kind_label(locale: Locale, kind: &str) -> Option<String> {
    matches!(kind, "web" | "desktop" | "android" | "ios").then(|| text(locale, &format!("nav:devices.kind.{kind}")))
}

fn os_label(os: &str) -> &str {
    match os {
        "linux" => "Linux",
        "macos" => "macOS",
        "windows" => "Windows",
        "android" => "Android",
        "ios" => "iOS",
        other => other,
    }
}

/// The line a device is recognised by: its name, else its kind, else «Unknown
/// device» (sessions from before cac kept this).
pub fn device_title(locale: Locale, session: &DeviceSession) -> String {
    if !session.device_name.is_empty() {
        return session.device_name.clone();
    }
    kind_label(locale, &session.kind).unwrap_or_else(|| text(locale, "nav:devices.unknown"))
}

/// Kind, system and version, without repeating the kind when it is the title.
pub fn device_details(locale: Locale, session: &DeviceSession) -> String {
    let kind = if session.device_name.is_empty() { None } else { kind_label(locale, &session.kind) };
    // An Android phone would read «Android · Android».
    let os = Some(os_label(&session.device_os).to_string()).filter(|os| kind.as_ref() != Some(os));
    let parts = [
        kind,
        os,
        Some(session.version.clone()),
    ];
    parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// When it signed in and when it was last used, on the clock of whoever reads.
pub fn device_times<Viewer: chrono::TimeZone>(locale: Locale, session: &DeviceSession, viewer: &Viewer) -> String {
    let local = |stamp: &str| chrono::DateTime::parse_from_rfc3339(stamp).ok().map(|at| at.with_timezone(viewer).naive_local());
    let signed_in = local(&session.signed_in_at)
        .map(|at| text_with(locale, "nav:devices.signedIn", &[("date", &short_date(locale, at.date()))]));
    let used = local(&session.last_used_at)
        .map(|at| text_with(locale, "nav:devices.lastUsed", &[("date", &date_and_time(locale, at))]));
    [signed_in, used].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// The routes whose body says which device is calling: the ones that open a
/// session or renew it.
const DESCRIBED: [&str; 3] = ["/api/v1/auth/login", "/api/v1/auth/refresh", "/api/v1/auth/change-password"];

impl Core {
    /// The body of a request with this device added, where the server wants it.
    pub(crate) fn with_device(&self, path: &str, body: Option<String>) -> Option<String> {
        let Some(device) = self.inner.config.device.as_ref().filter(|_| DESCRIBED.contains(&path)) else { return body };
        let mut value = match &body {
            Some(raw) => serde_json::from_str(raw).unwrap_or(serde_json::Value::Null),
            None => serde_json::json!({}),
        };
        let Some(fields) = value.as_object_mut() else { return body };
        fields.insert("device".into(), serde_json::json!(device));
        Some(value.to_string())
    }

    /// My signed-in devices, the last used first.
    pub async fn device_sessions(&self) -> Result<Vec<DeviceSession>, ApiError> {
        self.get_list("/api/v1/auth/sessions").await
    }

    pub async fn device_rows(&self, locale: Locale) -> Result<Vec<DeviceRow>, ApiError> {
        let sessions = self.device_sessions().await?;
        Ok(sessions.into_iter().map(|session| DeviceRow { title: device_title(locale, &session), details: device_details(locale, &session), session }).collect())
    }

    /// Signs one of my devices out.
    pub async fn close_device_session(&self, id: &str) -> Result<(), ApiError> {
        self.call_ok("DELETE", &format!("/api/v1/auth/sessions/{id}"), None).await
    }

    /// Signs out every device of mine but this one.
    pub async fn close_other_device_sessions(&self) -> Result<(), ApiError> {
        self.call_ok("DELETE", "/api/v1/auth/sessions", None).await
    }
}
