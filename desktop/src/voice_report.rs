//! «Reportar un problema de audio»: lo que se va a mandar, antes de mandarlo.
//!
//! Como `VoiceReportDialog.tsx`. Crea una tarjeta en un tablero compartido y
//! manda el nombre de tu micrófono y el diario de tu máquina, así que se
//! pregunta y se enseña. No pide rellenar nada: la nota es opcional. Y el
//! veredicto sale al abrir, de modo que quien lee «estabas silenciado» lo
//! arregla y cierra sin mandar nada. Qué va en la tarjeta lo arma el core
//! (`cac_core::voice_report`).

use cac_core::AudioDraft;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::tr;
use crate::theme::Leading as _;
use crate::workspace::Workspace;

const DIALOG_WIDTH: f32 = 512.;
/// Cuántas líneas del diario se leen del fichero: el core se queda con las
/// últimas ochenta, pero leer de más cuesta poco y evita cortar a medias.
const DIARY_READ: usize = 200;

/// Cómo terminó: quien lo abrió lo dice junto a la cuenta.
pub enum ReportClosed {
    Filed,
    Failed,
    Cancelled,
}

pub struct ReportDialog {
    draft: AudioDraft,
    note: Entity<InputState>,
    show_all: bool,
    busy: bool,
    focus: FocusHandle,
}

impl EventEmitter<ReportClosed> for ReportDialog {}

impl Focusable for ReportDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Lo último del diario de la app, ya sin secretos (`file_log::scrub`).
fn diary(cx: &App) -> Vec<String> {
    let Some(folder) = cx.try_global::<crate::file_log::LogsFolder>() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(folder.0.join(crate::file_log::LOG_NAME)) else {
        return Vec::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(DIARY_READ)..].iter().map(|line| line.to_string()).collect()
}

fn system() -> String {
    format!("cac-desktop {} · {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS)
}

impl ReportDialog {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = tr(cx, "common:voice.reportNotePlaceholder");
        let note = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        // Se pregunta al motor al abrir, no al pulsar mandar: el veredicto es
        // la mitad del valor de esta pantalla.
        let draft = Backend::core(cx).voice().audio_draft("", &system(), &diary(cx));
        Self { draft, note, show_all: false, busy: false, focus: cx.focus_handle() }
    }

    /// Se vuelve a recoger con la nota puesta: un segundo sitio donde armar
    /// la tarjeta sería otro donde su formato podría divergir.
    fn current(&self, cx: &App) -> AudioDraft {
        Backend::core(cx).voice().audio_draft(&self.note.read(cx).value(), &system(), &diary(cx))
    }

    fn toggle_all(&mut self, cx: &mut Context<Self>) {
        self.show_all = !self.show_all;
        if self.show_all {
            self.draft = self.current(cx);
        }
        cx.notify();
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let draft = self.current(cx);
        let answer = Backend::ask(cx, move |core| async move { core.voice().file_audio_report(&draft).await });
        cx.spawn(async move |this, cx| {
            let result = answer.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                cx.emit(if matches!(result, Ok(Ok(()))) { ReportClosed::Filed } else { ReportClosed::Failed });
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for ReportDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, popover, border, foreground, muted) = (theme.background, theme.popover, theme.border, theme.foreground, theme.muted_foreground);
        let verdict = self.draft.verdict.replace("**", "");
        let dialog = div()
            .id("voice-report")
            .test_support()
            .relative()
            .w(px(DIALOG_WIDTH))
            .max_w_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(popover)
            .text_color(foreground)
            .shadow_lg()
            .child(
                div().absolute().top(px(12.)).right(px(12.)).child(
                    Button::new("voice-report-close")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Lucide::X))
                        .tooltip(tr(cx, "common:action.close"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ReportClosed::Cancelled))),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().leading_lg().font_weight(FontWeight::SEMIBOLD).child(tr(cx, "common:voice.reportTitle")))
                    .child(div().leading_sm().text_color(muted).child(tr(cx, "common:voice.reportPrivacy"))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().leading_xs().text_color(muted).child(tr(cx, "common:voice.reportWhatWeSee")))
                    // El veredicto sin markdown: lleva asteriscos porque en la
                    // tarjeta va en negrita, y aquí importa que se lea.
                    .child(div().id("voice-report-verdict").rounded(px(6.)).border_1().border_color(border).p_2p5().leading_sm().aria_label(verdict.clone()).child(verdict).test_support()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().leading_xs().text_color(muted).child(tr(cx, "common:voice.reportNote")))
                    .child(Input::new(&self.note).id("voice-report-note")),
            )
            .child(
                div()
                    .id("voice-report-see-all")
                    .leading_xs()
                    .text_color(muted)
                    .underline()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_all(cx)))
                    .child(tr(cx, "common:voice.reportWhatIsSent"))
                    .test_support(),
            )
            .children(self.show_all.then(|| {
                div()
                    .id("voice-report-body")
                    .max_h(px(224.))
                    .overflow_y_scroll()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(border)
                    .p_2()
                    .text_size(px(11.))
                    .child(self.draft.body.clone())
                    .test_support()
            }))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("voice-report-cancel").outline().small().label(tr(cx, "common:voice.reportCancel")).on_click(cx.listener(|_, _, _, cx| cx.emit(ReportClosed::Cancelled))))
                    .child(
                        Button::new("voice-report-send")
                            .primary()
                            .small()
                            .loading(self.busy)
                            .disabled(self.busy)
                            .label(tr(cx, "common:voice.reportSend"))
                            .on_click(cx.listener(|this, _, _, cx| this.send(cx))),
                    ),
            );
        div()
            .size_full()
            .track_focus(&self.focus)
            .occlude()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(ReportClosed::Cancelled);
                    cx.stop_propagation();
                }
            }))
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(background.opacity(0.7))
            .child(dialog)
    }
}

impl Workspace {
    /// El botón de la barra: sólo dentro de una llamada.
    pub(crate) fn render_report_button(&self, cx: &mut Context<Self>) -> AnyElement {
        crate::voice::round_button("voice-report", Lucide::LifeBuoy, tr(cx, "common:voice.reportAudio"), false, cx)
            .on_click(cx.listener(|this, _, window, cx| this.open_audio_report(window, cx)))
            .test_support()
            .into_any_element()
    }

    fn open_audio_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.audio_report.is_some() {
            return;
        }
        let dialog = cx.new(|cx| ReportDialog::new(window, cx));
        let closed = cx.subscribe_in(&dialog, window, |this, _, closed: &ReportClosed, window, cx| {
            this.audio_report = None;
            window.focus(&this.focus_anchor, cx);
            match closed {
                ReportClosed::Filed => this.say(crate::account::AccountNotice { key: "common:voice.reportFiled", fades: true, line: None }, cx),
                ReportClosed::Failed => this.say(crate::account::AccountNotice { key: "common:voice.reportFailed", fades: true, line: None }, cx),
                ReportClosed::Cancelled => {}
            }
            cx.notify();
        });
        self.audio_report = Some((dialog, closed));
        cx.notify();
    }
}
