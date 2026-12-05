//! Grabar la llamada en pantalla: el botón, la pregunta de consentimiento, la
//! de parar, y la franja de «esta llamada se graba» para quien entra.
//!
//! Como `RecordingConsentDialog.tsx`, `RecordingBanner.tsx`,
//! `useRecordingNotice.ts` y el `stopConfirm` de `VoiceStage.tsx`. Qué se
//! pregunta, a quién y cuándo se avisa lo decide el core
//! (`cac_core::call_recording`); el chip REC ya lo pinta `voice.rs`.

use cac_core::{already_started_phrase, can_record, consent_question, recording_banner_shown, recording_error_phrase, started_notice, stop_question, VoiceState};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;
use crate::workspace::Workspace;

/// Lo que la grabación lleva entre pintados.
#[derive(Default)]
pub(crate) struct RecordingUi {
    /// De qué grabación ya se avisó al sistema: una vez por grabación, por id.
    /// Con un booleano la segunda pasaría en silencio.
    announced: Option<String>,
    /// Hay una pregunta abierta: no se abre otra encima.
    asking: bool,
}

impl Workspace {
    /// El aviso del sistema de una grabación que empezó, para quien no mira
    /// la sala. Con la sala abierta la franja y el chip ya lo dicen, y el
    /// mismo hecho dicho dos veces se lee como dos grabaciones: se apunta
    /// como avisada igual, para no soltarlo al minimizar.
    pub(crate) fn sync_recording(&mut self, voice: &VoiceState, stage_shown: bool, cx: &mut Context<Self>) {
        let Some(recording) = voice.recording.as_ref() else {
            return;
        };
        if self.recording_ui.announced.as_deref() == Some(recording.id.as_str()) {
            return;
        }
        self.recording_ui.announced = Some(recording.id.clone());
        if stage_shown {
            return;
        }
        if let Some((title, body)) = started_notice(voice, locale(cx)) {
            crate::notifier::show_recording_started(&recording.id, title, body, cx);
        }
    }

    /// El botón de la barra: empezar (con consentimiento, siempre) o parar
    /// (con su aviso, de quién es). Sin política, o con la grabación apagada
    /// en el servidor, no hay botón.
    pub(crate) fn render_record_button(&self, voice: &VoiceState, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !can_record(voice) {
            return None;
        }
        let recording = voice.recording.is_some();
        Some(
            crate::voice::record_button(recording, voice.recording_busy, cx)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_recording(window, cx)))
                .test_support()
                .into_any_element(),
        )
    }

    fn toggle_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let voice = Backend::core(cx).voice().state();
        if voice.recording_busy || self.recording_ui.asking {
            return;
        }
        // **Parar también pregunta**, y no por simetría: el botón vive entre
        // el de silenciarse y el de compartir pantalla, que se pulsan con
        // prisa, y cortar por error una grabación no se deshace.
        let (title, body, confirm, stopping) = match stop_question(&voice, locale(cx)) {
            Some(question) => (question.title, question.body, question.confirm, true),
            None => {
                let question = consent_question(locale(cx));
                (question.title, question.body, question.confirm, false)
            }
        };
        let cancel = tr(cx, "recordings:cancel");
        let level = if stopping { PromptLevel::Warning } else { PromptLevel::Info };
        let answer = window.prompt(level, &title, Some(&body), &[confirm.as_str(), cancel.as_str()], cx);
        self.recording_ui.asking = true;
        cx.spawn_in(window, async move |this, cx| {
            let confirmed = answer.await == Ok(0);
            let _ = this.update(cx, |this, cx| {
                this.recording_ui.asking = false;
                cx.notify();
            });
            if !confirmed {
                return;
            }
            let _ = this.update(cx, |_, cx| {
                Backend::run(cx, move |core| async move {
                    let voice = core.voice();
                    // Los fallos quedan en el estado (`recording_error`).
                    let _ = if stopping { voice.stop_recording().await } else { voice.start_recording().await };
                });
            });
        })
        .detach();
    }

    /// Encima de los mandos: la franja de aviso, y lo que contestó el
    /// servidor si no fue un sí.
    pub(crate) fn render_recording_row(&self, voice: &VoiceState, cx: &mut Context<Self>) -> Option<AnyElement> {
        let banner = recording_banner_shown(voice).then(|| self.recording_banner(cx));
        let line = match (&voice.recording_note, &voice.recording_error) {
            (Some(note), _) => Some(("voice-recording-note", already_started_phrase(voice, note, locale(cx)), false)),
            (None, Some(code)) => Some(("voice-recording-error", recording_error_phrase(code, locale(cx)), true)),
            _ => None,
        };
        let line = line.map(|(id, phrase, is_error)| self.recording_line(id, phrase, is_error, cx));
        if banner.is_none() && line.is_none() {
            return None;
        }
        Some(div().id("voice-recording").flex().flex_none().flex_col().children(banner).children(line).test_support().into_any_element())
    }

    /// «Esta llamada se está grabando», para quien acaba de entrar. **No
    /// bloquea**: el consentimiento acordado es «aviso y quedarse», no
    /// «acepta para poder hablar». Salirse está al mismo nivel que enterarse.
    fn recording_banner(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let danger = theme.danger;
        let muted = theme.muted_foreground;
        div()
            .id("voice-recording-banner")
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_2()
            .border_t_1()
            .border_color(danger.opacity(0.3))
            .bg(danger.opacity(0.1))
            .px_4()
            .py_2()
            .text_size(px(13.))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(danger).child(tr(cx, "recordings:joinedBannerTitle")))
            .child(div().text_color(muted).child(tr(cx, "recordings:joinedBannerBody")))
            .child(div().flex_1())
            .child(
                Button::new("voice-recording-leave")
                    .ghost()
                    .small()
                    .label(tr(cx, "recordings:joinedBannerLeave"))
                    .on_click(|_, _, cx| Backend::run(cx, |core| async move { core.voice().leave().await })),
            )
            .child(
                Button::new("voice-recording-ok")
                    .primary()
                    .small()
                    .label(tr(cx, "recordings:joinedBannerOk"))
                    .on_click(|_, _, cx| Backend::core(cx).voice().dismiss_recording_banner()),
            )
            .test_support()
            .into_any_element()
    }

    fn recording_line(&self, id: &'static str, phrase: String, is_error: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let color = if is_error { theme.danger } else { theme.muted_foreground };
        let border = theme.border;
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .border_t_1()
            .border_color(border)
            .px_4()
            .py_1p5()
            .leading_xs()
            .text_color(color)
            .child(div().id(SharedString::from(format!("{id}-text"))).min_w_0().flex_1().aria_label(phrase.clone()).child(phrase).test_support())
            .child(
                Button::new(SharedString::from(format!("{id}-dismiss")))
                    .ghost()
                    .xsmall()
                    .label(tr(cx, "common:last.dismiss"))
                    .on_click(move |_, _, cx| {
                        let voice = Backend::core(cx).voice();
                        if is_error {
                            voice.clear_recording_error();
                        } else {
                            voice.clear_recording_note();
                        }
                    }),
            )
            .test_support()
            .into_any_element()
    }
}
