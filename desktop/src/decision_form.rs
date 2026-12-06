//! «Registrar una decisión» (`DecisionForm.tsx`): el mismo formulario desde el
//! documento, desde una tarea y desde un mensaje.
//!
//! Lo escrito es lo mismo en los tres sitios; lo que cambia es adónde va, y
//! eso lo trae `DecisionTarget`. Avisa de que no hay vuelta atrás **antes** de
//! guardar: el registro sólo crece, y saberlo mientras se escribe es lo que
//! hace que se escriba con cuidado. Si falla, lo escrito se queda y se dice por
//! qué.

use std::time::Duration;

use cac_core::{toggle_link, Conversation, DecisionDraft, LinkChoice, LinkKind};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

/// Adónde va la decisión al registrarla.
#[derive(Clone)]
pub enum DecisionTarget {
    /// Al documento abierto.
    Doc,
    /// Con el comentario que se estaba escribiendo en la tarea abierta.
    Task { comment: String, internal: bool },
    /// En la lista, con un mensaje de un canal como procedencia.
    Message { conversation: Conversation, message_id: String, list_id: String },
}

pub enum DecisionClosed {
    /// Se cerró sin registrar.
    Cancelled,
    /// Se registró.
    Saved,
}

/// La pausa antes de preguntar al buscar a qué enlazar.
const DEBOUNCE: Duration = Duration::from_millis(180);

/// El buscador de a qué se aplica la decisión (`DecisionLinkPicker.tsx`).
struct LinkSearch {
    field: Entity<InputState>,
    found: Vec<LinkChoice>,
    loading: bool,
    /// La petición vigente: lo que llega con otro número es de una anterior.
    serial: u64,
    _on_change: Subscription,
}

pub struct DecisionForm {
    target: DecisionTarget,
    title: Entity<InputState>,
    body: Entity<TextareaState>,
    tag: Entity<InputState>,
    focus: FocusHandle,
    busy: bool,
    problem: Option<String>,
    links: Vec<LinkChoice>,
    searching: Option<LinkSearch>,
}

impl EventEmitter<DecisionClosed> for DecisionForm {}

impl Focusable for DecisionForm {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DecisionForm {
    pub fn new(target: DecisionTarget, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (title_hint, tag_hint) = (tr(cx, "work:decisions.titleHint"), tr(cx, "work:decisions.tagHint"));
        let title = cx.new(|cx| InputState::new(window, cx).placeholder(title_hint));
        let tag = cx.new(|cx| InputState::new(window, cx).placeholder(tag_hint));
        let body = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8));
        title.update(cx, |title, cx| title.focus(window, cx));
        Self { target, title, body, tag, focus: cx.focus_handle(), busy: false, problem: None, links: Vec::new(), searching: None }
    }

    fn draft(&self, cx: &App) -> DecisionDraft {
        DecisionDraft { title: self.title.read(cx).value().to_string(), body: self.body.read(cx).value().to_string(), tag: self.tag.read(cx).value().to_string(), links: self.links.clone() }
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = tr(cx, "work:decisions.linkSearch");
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let on_change = cx.subscribe_in(&field, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.ask_links(cx);
            }
        });
        field.update(cx, |field, cx| field.focus(window, cx));
        self.searching = Some(LinkSearch { field, found: Vec::new(), loading: false, serial: 0, _on_change: on_change });
        self.ask_links(cx);
        cx.notify();
    }

    fn ask_links(&mut self, cx: &mut Context<Self>) {
        let Some(searching) = self.searching.as_mut() else { return };
        searching.serial += 1;
        let (serial, query) = (searching.serial, searching.field.read(cx).value().to_string());
        let locale = locale(cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let Ok(current) = this.update(cx, |this, cx| {
                let current = this.searching.as_ref().is_some_and(|searching| searching.serial == serial);
                if current {
                    this.searching.as_mut().expect("abierto").loading = true;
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
                if let Some(searching) = this.searching.as_mut().filter(|searching| searching.serial == serial) {
                    searching.loading = false;
                    searching.found = result.unwrap_or_default();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn toggle(&mut self, link: LinkChoice, cx: &mut Context<Self>) {
        toggle_link(&mut self.links, link);
        cx.notify();
    }

    fn render_links(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, accent) = (theme.border, theme.muted_foreground, theme.accent);
        let icon = |kind| Icon::new(if kind == LinkKind::Task { Lucide::SquareCheck } else { Lucide::Hash }).size_3();
        let chips = self.links.iter().enumerate().map(|(index, link)| {
            let gone = link.clone();
            div()
                .id(SharedString::from(format!("decision-link-{index}")))
                .test_support()
                .flex()
                .items_center()
                .gap_1()
                .px_1p5()
                .py_0p5()
                .rounded(px(4.))
                .border_1()
                .border_color(border)
                .leading_xs()
                .cursor_pointer()
                .aria_label(link.label.clone())
                .child(icon(link.kind))
                .child(link.label.clone())
                .child(Icon::new(Lucide::X).size_3())
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(gone.clone(), cx)))
        });
        let search = self.searching.as_ref().map(|searching| {
            let none = searching.found.is_empty() && !searching.loading;
            let rows = searching.found.iter().enumerate().map(|(index, link)| {
                let chosen = self.links.iter().any(|c| c.kind == link.kind && c.id == link.id);
                let pick = link.clone();
                div()
                    .id(SharedString::from(format!("decision-link-row-{index}")))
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
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(pick.clone(), cx)))
            });
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().leading_xs().text_color(muted).child(tr(cx, "work:decisions.linkHint")))
                .child(div().rounded(px(6.)).border_1().border_color(border).px_1().child(Input::new(&searching.field).id("decision-link-search").appearance(false)))
                .child(div().id("decision-link-results").max_h(px(140.)).overflow_y_scroll().flex().flex_col().children(rows).when(none, |this| this.child(div().id("decision-link-none").px_2().py_1().leading_xs().text_color(muted).child(tr(cx, "work:decisions.linkNone")))))
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().leading_xs().font_weight(FontWeight::MEDIUM).child(tr(cx, "work:decisions.appliesTo")))
            .child(
                div().flex().flex_wrap().items_center().gap_1().children(chips).child(
                    Button::new("decision-link")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Lucide::Link2).size_3())
                        .label(tr(cx, "work:decisions.link"))
                        .on_click(cx.listener(|this, _, window, cx| if this.searching.take().is_none() { this.open_search(window, cx) } else { cx.notify() })),
                ),
            )
            .children(search)
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        if self.busy || !draft.is_ready() {
            return;
        }
        self.busy = true;
        self.problem = None;
        let target = self.target.clone();
        let answer = Backend::ask(cx, move |core| async move {
            match target {
                DecisionTarget::Doc => core.docs().record_decision(&draft).await,
                DecisionTarget::Task { comment, internal } => core.tasks().say_and_decide(&comment, internal, &draft).await,
                DecisionTarget::Message { conversation, message_id, list_id } => core.chat().save_message_as_decision(conversation, message_id, list_id, &draft).await,
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => cx.emit(DecisionClosed::Saved),
                    Err(error) => this.problem = Some(error_text(cx, &error, "work:docs.errSave")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for DecisionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.draft(cx).is_ready();
        let _ = locale(cx);
        let theme = cx.theme();
        let (background, popover, border, foreground, muted, danger) = (theme.background, theme.popover, theme.border, theme.foreground, theme.muted_foreground, theme.danger);
        let field = crate::theme::field_background(cx);
        let label = move |text: String| div().leading_xs().font_weight(FontWeight::MEDIUM).child(text);
        let boxed = move || div().rounded(px(6.)).border_1().border_color(border).bg(field).px_1();
        let dialog = div()
            .id("decision-dialog")
            .test_support()
            .w(px(480.))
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
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(div().leading_lg().font_weight(FontWeight::SEMIBOLD).child(tr(cx, "work:decisions.record")))
                    .child(div().leading_sm().text_color(muted).child(tr(cx, "work:decisions.noUndo"))),
            )
            .child(div().flex().flex_col().gap_1().child(label(tr(cx, "work:decisions.title"))).child(boxed().child(Input::new(&self.title).id("decision-title").appearance(false))))
            .child(div().flex().flex_col().gap_1().child(label(tr(cx, "work:decisions.body"))).child(boxed().child(Textarea::new(&self.body).appearance(false))))
            .child(div().flex().flex_col().gap_1().child(label(tr(cx, "work:decisions.tag"))).child(boxed().child(Input::new(&self.tag).id("decision-tag").appearance(false))))
            .child(self.render_links(cx))
            .children(self.problem.clone().map(|problem| div().id("decision-problem").test_support().leading_xs().text_color(danger).child(problem)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap_2()
                    .children(self.busy.then(|| Spinner::new().color(muted)))
                    .child(Button::new("decision-cancel").outline().small().label(tr(cx, "work:docs.cancel")).on_click(cx.listener(|_, _, _, cx| cx.emit(DecisionClosed::Cancelled))))
                    .child(Button::new("decision-save").primary().small().label(tr(cx, "work:decisions.save")).disabled(self.busy || !ready).on_click(cx.listener(|this, _, _, cx| this.save(cx)))),
            );
        div()
            .size_full()
            .track_focus(&self.focus)
            .occlude()
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.emit(DecisionClosed::Cancelled);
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
