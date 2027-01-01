//! Qué te llega: las preferencias de avisos de la persona.
//!
//! Vino de `NotificationPrefsDialog.tsx` y `inbox.store.ts`. Viven en el
//! servidor (`/api/v1/notifications/preferences`): es él quien decide qué fila
//! escribe en la campana y qué manda al teléfono. Aquí se leen, se cambian de
//! una en una y se guardan; el servidor contesta con lo que quedó (fuerza
//! `mentions` encendido) y esa respuesta es la que vale.
//!
//! Que te mencionen no es un interruptor: se dice como un hecho (ver
//! `NotificationPrefs::mentions`).

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::texts::{text, Locale};
use crate::Core;

const PATH: &str = "/api/v1/notifications/preferences";

/// Lo que el servidor guarda. Los `*_quiet` están invertidos a propósito: una
/// columna nueva sobre filas que ya existen nace en el cero de su tipo, y al
/// derecho habría llegado apagada a quien ya tenía preferencias.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NotificationPrefs {
    pub mentions: bool,
    pub dms: bool,
    pub comments: bool,
    pub reports: bool,
    pub messages: bool,
    pub work_quiet: bool,
    pub meetings_quiet: bool,
    pub ci_quiet: bool,
    pub telemetry_quiet: bool,
    pub backups_quiet: bool,
    pub push_quiet: bool,
    pub push_ci: bool,
}

/// Todo encendido, que es lo que recibe quien no tiene preferencias: enseñar
/// todo apagado mientras carga sería un diálogo que miente.
impl Default for NotificationPrefs {
    fn default() -> Self {
        Self {
            mentions: true,
            dms: true,
            comments: true,
            reports: true,
            messages: true,
            work_quiet: false,
            meetings_quiet: false,
            ci_quiet: false,
            telemetry_quiet: false,
            backups_quiet: false,
            push_quiet: false,
            push_ci: false,
        }
    }
}

/// Cada interruptor del diálogo, en su orden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum PrefKey {
    Dms,
    Comments,
    Reports,
    Messages,
    Work,
    Meetings,
    Ci,
    Telemetry,
    Backups,
    Push,
    PushCi,
}

pub const PREF_KEYS: [PrefKey; 11] = [
    PrefKey::Dms,
    PrefKey::Comments,
    PrefKey::Reports,
    PrefKey::Messages,
    PrefKey::Work,
    PrefKey::Meetings,
    PrefKey::Ci,
    PrefKey::Telemetry,
    PrefKey::Backups,
    PrefKey::Push,
    PrefKey::PushCi,
];

impl PrefKey {
    fn names(self) -> (&'static str, &'static str) {
        match self {
            PrefKey::Dms => ("notifications:prefs.dms", "notifications:prefs.dmsHint"),
            PrefKey::Comments => ("notifications:prefs.comments", "notifications:prefs.commentsHint"),
            PrefKey::Reports => ("notifications:prefs.reports", "notifications:prefs.reportsHint"),
            PrefKey::Messages => ("notifications:prefs.messages", "notifications:prefs.messagesHint"),
            PrefKey::Work => ("notifications:prefs.work", "notifications:prefs.workHint"),
            PrefKey::Meetings => ("notifications:prefs.meetings", "notifications:prefs.meetingsHint"),
            PrefKey::Ci => ("notifications:prefs.ci", "notifications:prefs.ciHint"),
            PrefKey::Telemetry => ("notifications:prefs.telemetry", "notifications:prefs.telemetryHint"),
            PrefKey::Backups => ("notifications:prefs.backups", "notifications:prefs.backupsHint"),
            PrefKey::Push => ("notifications:prefs.push", "notifications:prefs.pushHint"),
            PrefKey::PushCi => ("notifications:prefs.pushCi", "notifications:prefs.pushCiHint"),
        }
    }

    /// Si el interruptor se ve encendido: en los invertidos, lo contrario de
    /// lo guardado.
    pub fn is_on(self, prefs: &NotificationPrefs) -> bool {
        match self {
            PrefKey::Dms => prefs.dms,
            PrefKey::Comments => prefs.comments,
            PrefKey::Reports => prefs.reports,
            PrefKey::Messages => prefs.messages,
            PrefKey::Work => !prefs.work_quiet,
            PrefKey::Meetings => !prefs.meetings_quiet,
            PrefKey::Ci => !prefs.ci_quiet,
            PrefKey::Telemetry => !prefs.telemetry_quiet,
            PrefKey::Backups => !prefs.backups_quiet,
            PrefKey::Push => !prefs.push_quiet,
            PrefKey::PushCi => prefs.push_ci,
        }
    }

    /// Las preferencias con este interruptor dado la vuelta.
    pub fn toggled(self, prefs: &NotificationPrefs) -> NotificationPrefs {
        let mut next = prefs.clone();
        match self {
            PrefKey::Dms => next.dms = !next.dms,
            PrefKey::Comments => next.comments = !next.comments,
            PrefKey::Reports => next.reports = !next.reports,
            PrefKey::Messages => next.messages = !next.messages,
            PrefKey::Work => next.work_quiet = !next.work_quiet,
            PrefKey::Meetings => next.meetings_quiet = !next.meetings_quiet,
            PrefKey::Ci => next.ci_quiet = !next.ci_quiet,
            PrefKey::Telemetry => next.telemetry_quiet = !next.telemetry_quiet,
            PrefKey::Backups => next.backups_quiet = !next.backups_quiet,
            PrefKey::Push => next.push_quiet = !next.push_quiet,
            PrefKey::PushCi => next.push_ci = !next.push_ci,
        }
        next
    }
}

/// Un interruptor tal como se pinta.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct PrefRow {
    pub key: PrefKey,
    pub label: String,
    pub hint: String,
    pub on: bool,
}

pub fn pref_rows(prefs: &NotificationPrefs, locale: Locale) -> Vec<PrefRow> {
    PREF_KEYS
        .into_iter()
        .map(|key| {
            let (label, hint) = key.names();
            PrefRow { key, label: text(locale, label), hint: text(locale, hint), on: key.is_on(prefs) }
        })
        .collect()
}

/// Lo que hay detrás de las preferencias.
#[derive(Default)]
pub(crate) struct PrefsData {
    prefs: Option<NotificationPrefs>,
}

pub struct PrefsHandle {
    core: Core,
}

impl Core {
    pub fn notification_prefs(&self) -> PrefsHandle {
        PrefsHandle { core: self.clone() }
    }
}

impl PrefsHandle {
    fn data(&self) -> std::sync::MutexGuard<'_, PrefsData> {
        self.core.inner.prefs.lock().expect("prefs lock")
    }

    /// Nothing if it is not for who is in now.
    fn put(&self, asked: crate::asked::Asked, prefs: NotificationPrefs) {
        let mut data = self.data();
        if self.core.is_theirs(asked) {
            data.prefs = Some(prefs);
        }
    }

    /// Lo último que se supo, si se supo algo.
    pub fn current(&self) -> Option<NotificationPrefs> {
        self.data().prefs.clone()
    }

    /// Trae las del servidor. Si falla se queda lo que hubiera: no saberlas es
    /// abrir con todo encendido, no algo por lo que interrumpir a nadie.
    pub async fn load(&self) -> Option<NotificationPrefs> {
        let asked = self.core.asked();
        if let Ok(prefs) = self.core.get::<NotificationPrefs>(PATH).await {
            self.put(asked, prefs);
        }
        self.current()
    }

    pub(crate) async fn cached_or_load(&self) -> Option<NotificationPrefs> {
        match self.current() {
            Some(prefs) => Some(prefs),
            None => self.load().await,
        }
    }

    /// Da la vuelta a un interruptor y lo guarda. Al principio se pone tal
    /// cual, y la respuesta del servidor gana; si falla, se vuelve a lo de
    /// antes y se dice por qué.
    pub async fn toggle(&self, key: PrefKey) -> Result<NotificationPrefs, ApiError> {
        let asked = self.core.asked();
        let before = self.current().unwrap_or_default();
        let wanted = key.toggled(&before);
        self.put(asked, wanted.clone());
        let body = serde_json::to_value(&wanted).map_err(|error| ApiError::Storage(error.to_string()))?;
        match self.core.call::<NotificationPrefs>("PATCH", PATH, Some(body)).await {
            Ok(saved) => {
                self.put(asked, saved.clone());
                Ok(saved)
            }
            Err(error) => {
                self.put(asked, before);
                Err(error)
            }
        }
    }

    pub(crate) fn clear(&self) {
        *self.data() = PrefsData::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Roturas que atrapa: no darle la vuelta a los invertidos (el interruptor
    /// de «Tu trabajo» se vería apagado justo cuando está encendido); cambiar
    /// más de un campo; que un interruptor no se pueda volver a poner.
    #[test]
    fn a_switch_shows_what_it_does_and_flips_only_itself() {
        let prefs = NotificationPrefs::default();
        for key in PREF_KEYS {
            let flipped = key.toggled(&prefs);
            assert_ne!(key.is_on(&prefs), key.is_on(&flipped), "{key:?}");
            assert_eq!(key.toggled(&flipped), prefs, "{key:?} no vuelve");
            for other in PREF_KEYS.into_iter().filter(|other| *other != key) {
                assert_eq!(other.is_on(&prefs), other.is_on(&flipped), "{key:?} movió {other:?}");
            }
        }
        assert!(PrefKey::Work.is_on(&prefs), "sin tocar, tu trabajo llega");
        assert!(!PrefKey::PushCi.is_on(&prefs), "el CI al teléfono viene apagado");
        assert!(PrefKey::Work.toggled(&prefs).work_quiet);
    }

    /// Roturas que atrapa: perder las menciones al guardar (el servidor las
    /// fuerza, pero lo que se manda las lleva); un nombre de campo que no es
    /// el del servidor.
    #[test]
    fn it_speaks_the_servers_field_names() {
        let wire = serde_json::to_value(NotificationPrefs::default()).unwrap();
        assert_eq!(wire["mentions"], true);
        for field in ["workQuiet", "meetingsQuiet", "ciQuiet", "telemetryQuiet", "backupsQuiet", "pushQuiet", "pushCi"] {
            assert!(wire.get(field).is_some(), "{field}");
        }
        let read: NotificationPrefs = serde_json::from_str(r#"{"dms":false}"#).unwrap();
        assert!(!read.dms && read.comments && !read.work_quiet, "lo que falta es lo de por omisión");
    }

    #[test]
    fn every_row_has_text_in_both_languages() {
        for locale in [Locale::En, Locale::Es] {
            for row in pref_rows(&NotificationPrefs::default(), locale) {
                assert!(!row.label.contains("notifications:") && !row.label.is_empty(), "{:?}", row.key);
                assert!(!row.hint.contains("notifications:") && !row.hint.is_empty(), "{:?}", row.key);
            }
        }
    }
}

/// Un aviso que esta sesión entregó al sistema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivered {
    pub title: String,
    pub at: chrono::DateTime<chrono::Utc>,
}

/// Lo que esta sesión entregó al sistema, lo más nuevo primero
/// (`RegistroDeEntrega` en `NotificationPrefsDialog.tsx`). El sistema no
/// contesta si lo enseñó, así que lo único que se puede decir es «entregado».
#[derive(Debug, Clone, Default)]
pub struct DeliveryLog {
    entries: std::collections::VecDeque<Delivered>,
}

/// Cuántos se guardan: una sesión larga no puede crecer sin tope.
pub const DELIVERY_LOG_CAP: usize = 50;

impl DeliveryLog {
    pub fn record(&mut self, title: &str, at: chrono::DateTime<chrono::Utc>) {
        self.entries.push_front(Delivered { title: title.to_string(), at });
        self.entries.truncate(DELIVERY_LOG_CAP);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn entries(&self) -> impl Iterator<Item = &Delivered> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod delivery_log_tests {
    use super::*;
    use chrono::TimeZone;

    /// Lo más nuevo va primero, el registro tiene tope y vaciar lo vacía.
    ///
    /// Roturas que atrapa: añadir al final (el último aviso al fondo); quitar
    /// el tope (una sesión de días guarda todo); que vaciar deje algo.
    #[test]
    fn the_newest_goes_first_and_the_log_has_a_cap() {
        let at = |minute| chrono::Utc.with_ymd_and_hms(2026, 12, 7, 12, minute, 0).unwrap();
        let mut log = DeliveryLog::default();
        log.record("first", at(0));
        log.record("second", at(1));
        assert_eq!(log.entries().map(|entry| entry.title.as_str()).collect::<Vec<_>>(), ["second", "first"]);
        for n in 0..DELIVERY_LOG_CAP + 10 {
            log.record(&format!("n{n}"), at(2));
        }
        assert_eq!(log.len(), DELIVERY_LOG_CAP);
        assert_eq!(log.entries().next().unwrap().title, format!("n{}", DELIVERY_LOG_CAP + 9));
        log.clear();
        assert!(log.is_empty());
    }
}
