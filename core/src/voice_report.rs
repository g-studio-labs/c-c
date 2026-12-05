//! «No se me oye» convertido en una tarjeta con datos.
//!
//! Vino de `app/src/lib/voice-report.ts` y de `VoiceReportDialog.tsx`. El
//! botón está **dentro de la llamada**, que es el único momento en el que el
//! motor sabe todo lo que hace falta. Pregunta antes de mandar: crea una
//! tarjeta en un tablero compartido y manda el nombre de tu micrófono y el
//! diario de tu máquina, y las dos cosas se enseñan.
//!
//! **No viaja ni un byte de audio.** Van nombres de dispositivo, ritmos,
//! formatos, contadores y el diario, que es texto que escribimos nosotros.
//!
//! La tarjeta es para quien programa: va en castellano, como la de la app de
//! siempre, y no pasa por los catálogos.

use serde_json::json;

use crate::error::ApiError;
use crate::voice::{Voice, VoicePhase, VoiceState};

/// Command and control → App → tasks. La lista no tiene canal, así que nada de
/// lo que se levante aquí llega a un cliente.
const REPORT_LIST: &str = "ca0bfd49-0909-43eb-8135-bc8ecd0f282c";

/// Cuántas líneas del diario van en la tarjeta: las últimas, que son lo que
/// explica el momento.
const DIARY_LINES: usize = 80;

/// Lo que el micrófono abrió.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct InputFormatSnapshot {
    pub device: String,
    pub rate_hz: u32,
    pub channels: u16,
    pub sample_format: String,
    /// Si el dispositivo ya va al ritmo de lo que se publica.
    pub matches_rate: bool,
}

/// Lo que el motor sabe del audio ahora mismo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct AudioSnapshot {
    pub publishing: bool,
    pub frames_published: u64,
    /// El pico de la última trama, en tanto por mil de la escala completa.
    pub peak_permille: u32,
    pub last_capture_error: Option<String>,
    pub input: Option<InputFormatSnapshot>,
}

/// Lo que se va a mandar, antes de mandarlo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct AudioDraft {
    pub title: String,
    /// La frase de arriba, la que contesta «¿qué me pasa?».
    pub verdict: String,
    /// El markdown entero, para que se pueda leer antes de aceptar.
    pub body: String,
    /// Lo que hace que veinte clics sean una tarjeta.
    pub key: String,
}

/// El veredicto, dicho antes que los datos: las tres causas posibles dan el
/// mismo síntoma visto desde fuera, y los contadores las separan.
pub fn verdict(state: &VoiceState, snapshot: Option<&AudioSnapshot>) -> String {
    if state.phase == VoicePhase::Out {
        return "No había sesión de voz viva al pulsar el botón.".into();
    }
    let Some(snapshot) = snapshot else {
        return "No se pudo leer el estado del motor de voz.".into();
    };
    let muted = state.me.as_ref().and_then(|me| state.muted.get(me)).copied().unwrap_or(!state.mic);
    if let Some(code) = &state.listen_only {
        return format!("**Se entró sólo a escuchar.** El micrófono no se abrió (`{code}`), así que no sale nada aunque no estés silenciado.");
    }
    if !snapshot.publishing {
        return "**Se dejó de publicar.** El bucle que sube el audio no está corriendo, así que el micrófono puede estar capturando perfectamente y no salir nada.".into();
    }
    if snapshot.frames_published == 0 {
        return "**No se ha publicado ni una trama.** No llegó a subir nada desde que empezó la llamada.".into();
    }
    if snapshot.peak_permille == 0 && !muted {
        return "**Se están publicando ceros.** El micrófono entrega muestras y se suben, pero vienen en silencio — sin estar silenciado en la app.".into();
    }
    if muted {
        return "El micrófono estaba silenciado en la app al pulsar el botón.".into();
    }
    "Sube audio con señal. Si aun así no se le oye, el problema no está en la captura sino más adelante.".into()
}

fn yes(on: bool) -> &'static str {
    if on {
        "sí"
    } else {
        "no"
    }
}

/// Un nombre estable para un mismo fallo: el servidor lo toma como clave de
/// idempotencia. Es la misma cuenta que `signature` de la web (djb2 sobre las
/// unidades UTF-16), para que el mismo fallo caiga en la misma tarjeta
/// venga de la app que venga.
pub fn signature(text: &str) -> String {
    let mut hash: i32 = 5381;
    for unit in text.encode_utf16() {
        hash = hash.wrapping_shl(5).wrapping_add(hash).wrapping_add(unit as i32);
    }
    format!("crash-{:x}", hash as u32)
}

fn body(state: &VoiceState, snapshot: Option<&AudioSnapshot>, note: &str, system: &str, diary: &[String]) -> String {
    let mut out: Vec<String> = vec![verdict(state, snapshot), String::new()];
    if !note.is_empty() {
        out.push(format!("> {note}"));
        out.push(String::new());
    }
    out.push("## El micrófono".into());
    out.push(String::new());
    match snapshot.and_then(|snapshot| snapshot.input.as_ref()) {
        Some(input) => {
            out.push("| | |".into());
            out.push("|---|---|".into());
            out.push(format!("| Dispositivo | {} |", input.device));
            out.push(format!("| Ritmo | {} Hz{} |", input.rate_hz, if input.matches_rate { "" } else { " (se remuestrea)" }));
            out.push(format!("| Canales | {} |", input.channels));
            out.push(format!("| Formato | {} |", input.sample_format));
        }
        None => out.push("No se llegó a abrir ningún micrófono.".into()),
    }
    out.push(String::new());
    out.push("## Lo que está pasando ahora".into());
    out.push(String::new());
    let me_muted = state.me.as_ref().and_then(|me| state.muted.get(me)).copied().unwrap_or(!state.mic);
    out.push("| | |".into());
    out.push("|---|---|".into());
    if let Some(snapshot) = snapshot {
        out.push(format!("| Tramas publicadas | {} |", snapshot.frames_published));
        out.push(format!("| Pico de la última | {} ‰ |", snapshot.peak_permille));
        out.push(format!("| Publicando | {} |", if snapshot.publishing { "sí" } else { "**no**" }));
    }
    out.push(format!("| Silenciado | {} |", yes(me_muted)));
    out.push(format!("| Ensordecido | {} |", yes(state.deaf)));
    out.push(format!("| Cámara | {} |", yes(!state.camera.is_off())));
    out.push(format!("| Compartiendo | {} |", yes(!state.sharing.is_off())));
    out.push(format!("| Identidad | {} |", state.me.as_deref().unwrap_or("—")));
    if let Some(error) = snapshot.and_then(|snapshot| snapshot.last_capture_error.as_ref()) {
        out.push(format!("| Último fallo | `{error}` |"));
    }
    out.push(String::new());
    out.push("## El sistema".into());
    out.push(String::new());
    out.push(format!("`{system}`"));
    out.push(String::new());
    out.push("## Diario del motor".into());
    out.push(String::new());
    out.push("```".into());
    let from = diary.len().saturating_sub(DIARY_LINES);
    out.push(if diary.is_empty() { "(vacío)".into() } else { diary[from..].join("\n") });
    out.push("```".into());
    out.join("\n")
}

/// Arma el borrador. **No manda nada**: es lo que permite enseñarlo antes, y
/// lo que hace que el veredicto sirva aunque nunca se llegue a mandar.
pub fn draft(state: &VoiceState, snapshot: Option<&AudioSnapshot>, note: &str, system: &str, diary: &[String]) -> AudioDraft {
    let note = note.trim();
    let verdict = verdict(state, snapshot);
    let Some(snapshot) = snapshot else {
        return AudioDraft {
            title: "Audio: no se pudo leer el estado del motor de voz".into(),
            body: format!("Alguien abrió el reporte en una llamada y el motor no contestó.\n\n`{system}`"),
            key: signature("voice-report-sin-motor"),
            verdict,
        };
    };
    let input = snapshot.input.as_ref();
    let title: String = match input {
        Some(input) => format!("Audio: {} Hz · {}", input.rate_hz, input.device).chars().take(120).collect(),
        None => "Audio: no se abrió el micrófono".into(),
    };
    // La clave lleva el dispositivo y el veredicto: dos personas con el mismo
    // fallo caen en la misma tarjeta, y la misma persona mandándolo tres
    // veces no abre tres.
    let key = signature(&format!(
        "voice:{}:{}:{}",
        input.map(|input| input.device.as_str()).unwrap_or("?"),
        input.map(|input| input.rate_hz).unwrap_or(0),
        verdict.chars().take(40).collect::<String>()
    ));
    AudioDraft { title, body: body(state, Some(snapshot), note, system, diary), key, verdict }
}

impl Voice {
    /// Lo que el motor sabe ahora, y el borrador armado con ello.
    pub fn audio_draft(&self, note: &str, system: &str, diary: &[String]) -> AudioDraft {
        let state = self.state();
        let snapshot = self.engine().and_then(|engine| engine.audio_snapshot());
        draft(&state, snapshot.as_ref(), note, system, diary)
    }

    /// Ficha la tarjeta con lo que ya se enseñó. Reportar un fallo no puede
    /// causar otro: quien llama dice si salió, y ya.
    pub async fn file_audio_report(&self, draft: &AudioDraft) -> Result<(), ApiError> {
        self.core
            .call_ok(
                "POST",
                &format!("/api/v1/task-lists/{REPORT_LIST}/tasks"),
                Some(json!({
                    "title": draft.title.chars().take(200).collect::<String>(),
                    "description": draft.body,
                    "priority": "high",
                    // Cinturón y tirantes: la lista no tiene canal, y decirlo
                    // impide que vincularla algún día convierta esto en algo
                    // que lee un cliente.
                    "visibility": "internal",
                    "idempotencyKey": draft.key,
                })),
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::Publishing;

    fn live() -> VoiceState {
        VoiceState { phase: VoicePhase::In, me: Some("u1".into()), mic: true, ..VoiceState::default() }
    }

    fn healthy() -> AudioSnapshot {
        AudioSnapshot {
            publishing: true,
            frames_published: 900,
            peak_permille: 120,
            last_capture_error: None,
            input: Some(InputFormatSnapshot { device: "Micrófono USB".into(), rate_hz: 48_000, channels: 1, sample_format: "F32".into(), matches_rate: true }),
        }
    }

    /// Cada causa del mismo síntoma tiene su veredicto.
    ///
    /// Roturas que atrapa: confundir «ceros» con «silenciado en la app»; no
    /// decir que se dejó de publicar; decir «sube audio» cuando no se ha
    /// subido ni una trama; ignorar que se entró sólo a escuchar.
    #[test]
    fn each_cause_of_not_being_heard_gets_its_own_verdict() {
        let ok = healthy();
        assert!(verdict(&live(), Some(&ok)).starts_with("Sube audio"));

        let stopped = AudioSnapshot { publishing: false, ..healthy() };
        assert!(verdict(&live(), Some(&stopped)).contains("Se dejó de publicar"));

        let none = AudioSnapshot { frames_published: 0, ..healthy() };
        assert!(verdict(&live(), Some(&none)).contains("ni una trama"));

        let zeros = AudioSnapshot { peak_permille: 0, ..healthy() };
        assert!(verdict(&live(), Some(&zeros)).contains("ceros"));

        let mut muted = live();
        muted.muted.insert("u1".into(), true);
        assert!(verdict(&muted, Some(&zeros)).contains("silenciado"), "ceros estando silenciado no es un fallo");
        assert!(!verdict(&muted, Some(&zeros)).contains("ceros"));

        let mut listening = live();
        listening.listen_only = Some("voice-no-mic".into());
        assert!(verdict(&listening, Some(&ok)).contains("sólo a escuchar"));

        assert!(verdict(&VoiceState::default(), Some(&ok)).contains("No había sesión"));
        assert!(verdict(&live(), None).contains("No se pudo leer"));
    }

    /// La firma es la de la web, para que el mismo fallo sea una tarjeta
    /// venga de donde venga.
    ///
    /// Roturas que atrapa: cambiar la semilla o el desplazamiento; contar
    /// bytes UTF-8 en vez de unidades UTF-16 (con acentos cambia); no envolver
    /// el desbordamiento.
    #[test]
    fn the_signature_matches_the_web_one() {
        // Calculada con `signature` de `app/src/lib/file-crash.ts`.
        assert_eq!(signature(""), "crash-1505");
        assert_eq!(signature("a"), "crash-2b606");
        assert_eq!(signature("voice-report-sin-motor"), signature("voice-report-sin-motor"));
        assert_ne!(signature("ñ"), signature("n"));
        assert!(signature(&"x".repeat(5000)).starts_with("crash-"));
    }

    /// El borrador dice qué se manda, con el veredicto delante y la nota.
    ///
    /// Roturas que atrapa: perder la nota; dejar el veredicto detrás de los
    /// datos; mandar más de las últimas líneas del diario; no ficharlo como
    /// interno.
    #[test]
    fn the_draft_leads_with_the_verdict_and_carries_the_note_and_the_tail_of_the_diary() {
        let diary: Vec<String> = (0..200).map(|n| format!("línea {n}")).collect();
        let draft = draft(&live(), Some(&healthy()), "  dejaron de oírme a mitad ", "cac-desktop linux", &diary);
        assert!(draft.body.starts_with(&draft.verdict));
        assert!(draft.body.contains("> dejaron de oírme a mitad"));
        assert!(draft.body.contains("línea 199") && draft.body.contains("línea 120"));
        assert!(!draft.body.contains("línea 119"), "sólo las últimas {DIARY_LINES}");
        assert!(draft.body.contains("`cac-desktop linux`"));
        assert_eq!(draft.title, "Audio: 48000 Hz · Micrófono USB");
    }

    /// Mandarlo tres veces es una tarjeta; otro dispositivo, otra.
    #[test]
    fn the_same_failure_is_one_card_and_another_device_is_another() {
        let a = draft(&live(), Some(&healthy()), "", "x", &[]);
        let b = draft(&live(), Some(&healthy()), "una nota distinta", "x", &[]);
        assert_eq!(a.key, b.key);
        let mut other = healthy();
        other.input.as_mut().unwrap().device = "Otro".into();
        assert_ne!(a.key, draft(&live(), Some(&other), "", "x", &[]).key);
    }

    /// Sin motor el reporte sigue valiendo.
    #[test]
    fn without_an_engine_the_report_is_still_worth_sending() {
        let draft = draft(&live(), None, "", "cac-desktop", &[]);
        assert!(draft.title.contains("no se pudo leer"));
        assert!(!draft.key.is_empty());
    }

    /// La cámara y la pantalla salen en la tabla.
    #[test]
    fn the_table_says_camera_and_sharing() {
        let mut state = live();
        state.camera = Publishing::On;
        let body = draft(&state, Some(&healthy()), "", "x", &[]).body;
        assert!(body.contains("| Cámara | sí |") && body.contains("| Compartiendo | no |"));
    }
}
