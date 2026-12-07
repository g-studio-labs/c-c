//! «Qué te llega»: los interruptores de avisos de la persona
//! (`NotificationPrefsDialog.tsx`). Qué hay, cómo se dan la vuelta y qué
//! guarda el servidor lo dice el core (`notice_prefs`); aquí se pinta.

use cac_core::{pref_rows, NotificationPrefs, PrefKey};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

const DIALOG_WIDTH: f32 = 448.;

pub struct PrefsClosed;

pub struct PrefsDialog {
    prefs: NotificationPrefs,
    busy: bool,
    error: Option<String>,
    /// Ya se mandó el aviso de prueba: se dice qué hacer si no apareció.
    tested: bool,
    log_open: bool,
    focus: FocusHandle,
}

impl EventEmitter<PrefsClosed> for PrefsDialog {}

impl Focusable for PrefsDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PrefsDialog {
    /// Con lo último que se supo, o todo encendido mientras llegan.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let known = Backend::core(cx).notification_prefs().current();
        let answer = Backend::ask(cx, |core| async move { core.notification_prefs().load().await });
        cx.spawn(async move |this, cx| {
            let Ok(Some(loaded)) = answer.await else { return };
            this.update(cx, |this, cx| {
                if !this.busy {
                    this.prefs = loaded;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        Self { prefs: known.unwrap_or_default(), busy: false, error: None, tested: false, log_open: false, focus: cx.focus_handle() }
    }

    fn toggle(&mut self, key: PrefKey, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        // Se ve el cambio de inmediato; la respuesta del servidor, que fuerza
        // las menciones, es la que queda.
        self.prefs = key.toggled(&self.prefs);
        self.busy = true;
        self.error = None;
        cx.notify();
        let answer = Backend::ask(cx, move |core| async move { core.notification_prefs().toggle(key).await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(saved) => this.prefs = saved,
                    Err(error) => {
                        this.prefs = Backend::core(cx).notification_prefs().current().unwrap_or_default();
                        this.error = Some(error_text(cx, &error, "common:last.errSavePrefs"));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl PrefsDialog {
    /// «Probar un aviso»: el único diagnóstico cuando uno no llega. El sistema
    /// no contesta si lo enseñó, así que no se dice «enviado» sino «entregado».
    fn render_test(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("prefs-test")
                            .outline()
                            .small()
                            .icon(Icon::new(Lucide::Bell))
                            .label(tr(cx, "common:last.sendTest"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                crate::notifier::send_test(cx);
                                this.tested = true;
                                cx.notify();
                            })),
                    )
                    .child(div().leading_xs().text_color(muted).child(tr(cx, "common:last.checksDesktop"))),
            )
            .when(self.tested, |this| {
                this.child(
                    div()
                        .id("prefs-test-result")
                        .test_support()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(border)
                        .px_3()
                        .py_2()
                        .leading_xs()
                        .child(div().font_weight(FontWeight::MEDIUM).child(tr(cx, "common:last.handedToSystem")))
                        .child(div().text_color(muted).child(tr(cx, "common:last.handedToSystemBody"))),
                )
            })
    }

    /// Lo que esta sesión entregó al sistema, plegado.
    fn render_log(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
        let entries: Vec<(String, String)> = cx
            .try_global::<crate::notifier::Deliveries>()
            .map(|log| log.0.entries().map(|entry| (entry.title.clone(), entry.at.with_timezone(&chrono::Local).format("%H:%M").to_string())).collect())
            .unwrap_or_default();
        let count = entries.len();
        let open = self.log_open;
        let delivered = tr(cx, "common:last.handedToSystem");
        div()
            .id("prefs-log")
            .test_support()
            .rounded(px(4.))
            .border_1()
            .border_color(border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .child(
                        Button::new("prefs-log-toggle")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(if open { Lucide::ChevronDown } else { Lucide::ChevronRight }))
                            .label(cac_core::text_with(locale(cx), "common:last.deliveryLog", &[("count", &count.to_string())]))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.log_open = !this.log_open;
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .when(open && count > 0, |this| {
                        this.child(Button::new("prefs-log-clear").ghost().xsmall().label(tr(cx, "common:last.clearLog")).on_click(cx.listener(|_, _, _, cx| {
                            if cx.has_global::<crate::notifier::Deliveries>() {
                                cx.global_mut::<crate::notifier::Deliveries>().0.clear();
                            }
                            cx.notify();
                        })))
                    }),
            )
            .when(open, |this| {
                this.child(div().id("prefs-log-list").border_t_1().border_color(border).max_h(px(224.)).overflow_y_scroll().children(if entries.is_empty() {
                    vec![div().px_3().py_4().text_center().leading_xs().text_color(muted).child(tr(cx, "common:misc.noNotificationsYet"))]
                } else {
                    entries
                        .into_iter()
                        .map(|(title, time)| {
                            div()
                                .px_3()
                                .py_2()
                                .leading_xs()
                                .child(div().flex().gap_2().child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(title)).child(div().text_color(muted).child(time)))
                                .child(div().text_color(muted).child(delivered.clone()))
                        })
                        .collect()
                }))
            })
    }
}

impl Render for PrefsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = locale(cx);
        let theme = cx.theme();
        let (background, popover, border, foreground, muted, primary, off, danger, accent) =
            (theme.background, theme.popover, theme.border, theme.foreground, theme.muted_foreground, theme.primary, theme.muted, theme.danger, theme.accent);
        let rows = pref_rows(&self.prefs, language).into_iter().map(|row| {
            let key = row.key;
            let on = row.on;
            div()
                .id(SharedString::from(format!("prefs-{key:?}").to_lowercase()))
                .test_support()
                .cursor_pointer()
                .flex()
                .items_start()
                .gap_3()
                .rounded(px(4.))
                .px_2()
                .py_2()
                .hover(move |style| style.bg(accent))
                .aria_label(row.label.clone())
                .aria_selected(on)
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(key, cx)))
                .child(
                    div()
                        .mt(px(2.))
                        .flex()
                        .flex_none()
                        .items_center()
                        .w(px(28.))
                        .h(px(16.))
                        .p(px(2.))
                        .rounded_full()
                        .bg(if on { primary } else { off })
                        .child(div().size(px(12.)).rounded_full().bg(background).ml(px(if on { 12. } else { 0. }))),
                )
                .child(
                    div()
                        .min_w_0()
                        .child(div().leading_sm().child(row.label))
                        .child(div().leading_xs().text_color(muted).child(row.hint)),
                )
        });
        let dialog = div()
            .id("prefs-dialog")
            .test_support()
            .relative()
            .w(px(DIALOG_WIDTH))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .p_6()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(popover)
            .text_color(foreground)
            .shadow_lg()
            .child(
                div().absolute().top(px(12.)).right(px(12.)).child(
                    Button::new("prefs-close").ghost().xsmall().icon(Icon::new(Lucide::X)).tooltip(tr(cx, "common:action.close")).on_click(cx.listener(|_, _, _, cx| cx.emit(PrefsClosed))),
                ),
            )
            .child(div().leading_lg().font_weight(FontWeight::SEMIBOLD).child(tr(cx, "common:last.notifications")))
            .child(div().flex().flex_col().gap_0p5().children(rows))
            .child(
                div()
                    .id("prefs-mentions-always")
                    .test_support()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(border)
                    .px_3()
                    .py_2()
                    .leading_xs()
                    .text_color(muted)
                    .child(tr(cx, "notifications:prefs.mentionsAlways")),
            )
            .child(self.render_test(cx))
            .child(self.render_log(cx))
            .children(self.error.clone().map(|message| div().id("prefs-error").test_support().leading_sm().text_color(danger).child(message)));
        div()
            .size_full()
            .track_focus(&self.focus)
            .occlude()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(PrefsClosed);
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
