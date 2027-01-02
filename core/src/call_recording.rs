//! Grabar la llamada: empezar, parar, el consentimiento y el aviso a quien entra.
//!
//! Vino de `app/src/store/recordings.store.ts`, de `RecordingConsentDialog.tsx`,
//! `RecordingBanner.tsx`, `useRecordingNotice.ts` y del `stopConfirm` de
//! `VoiceStage.tsx`.
//!
//! **El botón no enciende el chip REC.** Lo enciende el motor cuando el SFU
//! dice que el metadata de la sala cambió (`VoiceEvent::Recording`). Por eso
//! empezar y parar no tocan `VoiceState.recording`: un aviso de grabación en
//! el que no se puede confiar es peor que ninguno.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::stream::ServerEvent;
use crate::texts::{text, text_with, Locale};
use crate::voice::{Voice, VoiceEvent, VoicePhase, VoiceState};

/// Lo que dice el servidor de grabar aquí (`domain.RecordingPolicy`).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Policy {
    enabled: bool,
    active: Option<Active>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Active {
    started_by: String,
}

/// `call:status` (`domain.CallStatus`): la grabación de una sala cambió.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct CallStatus {
    space_id: String,
    invite_id: Option<String>,
}

/// Alguien se adelantó: la grabación ya había empezado cuando se pulsó.
/// `by` es la identidad de quien la empezó; vacía si no se sabe.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct RecordingNote {
    pub by: String,
}

/// La pregunta de parar la grabación, ya en el idioma de quien la lee.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopQuestion {
    pub title: String,
    pub body: String,
    pub confirm: String,
}

/// La pregunta de empezar, que siempre se hace: lo que graba no se ve hasta
/// que ya pasó, y el botón está al lado del de silenciarse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentQuestion {
    pub title: String,
    pub body: String,
    pub confirm: String,
}

/// De qué sala se pregunta y se graba: `meet:<id>` en una reunión, el canal si
/// no. Una reunión que cuelga de un canal es otra sala y se graba aparte.
fn scope(state: &VoiceState) -> Option<Scope> {
    if state.phase == VoicePhase::Out {
        return None;
    }
    match (&state.meet_id, &state.space_id) {
        (Some(invite), _) => Some(Scope::Meeting(invite.clone())),
        (None, Some(space)) => Some(Scope::Channel(space.clone())),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Scope {
    Meeting(String),
    Channel(String),
}

impl Scope {
    fn path(&self) -> String {
        match self {
            Scope::Meeting(invite) => format!("/api/v1/call-invites/{invite}/recordings"),
            Scope::Channel(space) => format!("/api/v1/task-spaces/{space}/recordings"),
        }
    }

    fn is(&self, status: &CallStatus) -> bool {
        match (self, &status.invite_id) {
            (Scope::Meeting(mine), Some(theirs)) => mine == theirs,
            (Scope::Channel(mine), None) => *mine == status.space_id,
            _ => false,
        }
    }
}

/// Si hay botón de grabar: el servidor la tiene montada y se está dentro.
pub fn can_record(state: &VoiceState) -> bool {
    state.phase == VoicePhase::In && state.recording_enabled
}

/// Si la franja de «esta llamada se graba» se enseña: hay grabación y quien
/// mira no la ha dado por leída. Se avisa **una vez por grabación**: parar y
/// volver a empezar es otra, y vuelve a avisar.
pub fn recording_banner_shown(state: &VoiceState) -> bool {
    state.recording.as_ref().is_some_and(|recording| state.recording_seen.as_deref() != Some(recording.id.as_str()))
}

/// El nombre de una identidad de la sala, si está.
pub fn name_in_room(state: &VoiceState, identity: &str) -> Option<String> {
    state.people.iter().find(|peer| peer.identity == identity).map(|peer| peer.name.clone())
}

pub fn consent_question(locale: Locale) -> ConsentQuestion {
    ConsentQuestion {
        title: text(locale, "recordings:consentTitle"),
        // Lo que entra, lo que no, y quién lo va a ver: lo que alguien
        // querría saber antes de decir que sí.
        body: [text(locale, "recordings:consentBody"), text(locale, "recordings:consentWhere"), text(locale, "recordings:consentEveryone")].join("\n\n"),
        confirm: text(locale, "recordings:consentConfirm"),
    }
}

/// Parar también pregunta, y dice de quién es: no es lo mismo cortar la tuya
/// que la de otro. `None` si no se graba.
pub fn stop_question(state: &VoiceState, locale: Locale) -> Option<StopQuestion> {
    let recording = state.recording.as_ref()?;
    let body = if state.me.as_deref() == Some(recording.by.as_str()) {
        text(locale, "recordings:stopConfirmMine")
    } else {
        let name = name_in_room(state, &recording.by).unwrap_or_else(|| text(locale, "recordings:chipUnknown"));
        text_with(locale, "recordings:stopConfirmTheirs", &[("name", &name)])
    };
    Some(StopQuestion { title: text(locale, "recordings:stopConfirmTitle"), body, confirm: text(locale, "recordings:stopConfirmAction") })
}

/// «X ya había empezado a grabar», o la versión sin nombre.
pub fn already_started_phrase(state: &VoiceState, note: &RecordingNote, locale: Locale) -> String {
    match name_in_room(state, &note.by) {
        Some(name) => text_with(locale, "recordings:alreadyStarted", &[("name", &name)]),
        None => text(locale, "recordings:alreadyStartedUnknown"),
    }
}

/// Por qué no se pudo empezar o parar, dicho para quien lo lee: el motivo del
/// servidor si el catálogo lo conoce, y si no, el genérico.
pub fn recording_error_phrase(code: &str, locale: Locale) -> String {
    let key = format!("errors:{code}");
    if !code.is_empty() && crate::texts::has_text(&key) {
        text(locale, &key)
    } else {
        text(locale, "common:misc.errSave")
    }
}

/// El aviso para quien no está mirando la sala: alguien empezó a grabar.
pub fn started_notice(state: &VoiceState, locale: Locale) -> Option<(String, String)> {
    let recording = state.recording.as_ref()?;
    let title = match name_in_room(state, &recording.by) {
        Some(name) => text_with(locale, "recordings:startedToast", &[("name", &name)]),
        None => text(locale, "recordings:joinedBannerTitle"),
    };
    Some((title, text(locale, "recordings:joinedBannerBody")))
}

impl Voice {
    /// Pregunta si se puede grabar aquí. Un fallo esconde el botón, que es lo
    /// mismo que `enabled: false`: no se pidió nada, no hay nada que decir.
    pub async fn load_recording_policy(&self) {
        let Some(scope) = scope(&self.state()) else { return };
        let policy = self.core.get::<Policy>(&format!("{}/policy", scope.path())).await.unwrap_or_default();
        self.change(|state| {
            if self::scope(state).map(|now| now.key()) == Some(scope.key()) {
                state.recording_enabled = policy.enabled;
            }
        });
    }

    /// Empieza a grabar. **No pinta nada**: el chip llega por el metadata de
    /// la sala. Si otra persona pulsó primero (409 `already-recording`) no es
    /// un fallo: se dice quién la empezó.
    pub async fn start_recording(&self) -> Result<(), ApiError> {
        let state = self.state();
        let Some(scope) = scope(&state) else { return Ok(()) };
        if state.recording_busy {
            return Ok(());
        }
        self.change(|state| {
            state.recording_busy = true;
            state.recording_error = None;
        });
        let answer = self.core.call_ok("POST", &scope.path(), Some(serde_json::json!({}))).await;
        let already = matches!(&answer, Err(ApiError::Server { code, .. }) if code == "already-recording");
        let by = if already {
            // Quién la empezó sale de la política, que se vuelve a leer.
            self.core.get::<Policy>(&format!("{}/policy", scope.path())).await.ok().and_then(|policy| policy.active).map(|active| active.started_by)
        } else {
            None
        };
        self.change(|state| {
            state.recording_busy = false;
            if already {
                state.recording_note = Some(RecordingNote { by: by.unwrap_or_default() });
            } else if let Err(error) = &answer {
                state.recording_error = Some(error_code(error));
            }
        });
        if already {
            return Ok(());
        }
        answer
    }

    /// Para la que está en curso. Tampoco pinta: el chip se apaga con el
    /// metadata.
    pub async fn stop_recording(&self) -> Result<(), ApiError> {
        let state = self.state();
        let Some(recording) = state.recording.clone() else { return Ok(()) };
        if state.recording_busy {
            return Ok(());
        }
        self.change(|state| {
            state.recording_busy = true;
            state.recording_error = None;
        });
        let answer = self.core.call_ok("POST", &format!("/api/v1/recordings/{}/stop", recording.id), Some(serde_json::json!({}))).await;
        self.change(|state| {
            state.recording_busy = false;
            if let Err(error) = &answer {
                state.recording_error = Some(error_code(error));
            }
        });
        answer
    }

    /// La franja ya se leyó (o se eligió quedarse): no vuelve por esta
    /// grabación.
    pub fn dismiss_recording_banner(&self) {
        self.change(|state| state.recording_seen = state.recording.as_ref().map(|recording| recording.id.clone()));
    }

    pub fn clear_recording_note(&self) {
        self.change(|state| state.recording_note = None);
    }

    pub fn clear_recording_error(&self) {
        self.change(|state| state.recording_error = None);
    }

    /// `call:status`: se refresca lo que se sabe de esta sala, y se avisa a
    /// quien tenga Grabaciones abierto (`recordings_rev`) para que se vuelva
    /// a pedir: «procesando…» pasa a reproducible sin recargar.
    pub(crate) fn recording_status_event(&self, event: &ServerEvent) {
        if event.event != "call:status" {
            return;
        }
        let Ok(status) = serde_json::from_str::<CallStatus>(&event.data) else { return };
        if status.space_id.is_empty() {
            return;
        }
        self.change(|state| state.recordings_rev += 1);
        if scope(&self.state()).is_some_and(|scope| scope.is(&status)) {
            if crate::rt::can_spawn() {
                let voice = self.core.voice();
                crate::rt::spawn(async move { voice.load_recording_policy().await });
            }
        }
    }
}

impl Scope {
    fn key(&self) -> String {
        match self {
            Scope::Meeting(invite) => format!("meet:{invite}"),
            Scope::Channel(space) => space.clone(),
        }
    }
}

/// El código con el que el servidor rechazó, o uno genérico.
fn error_code(error: &ApiError) -> String {
    match error {
        ApiError::Server { code, .. } if !code.is_empty() => code.clone(),
        _ => "recording-failed".into(),
    }
}

/// Lo que dice el metadata de la sala sobre la grabación (`markRoom` en el
/// backend), para un motor que no lo lea él: mismo criterio que
/// `voice/src/recording.rs`. Sin `id` y `by` no hay aviso, y algo roto o vacío
/// es «no se graba».
pub fn room_metadata_event(metadata: &str) -> VoiceEvent {
    let value: serde_json::Value = serde_json::from_str(metadata).unwrap_or_default();
    let field = |name: &str| value["recording"][name].as_str().unwrap_or_default().to_string();
    let (id, by) = (field("id"), field("by"));
    if id.is_empty() || by.is_empty() {
        return VoiceEvent::Recording { active: false, id: String::new(), by: String::new(), since: String::new() };
    }
    VoiceEvent::Recording { active: true, id, by, since: field("since") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::{VoicePeer, VoiceRecording};

    fn room() -> VoiceState {
        VoiceState {
            phase: VoicePhase::In,
            space_id: Some("s1".into()),
            me: Some("u1".into()),
            people: vec![VoicePeer { identity: "u1".into(), name: "Ana".into() }, VoicePeer { identity: "u2".into(), name: "Luis".into() }],
            ..VoiceState::default()
        }
    }

    fn recording_by(by: &str, id: &str) -> VoiceRecording {
        VoiceRecording { id: id.into(), by: by.into(), since: String::new() }
    }

    /// Una reunión se graba por su sala y no por el canal del que cuelga.
    ///
    /// Roturas que atrapa: pedir la política del canal en una reunión (vería
    /// el REC del canal como suyo); callar la ruta de la reunión.
    #[test]
    fn a_meeting_is_recorded_by_its_own_room() {
        let mut state = room();
        assert_eq!(scope(&state).unwrap().path(), "/api/v1/task-spaces/s1/recordings");
        state.space_id = None;
        state.meet_id = Some("m7".into());
        state.meet_space_id = Some("s1".into());
        assert_eq!(scope(&state).unwrap().path(), "/api/v1/call-invites/m7/recordings");
        state.phase = VoicePhase::Out;
        assert!(scope(&state).is_none(), "fuera de la sala no hay a qué preguntar");
    }

    /// El botón sólo existe dentro y con la grabación montada.
    ///
    /// Roturas que atrapa: enseñarlo con `enabled: false`; enseñarlo
    /// mientras todavía se entra.
    #[test]
    fn the_button_needs_the_server_to_offer_it_and_being_inside() {
        let mut state = room();
        assert!(!can_record(&state));
        state.recording_enabled = true;
        assert!(can_record(&state));
        state.phase = VoicePhase::Joining;
        assert!(!can_record(&state));
    }

    /// La franja avisa una vez por grabación.
    ///
    /// Roturas que atrapa: no avisar a quien entra con la grabación en curso;
    /// seguir enseñándola tras «Entendido»; no volver a avisar cuando se para
    /// y se empieza otra (comparar un booleano en vez del id).
    #[test]
    fn the_banner_shows_once_per_recording() {
        let mut state = room();
        assert!(!recording_banner_shown(&state), "sin grabación no hay franja");
        state.recording = Some(recording_by("u2", "r1"));
        assert!(recording_banner_shown(&state));
        state.recording_seen = Some("r1".into());
        assert!(!recording_banner_shown(&state));
        state.recording = Some(recording_by("u2", "r2"));
        assert!(recording_banner_shown(&state), "otra grabación vuelve a avisar");
    }

    /// Parar dice de quién es la grabación.
    ///
    /// Roturas que atrapa: decir «la tuya» de la de otro; no poner el nombre;
    /// preguntar cuando no se graba.
    #[test]
    fn stopping_says_whose_recording_it_is() {
        let mut state = room();
        assert!(stop_question(&state, Locale::Es).is_none());
        state.recording = Some(recording_by("u1", "r1"));
        assert_eq!(stop_question(&state, Locale::Es).unwrap().body, text(Locale::Es, "recordings:stopConfirmMine"));
        state.recording = Some(recording_by("u2", "r1"));
        let theirs = stop_question(&state, Locale::Es).unwrap().body;
        assert!(theirs.contains("Luis"), "{theirs}");
        state.recording = Some(recording_by("u9", "r1"));
        assert!(stop_question(&state, Locale::Es).unwrap().body.contains(&text(Locale::Es, "recordings:chipUnknown")));
    }

    /// El consentimiento dice las tres cosas: qué entra y qué no, dónde queda
    /// y quién lo ve.
    ///
    /// Roturas que atrapa: quitar la frase de las cámaras (es la decisión de
    /// producto); quitar que lo ve todo el mundo.
    #[test]
    fn the_consent_says_what_goes_in_where_it_stays_and_who_sees_it() {
        for locale in [Locale::Es, Locale::En] {
            let question = consent_question(locale);
            for key in ["recordings:consentBody", "recordings:consentWhere", "recordings:consentEveryone"] {
                assert!(question.body.contains(&text(locale, key)), "falta {key}");
            }
        }
    }

    /// «Ya había empezado» con nombre, y sin él si no se sabe.
    #[test]
    fn who_beat_you_to_it_is_named_when_known() {
        let state = room();
        assert!(already_started_phrase(&state, &RecordingNote { by: "u2".into() }, Locale::Es).contains("Luis"));
        assert_eq!(already_started_phrase(&state, &RecordingNote::default(), Locale::Es), text(Locale::Es, "recordings:alreadyStartedUnknown"));
    }

    /// `call:status` se reconoce por sala.
    ///
    /// Roturas que atrapa: tomar el estado de una reunión por el del canal
    /// del que cuelga, y al revés.
    #[test]
    fn a_status_belongs_to_one_room() {
        let channel = Scope::Channel("s1".into());
        let meeting = Scope::Meeting("m7".into());
        let in_channel = CallStatus { space_id: "s1".into(), invite_id: None };
        let in_meeting = CallStatus { space_id: "s1".into(), invite_id: Some("m7".into()) };
        assert!(channel.is(&in_channel) && meeting.is(&in_meeting));
        assert!(!channel.is(&in_meeting) && !meeting.is(&in_channel));
        assert!(!Scope::Meeting("m8".into()).is(&in_meeting));
    }

    /// Roturas que atrapa: no encender el aviso con lo que escribe el backend,
    /// encenderlo sin dueño o dejarlo encendido al parar.
    #[test]
    fn the_room_metadata_lights_and_clears_the_warning() {
        let on = room_metadata_event(r#"{"recording":{"id":"rec-1","by":"u-ana","since":"2026-11-19T18:25:09Z","room":"meet-1"}}"#);
        assert_eq!(on, VoiceEvent::Recording { active: true, id: "rec-1".into(), by: "u-ana".into(), since: "2026-11-19T18:25:09Z".into() });
        for raw in ["{}", "", "not json", "null", r#"{"recording":null}"#, r#"{"recording":{"id":"rec-1"}}"#, r#"{"recording":{"by":"u-ana"}}"#] {
            assert!(matches!(room_metadata_event(raw), VoiceEvent::Recording { active: false, .. }), "with {raw:?}");
        }
    }
}
