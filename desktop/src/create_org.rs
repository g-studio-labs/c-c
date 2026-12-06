//! «Crear una organización», desde el selector de organizaciones: el
//! diálogo de `OrgSwitcher.tsx` (nombre, cancelar y crear). Al crearla el core
//! la deja delante y renueva la sesión (`Orgs::create_organization`).

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, tr};
use crate::theme::Leading as _;

const DIALOG_WIDTH: f32 = 512.;

pub struct CreateOrgClosed;

pub struct CreateOrgDialog {
    name: Entity<InputState>,
    busy: bool,
    error: Option<String>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<CreateOrgClosed> for CreateOrgDialog {}

impl Focusable for CreateOrgDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CreateOrgDialog {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Acme Inc."));
        let subscription = cx.subscribe_in(&name, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit(cx);
            }
        });
        name.update(cx, |state, cx| state.focus(window, cx));
        Self { name, busy: false, error: None, focus: cx.focus_handle(), _subscription: subscription }
    }

    fn ready(&self, cx: &App) -> bool {
        !self.busy && !self.name.read(cx).value().trim().is_empty()
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let name = self.name.read(cx).value().to_string();
        self.busy = true;
        self.error = None;
        cx.notify();
        let answer = Backend::ask(cx, move |core| async move { core.orgs().create_organization(&name).await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(_) => cx.emit(CreateOrgClosed),
                    Err(error) => this.error = Some(error_text(cx, &error, "common:misc.errCreateOrg")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for CreateOrgDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, popover, border, foreground, muted, danger) =
            (theme.background, theme.popover, theme.border, theme.foreground, theme.muted_foreground, theme.danger);
        let ready = self.ready(cx);
        let dialog = div()
            .id("create-org-dialog")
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
                    Button::new("create-org-close")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Lucide::X))
                        .tooltip(tr(cx, "common:action.close"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(CreateOrgClosed))),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().leading_lg().font_weight(FontWeight::SEMIBOLD).child(tr(cx, "common:misc.createOrg")))
                    .child(div().leading_sm().text_color(muted).child(tr(cx, "common:misc.createOrgLeadFull"))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .py_2()
                    .child(div().leading_sm().font_weight(FontWeight::MEDIUM).child(tr(cx, "common:misc.name")))
                    .child(Input::new(&self.name).id("create-org-name")),
            )
            .children(self.error.clone().map(|message| div().id("create-org-error").test_support().leading_sm().text_color(danger).child(message)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("create-org-cancel")
                            .outline()
                            .label(tr(cx, "common:misc.cancel"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(CreateOrgClosed))),
                    )
                    .child(
                        Button::new("create-org-submit")
                            .primary()
                            .loading(self.busy)
                            .disabled(!ready)
                            .label(tr(cx, if self.busy { "common:misc.creating" } else { "common:misc.create" }))
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            );
        div()
            .size_full()
            .track_focus(&self.focus)
            .occlude()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                let key = &event.keystroke.key;
                let held = event.keystroke.modifiers;
                let held = cac_core::KeysHeld { secondary: held.secondary(cx), shift: held.shift, alt: held.alt };
                if key == "escape" {
                    cx.emit(CreateOrgClosed);
                    cx.stop_propagation();
                } else if cac_core::folds_panel(key, held) || cac_core::rail_slot(key, held).is_some() {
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
