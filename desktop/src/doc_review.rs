//! Los tres gestos de la revisión de un documento, bajo su cabecera
//! (command-and-control-616): pedir revisión (con nota opcional), marcarlo
//! revisado y pedir cambios (con nota obligatoria).
//!
//! Los dos veredictos —firmar y pedir cambios— sólo se le ofrecen a quien
//! puede darlos (`DocHeader::can_sign`); ofrecer un botón que el servidor va
//! a rechazar es peor que no ofrecerlo. Y si aun así lo rechaza, se dice por
//! qué, debajo de los botones: un «no» mudo deja a quien pulsó sin saber si
//! salió.

use cac_core::{changes_note_is_said, DocHeader};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

/// Qué se está escribiendo, si algo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asking {
    Nothing,
    Review,
    Changes,
}

pub struct DocReview {
    asking: Asking,
    note: Entity<TextareaState>,
    busy: bool,
    /// El documento al que se refiere lo escrito: al cambiar, el formulario se
    /// cierra y se vacía, o lo del A se mandaría al B.
    target: Option<String>,
    /// El último rechazo, dicho; se quita al volver a intentarlo.
    problem: Option<String>,
    _typed: Subscription,
    _heard: Subscription,
}

impl DocReview {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let note = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8));
        // «Enviar» en «Pedir cambios» se enciende al escribir la nota.
        let typed = cx.subscribe(&note, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        // La cabecera cambia en el core (llega el documento, lo firma otro).
        // Y si ahora es otro documento, lo escrito era del anterior: se cierra (al
        // volver a abrirlo `ask` vacía la nota), aunque la cabecera del otro no se pinte (y con ella este
        // formulario) mientras llega.
        let heard = cx.observe(&Backend::snapshot(cx), |this, snapshot, cx| {
            let target = snapshot.read(cx).docs.target.as_ref().map(|target| target.id.clone());
            if target != this.target {
                this.target = target;
                this.asking = Asking::Nothing;
                this.problem = None;
            }
            cx.notify();
        });
        let target = Backend::snapshot(cx).read(cx).docs.target.as_ref().map(|target| target.id.clone());
        Self { asking: Asking::Nothing, note, busy: false, target, problem: None, _typed: typed, _heard: heard }
    }

    fn ask(&mut self, asking: Asking, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = match asking {
            Asking::Changes => tr(cx, "work:docs.requestChangesLabel"),
            _ => tr(cx, "work:docs.requestReviewLabel"),
        };
        self.note.update(cx, |note, cx| {
            note.set_value("", window, cx);
            note.set_placeholder(placeholder, window, cx);
            note.focus(window, cx);
        });
        self.asking = asking;
        self.problem = None;
        cx.notify();
    }

    fn note(&self, cx: &App) -> String {
        self.note.read(cx).value().to_string()
    }

    /// Manda el gesto. Sale bien → la cabecera ya trae lo nuevo (lo pone el
    /// core) y el formulario se cierra; sale mal → se dice por qué y lo
    /// escrito se queda.
    fn send(&mut self, what: Asking, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let note = self.note(cx);
        if what == Asking::Changes && !changes_note_is_said(&note) {
            self.problem = Some(tr(cx, "work:docs.changesNoteRequired"));
            cx.notify();
            return;
        }
        self.busy = true;
        self.problem = None;
        cx.notify();
        let done = Backend::ask(cx, move |core| async move {
            match what {
                Asking::Review => core.docs().request_review(&note).await,
                Asking::Changes => core.docs().request_changes(&note).await,
                Asking::Nothing => core.docs().mark_reviewed().await,
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = done.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => this.asking = Asking::Nothing,
                    Err(error) => this.problem = Some(error_text(cx, &error, "work:docs.errSave")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn header(cx: &App) -> Option<DocHeader> {
        let snapshot = Backend::snapshot(cx).read(cx);
        let superadmin = snapshot.session.as_ref().is_some_and(|session| session.superadmin);
        snapshot.docs.header(locale(cx), superadmin)
    }
}

impl Render for DocReview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(header) = Self::header(cx) else { return div().into_any_element() };
        if !header.can_request_review && !header.can_sign {
            return div().into_any_element();
        }
        let (busy, asking) = (self.busy, self.asking);
        let danger = cx.theme().danger;
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .when(header.can_request_review, |this| {
                this.child(
                    Button::new("doc-request-review")
                        .outline()
                        .small()
                        .label(tr(cx, "work:docs.requestReview"))
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.ask(Asking::Review, window, cx))),
                )
            })
            .when(header.can_sign, |this| {
                this.child(
                    Button::new("doc-mark-reviewed")
                        .outline()
                        .small()
                        .label(tr(cx, "work:docs.markReviewed"))
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.send(Asking::Nothing, cx))),
                )
                .child(
                    Button::new("doc-request-changes")
                        .outline()
                        .small()
                        .label(tr(cx, "work:docs.requestChanges"))
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.ask(Asking::Changes, window, cx))),
                )
            });
        let form = (asking != Asking::Nothing).then(|| {
            let (title, why) = match asking {
                Asking::Changes => (tr(cx, "work:docs.requestChangesTitle"), tr(cx, "work:docs.requestChangesWhy")),
                _ => (tr(cx, "work:docs.requestReviewTitle"), tr(cx, "work:docs.requestReviewWhy")),
            };
            // Sin nota no hay cambios pedidos: el botón no se enciende.
            let said = asking != Asking::Changes || changes_note_is_said(&self.note(cx));
            div()
                .id("doc-review-form")
                .mt_2()
                .flex()
                .flex_col()
                .gap_2()
                .max_w(px(560.))
                .child(div().leading_xs().font_weight(FontWeight::MEDIUM).child(title))
                .child(div().leading_xs().text_color(cx.theme().muted_foreground).child(why))
                .child(div().id("doc-review-note").child(Textarea::new(&self.note)).test_support())
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            Button::new("doc-review-send")
                                .primary()
                                .small()
                                .label(tr(cx, "work:docs.send"))
                                .disabled(busy || !said)
                                .on_click(cx.listener(move |this, _, _, cx| this.send(asking, cx))),
                        )
                        .child(Button::new("doc-review-cancel").ghost().small().label(tr(cx, "work:docs.cancelAction")).on_click(cx.listener(|this, _, _, cx| {
                            this.asking = Asking::Nothing;
                            this.problem = None;
                            cx.notify();
                        }))),
                )
                .test_support()
        });
        let problem = self.problem.clone().map(|said| div().id("doc-review-problem").mt_2().leading_xs().text_color(danger).aria_label(said.clone()).child(said).test_support());
        div().id("doc-review").mt_2().child(buttons).children(form).children(problem).test_support().into_any_element()
    }
}
