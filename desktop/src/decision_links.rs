//! Enlazar y desenlazar una decisión que ya está en el registro
//! (`DecisionLinks.tsx`): el selector de a qué se aplica y la pregunta antes
//! de quitar un enlace. El registro sólo crece, así que quitar pregunta y
//! enlazar no.

use std::time::Duration;

use cac_core::{toggle_link, DecisionLinkRow, LinkChoice, LinkKind};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

pub enum LinkerClosed {
    Cancelled,
    Done,
}

enum Mode {
    Add,
    Remove(DecisionLinkRow),
}

const DEBOUNCE: Duration = Duration::from_millis(180);

pub struct DecisionLinker {
    decision_id: String,
    mode: Mode,
    field: Option<Entity<InputState>>,
    found: Vec<LinkChoice>,
    chosen: Vec<LinkChoice>,
    loading: bool,
    /// La petición vigente: lo que llega con otro número es de una anterior.
    serial: u64,
    busy: bool,
    problem: Option<String>,
    focus: FocusHandle,
    _on_change: Option<Subscription>,
}

impl EventEmitter<LinkerClosed> for DecisionLinker {}

impl Focusable for DecisionLinker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DecisionLinker {
    pub fn adding(decision_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = tr(cx, "work:decisions.linkSearch");
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let on_change = cx.subscribe_in(&field, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.ask(cx);
            }
        });
        field.update(cx, |field, cx| field.focus(window, cx));
        let mut this = Self { decision_id, mode: Mode::Add, field: Some(field), found: Vec::new(), chosen: Vec::new(), loading: false, serial: 0, busy: false, problem: None, focus: cx.focus_handle(), _on_change: Some(on_change) };
        this.ask(cx);
        this
    }

    pub fn removing(decision_id: String, link: DecisionLinkRow, cx: &mut Context<Self>) -> Self {
        Self { decision_id, mode: Mode::Remove(link), field: None, found: Vec::new(), chosen: Vec::new(), loading: false, serial: 0, busy: false, problem: None, focus: cx.focus_handle(), _on_change: None }
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.field.clone() else { return };
        self.serial += 1;
        let (serial, query) = (self.serial, field.read(cx).value().to_string());
        let locale = locale(cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let Ok(current) = this.update(cx, |this, cx| {
                let current = this.serial == serial;
                if current {
                    this.loading = true;
                    cx.notify();
                }
                current
            }) else {
                return;
            };
            if !current {
                return;
            }
            let answer = cx.update(|cx| Backend::ask(cx, move |core| async move { core.decision_link_candidates(&query, locale).await }));
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                if this.serial == serial {
                    this.loading = false;
                    this.found = result.unwrap_or_default();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if matches!(self.mode, Mode::Add) && self.chosen.is_empty() {
            return;
        }
        self.busy = true;
        self.problem = None;
        let (decision_id, chosen) = (self.decision_id.clone(), self.chosen.clone());
        let removing = match &self.mode {
            Mode::Remove(link) => Some(link.id.clone()),
            Mode::Add => None,
        };
        let answer = Backend::ask(cx, move |core| async move {
            match removing {
                Some(link_id) => core.docs().unlink_decision(&decision_id, &link_id).await,
                None => core.docs().link_decision(&decision_id, &chosen).await,
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => cx.emit(LinkerClosed::Done),
                    Err(error) => this.problem = Some(error_text(cx, &error, "work:decisions.linkErr")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_picker(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (border, muted, accent) = (theme.border, theme.muted_foreground, theme.accent);
        let icon = |kind| Icon::new(if kind == LinkKind::Task { Lucide::SquareCheck } else { Lucide::Hash }).size_3();
        let none = self.found.is_empty() && !self.loading;
        let rows = self.found.iter().enumerate().map(|(index, link)| {
            let chosen = self.chosen.iter().any(|c| c.kind == link.kind && c.id == link.id);
            let pick = link.clone();
            div()
                .id(SharedString::from(format!("decision-linker-row-{index}")))
                .test_support()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .leading_xs()
                .cursor_pointer()
                .when(chosen, |this| this.bg(accent))
                .hover(move |style| style.bg(accent))
                .aria_label(link.label.clone())
                .child(div().flex_none().text_color(muted).child(icon(link.kind)))
                .child(div().min_w_0().flex_1().truncate().child(link.label.clone()))
                .when(chosen, |this| this.child(Icon::new(Lucide::Check).size_3()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    toggle_link(&mut this.chosen, pick.clone());
                    cx.notify();
                }))
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().leading_xs().text_color(muted).child(tr(cx, "work:decisions.linkHint")))
            .children(self.field.as_ref().map(|field| div().rounded(px(6.)).border_1().border_color(border).px_1().child(Input::new(field).id("decision-linker-search").appearance(false))))
            .child(div().id("decision-linker-results").max_h(px(180.)).overflow_y_scroll().flex().flex_col().children(rows).when(none, |this| this.child(div().id("decision-linker-none").px_2().py_1().leading_xs().text_color(muted).child(tr(cx, "work:decisions.linkNone")))))
    }
}

impl Render for DecisionLinker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let loc = locale(cx);
        let theme = cx.theme();
        let (background, popover, border, foreground, muted, danger) = (theme.background, theme.popover, theme.border, theme.foreground, theme.muted_foreground, theme.danger);
        let (title, body, action, ready) = match &self.mode {
            Mode::Add => (tr(cx, "work:decisions.linkTitle"), None, tr(cx, "work:decisions.linkSave"), !self.chosen.is_empty()),
            Mode::Remove(link) => {
                let body = cac_core::text_with(loc, "work:decisions.unlinkBody", &[("what", &link.label(loc))]);
                (tr(cx, "work:decisions.unlinkTitle"), Some(body), tr(cx, "work:decisions.unlink"), true)
            }
        };
        let adding = matches!(self.mode, Mode::Add);
        let dialog = div()
            .id("decision-linker")
            .test_support()
            .w(px(440.))
            .max_w_full()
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
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(div().leading_lg().font_weight(FontWeight::SEMIBOLD).child(title))
            .children(body.map(|body| div().id("decision-linker-body").test_support().aria_label(body.clone()).leading_sm().text_color(muted).child(body)))
            .when(adding, |this| this.child(self.render_picker(cx)))
            .children(self.problem.clone().map(|problem| div().id("decision-linker-problem").test_support().leading_xs().text_color(danger).child(problem)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap_2()
                    .children(self.busy.then(|| Spinner::new().color(muted)))
                    .child(Button::new("decision-linker-cancel").outline().small().label(tr(cx, "work:docs.cancel")).on_click(cx.listener(|_, _, _, cx| cx.emit(LinkerClosed::Cancelled))))
                    .child(Button::new("decision-linker-confirm").primary().small().label(action).disabled(self.busy || !ready).on_click(cx.listener(|this, _, _, cx| this.confirm(cx)))),
            );
        div()
            .size_full()
            .track_focus(&self.focus)
            .occlude()
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.emit(LinkerClosed::Cancelled);
                cx.stop_propagation();
            }))
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(background.opacity(0.7))
            .child(dialog)
    }
}
