//! Los avisos del sistema que no son un mensaje de chat, y las líneas de
//! organización que se dicen dentro de la app.
//!
//! Vino de `app/src/hooks/use-report-events.ts` (los `notify()` de
//! `report:new`, `report:comment`, `agent:notice`, `telemetry:alert` y
//! `meeting:reminder`, y los `toast` de `org:membership` y `org:role`). Qué se
//! dice lo decide el core; cada plataforma lo enseña y lleva al enlace al
//! pulsar.
//!
//! Dos reglas que la web ya tenía: lo que provocó uno mismo no se avisa
//! (`actorId`), y el trabajo (`agent:notice`) y la telemetría se callan con el
//! mismo interruptor que le pone el servidor a la fila de la campana.

use serde::Deserialize;

use crate::notice_prefs::NotificationPrefs;
use crate::stream::ServerEvent;
use crate::texts::{text, text_with, Locale};
use crate::Core;

/// Una frase del catálogo con sus huecos, o un texto que ya viene escrito
/// (el título de un agente). Se escribe al enseñarla, en el idioma de quien
/// lee.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct AlertText {
    /// Clave del catálogo. Vacía: el texto es `plain`.
    pub key: String,
    pub vars: Vec<AlertVar>,
    pub plain: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct AlertVar {
    pub name: String,
    pub value: String,
}

impl AlertText {
    fn key(key: &str, vars: &[(&str, &str)]) -> Self {
        let vars = vars.iter().map(|(name, value)| AlertVar { name: (*name).into(), value: (*value).into() }).collect();
        Self { key: key.into(), vars, plain: String::new() }
    }

    /// Una línea del catálogo con sus valores, para los avisos breves de la app.
    pub fn line(key: &str, vars: &[(&str, &str)]) -> Self {
        Self::key(key, vars)
    }

    /// Why a gesture failed: the server's known reason, else `fallback_key`.
    pub fn failure(fallback_key: &str, error: &crate::error::ApiError) -> Self {
        Self::key(&crate::texts::error_key(error, fallback_key), &[])
    }

    fn plain(text: impl Into<String>) -> Self {
        Self { key: String::new(), vars: Vec::new(), plain: text.into() }
    }

    pub fn render(&self, locale: Locale) -> String {
        if self.key.is_empty() {
            return self.plain.clone();
        }
        let vars: Vec<(&str, &str)> = self.vars.iter().map(|var| (var.name.as_str(), var.value.as_str())).collect();
        text_with(locale, &self.key, &vars)
    }
}

impl Core {
    pub(crate) fn tell_failure(&self, fallback_key: &str, error: &crate::error::ApiError) {
        self.inner.listener.toast(AlertText::failure(fallback_key, error));
    }
}

/// Un aviso del sistema que no es de una conversación.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct SystemAlert {
    /// Uno por cosa: `report:<id>`, `meeting:<id>`… El siguiente con la misma
    /// etiqueta sustituye al anterior.
    pub tag: String,
    pub title: AlertText,
    pub body: AlertText,
    /// A dónde lleva al pulsarlo, como los enlaces de la campana. Vacío: a
    /// ningún sitio.
    pub link: String,
    /// De qué organización es el enlace, si se sabe.
    pub org_id: Option<String>,
}

impl SystemAlert {
    pub fn title(&self, locale: Locale) -> String {
        self.title.render(locale)
    }

    pub fn body(&self, locale: Locale) -> String {
        self.body.render(locale)
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Wire {
    actor_id: String,
    org_id: String,
    org_name: String,
    report_id: String,
    folio: String,
    title: String,
    body: String,
    from: String,
    joined: bool,
    role: String,
    // `telemetry:alert`
    key: String,
    device: String,
    project: String,
    link: String,
    // `meeting:reminder`
    meeting_id: String,
    space_id: String,
    space_name: String,
}

fn telemetry_title(key: &str) -> Option<&'static str> {
    Some(match key {
        "telemetry.silent" => "notifications:telemetry.silent",
        "telemetry.back" => "notifications:telemetry.back",
        "telemetry.unhealthy" => "notifications:telemetry.unhealthy",
        "telemetry.healthy" => "notifications:telemetry.healthy",
        _ => return None,
    })
}

/// Qué avisa un evento, sin estado: `None` si no toca avisar. `me` es quien
/// mira y `prefs` lo que apagó (`None`: no se sabe, y entonces se avisa, como
/// en la web).
pub fn alert_for(event: &ServerEvent, me: &str, prefs: Option<&NotificationPrefs>) -> Option<SystemAlert> {
    let wire: Wire = serde_json::from_str(&event.data).ok()?;
    let own = !wire.actor_id.is_empty() && wire.actor_id == me;
    let org_id = (!wire.org_id.is_empty()).then(|| wire.org_id.clone());
    let reports_link = |id: &str| if id.is_empty() { String::new() } else { format!("/reports?open={id}") };
    match event.event.as_str() {
        "report:new" if !own => {
            let described = format!("{} {}", wire.folio, wire.title).trim().to_string();
            Some(SystemAlert {
                tag: format!("report:{}", wire.report_id),
                title: AlertText::key("notifications:alert.reportNew", &[]),
                body: if described.is_empty() { AlertText::key("notifications:alert.reportFiled", &[]) } else { AlertText::plain(described) },
                link: reports_link(&wire.report_id),
                org_id,
            })
        }
        "report:comment" if !own => {
            let who = match wire.from.as_str() {
                "reporter" => "notifications:alert.replyReporter",
                from if from.starts_with("project:") => "notifications:alert.replyClient",
                _ => "notifications:alert.replyTeam",
            };
            let named = format!("{} {}", wire.folio, wire.title).trim().to_string();
            Some(SystemAlert {
                tag: format!("report:{}", wire.report_id),
                title: if named.is_empty() { AlertText::key("notifications:alert.replyNew", &[]) } else { AlertText::plain(named) },
                body: AlertText::key(who, &[]),
                link: reports_link(&wire.report_id),
                org_id,
            })
        }
        "telemetry:alert" => {
            let key = telemetry_title(&wire.key)?;
            if prefs.is_some_and(|prefs| prefs.telemetry_quiet) {
                return None;
            }
            let body = [wire.project.as_str(), wire.body.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
            Some(SystemAlert { tag: format!("telemetry:{}", wire.device), title: AlertText::key(key, &[("device", &wire.device)]), body: AlertText::plain(body), link: wire.link, org_id })
        }
        "agent:notice" => {
            if wire.title.is_empty() || prefs.is_some_and(|prefs| prefs.work_quiet) {
                return None;
            }
            Some(SystemAlert { tag: "agent:notice".into(), title: AlertText::plain(wire.title), body: AlertText::plain(wire.body), link: wire.link, org_id })
        }
        "meeting:reminder" => {
            if wire.meeting_id.is_empty() {
                return None;
            }
            let body = if wire.space_name.is_empty() {
                AlertText::key("notifications:alert.meetingNow", &[])
            } else {
                AlertText::key("notifications:alert.meetingNowIn", &[("channel", &wire.space_name)])
            };
            let link = if wire.space_id.is_empty() { String::new() } else { format!("/chat?space={}", wire.space_id) };
            Some(SystemAlert { tag: format!("meeting:{}", wire.meeting_id), title: AlertText::plain(wire.title), body, link, org_id })
        }
        _ => None,
    }
}

/// La línea que se dice dentro de la app al entrar, salir o cambiar de papel
/// en una organización. Se pinta con `render_org`.
pub fn org_line(event: &ServerEvent) -> Option<AlertText> {
    let wire: Wire = serde_json::from_str(&event.data).ok()?;
    // El nombre lo manda el servidor porque quien lo recibe no puede
    // consultarlo: al entrar todavía no tiene permiso, y al salir ya no.
    match event.event.as_str() {
        "org:membership" => {
            let key = if wire.joined { "org:membership.added" } else { "org:membership.removed" };
            Some(AlertText::key(key, &[("org", &wire.org_name)]))
        }
        "org:role" => Some(AlertText::key("org:membership.roleChanged", &[("org", &wire.org_name), ("role", &wire.role)])),
        _ => None,
    }
}

impl AlertText {
    /// Como `render`, con «la organización» donde no se supo el nombre.
    pub fn render_org(&self, locale: Locale) -> String {
        let generic = text(locale, "common:misc.organization");
        let vars: Vec<(&str, &str)> = self
            .vars
            .iter()
            .map(|var| (var.name.as_str(), if var.name == "org" && var.value.is_empty() { generic.as_str() } else { var.value.as_str() }))
            .collect();
        text_with(locale, &self.key, &vars)
    }
}

impl Core {
    /// Un evento del servidor: lo que avisa o dice se le da a quien pinta.
    /// Si hay que saber qué apagó la persona y no se sabe aún, se pide antes.
    pub(crate) fn alert_event(&self, event: &ServerEvent) {
        if let Some(line) = org_line(event) {
            self.inner.listener.toast(line);
            return;
        }
        if !matches!(event.event.as_str(), "report:new" | "report:comment" | "telemetry:alert" | "agent:notice" | "meeting:reminder") {
            return;
        }
        let Some(me) = self.session().map(|session| session.id) else { return };
        let core = self.clone();
        let event = event.clone();
        crate::rt::spawn(async move {
            let prefs = core.notification_prefs().cached_or_load().await;
            if let Some(alert) = alert_for(&event, &me, prefs.as_ref()) {
                core.inner.listener.alert(alert);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(name: &str, data: serde_json::Value) -> ServerEvent {
        ServerEvent { event: name.into(), data: data.to_string() }
    }

    fn quiet() -> NotificationPrefs {
        NotificationPrefs { work_quiet: true, telemetry_quiet: true, ..NotificationPrefs::default() }
    }

    /// Roturas que atrapa: avisar de un reporte que uno mismo levantó; perder
    /// el enlace a su reporte.
    #[test]
    fn a_new_report_is_told_unless_it_is_your_own() {
        let report = |actor: &str| event("report:new", serde_json::json!({ "actorId": actor, "reportId": "r1", "folio": "acme-9", "title": "No carga" }));
        let alert = alert_for(&report("other"), "me", None).expect("avisa");
        assert_eq!(alert.link, "/reports?open=r1");
        assert_eq!(alert.body(Locale::En), "acme-9 No carga");
        assert_eq!(alert.title(Locale::En), "New report");
        assert!(alert_for(&report("me"), "me", None).is_none());
    }

    /// Roturas que atrapa: llamar «reportante» a quien contestó desde la app
    /// del cliente o desde el equipo.
    #[test]
    fn a_reply_says_who_replied() {
        let reply = |from: &str| event("report:comment", serde_json::json!({ "from": from, "reportId": "r1" }));
        assert_eq!(alert_for(&reply("reporter"), "me", None).unwrap().body(Locale::En), "The reporter replied");
        assert_eq!(alert_for(&reply("project:p1"), "me", None).unwrap().body(Locale::En), "The client's app replied");
        assert_eq!(alert_for(&reply("user"), "me", None).unwrap().body(Locale::En), "Someone on the team replied");
    }

    /// Roturas que atrapa: ignorar el interruptor de trabajo o el de
    /// telemetría; avisar de una clave de telemetría que no se conoce.
    #[test]
    fn work_and_telemetry_obey_their_switches() {
        let agent = event("agent:notice", serde_json::json!({ "title": "Mira esto", "body": "ya" }));
        assert!(alert_for(&agent, "me", None).is_some());
        assert!(alert_for(&agent, "me", Some(&NotificationPrefs::default())).is_some());
        assert!(alert_for(&agent, "me", Some(&quiet())).is_none());
        let silent = event("telemetry:alert", serde_json::json!({ "key": "telemetry.silent", "device": "sensor-1", "project": "P", "body": "sin datos" }));
        let alert = alert_for(&silent, "me", None).unwrap();
        assert_eq!(alert.title(Locale::En), "sensor-1 stopped sending");
        assert_eq!(alert.body(Locale::En), "P · sin datos");
        assert!(alert_for(&silent, "me", Some(&quiet())).is_none());
        assert!(alert_for(&event("telemetry:alert", serde_json::json!({ "key": "telemetry.nope", "device": "x" })), "me", None).is_none());
    }

    #[test]
    fn a_meeting_reminder_names_its_channel_and_leads_to_it() {
        let reminder = event("meeting:reminder", serde_json::json!({ "meetingId": "m1", "title": "Semanal", "spaceId": "s1", "spaceName": "producto" }));
        let alert = alert_for(&reminder, "me", None).unwrap();
        assert_eq!(alert.title(Locale::En), "Semanal");
        assert_eq!(alert.body(Locale::En), "Starting now in #producto");
        assert_eq!(alert.link, "/chat?space=s1");
        assert!(alert_for(&event("meeting:reminder", serde_json::json!({ "title": "x" })), "me", None).is_none());
    }

    /// Roturas que atrapa: confundir «te añadieron» con «te quitaron» o con un
    /// cambio de papel; dejar un hueco vacío cuando no llega el nombre.
    #[test]
    fn the_organization_lines_say_what_happened() {
        let line = |name: &str, data: serde_json::Value| org_line(&event(name, data)).unwrap().render_org(Locale::En);
        assert_eq!(line("org:membership", serde_json::json!({ "orgName": "Portento", "joined": true })), "You were added to Portento");
        assert_eq!(line("org:membership", serde_json::json!({ "orgName": "Portento", "joined": false })), "You no longer belong to Portento");
        assert_eq!(line("org:role", serde_json::json!({ "orgName": "Portento", "role": "viewer" })), "Your role in Portento is now viewer");
        assert_eq!(line("org:membership", serde_json::json!({ "joined": true })), "You were added to Organization");
        assert!(org_line(&event("chat:message", serde_json::json!({}))).is_none());
    }
}
