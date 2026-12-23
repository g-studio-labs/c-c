//! La guía de una pantalla: presentación a pantalla completa y recorrido sobre
//! los controles de verdad. Sale sola la primera vez de cada persona, se reabre
//! con «Ver guía» y se quita mientras hay algo corriendo. Cada pantalla de
//! Servidores sólo pone su contenido y envuelve sus controles con `target`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, FocusTrapElement, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;

/// Una pantalla de la presentación: sus textos son claves del catálogo.
pub(crate) struct GuideScreen {
    pub icon: Lucide,
    pub title: &'static str,
    pub body: &'static str,
}

/// Un paso del recorrido: el nombre con el que se envolvió el control.
pub(crate) struct TourStep {
    pub target: &'static str,
    pub title: &'static str,
    pub body: &'static str,
}

pub(crate) type Targets = Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>;

/// Envuelve un control para que el recorrido sepa dónde está.
pub(crate) fn target(targets: &Targets, name: &'static str, child: impl IntoElement) -> Div {
    let targets = targets.clone();
    div().relative().flex().flex_col().child(child).child(
        canvas(
            move |bounds, window, _| {
                if targets.borrow_mut().insert(name, bounds) != Some(bounds) {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

const CARD_WIDTH: f32 = 352.;
const CARD_ROOM: f32 = 200.;

/// Dónde va la tarjeta: debajo del control; si no cabe, encima o al lado.
/// Devuelve la izquierda y, o bien la distancia desde arriba, o desde abajo.
pub(crate) fn card_position(target: (f32, f32, f32, f32), view: (f32, f32)) -> (f32, Option<f32>, Option<f32>) {
    let (left, top, right, bottom) = target;
    let (width, height) = view;
    let x = left.min(width - CARD_WIDTH - 8.).max(8.);
    if bottom + 12. + CARD_ROOM <= height {
        (x, Some(bottom + 12.), None)
    } else if top - 12. - CARD_ROOM >= 0. {
        (x, None, Some(height - top + 12.))
    } else if right + 12. + CARD_WIDTH + 8. <= width {
        (right + 12., None, Some(8.))
    } else if left - 12. - CARD_WIDTH >= 8. {
        (left - 12. - CARD_WIDTH, None, Some(8.))
    } else {
        (x, None, Some(8.))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Closed,
    Slides(usize),
    Tour(usize),
}

/// El componente de verdad que acompaña a la pantalla `n`, con datos de ejemplo.
pub(crate) type Example = Rc<dyn Fn(usize, &mut Window, &mut App) -> Option<AnyElement>>;

/// Ancho desde el que el texto y el ejemplo van lado a lado.
const SIDE_BY_SIDE: f32 = 800.;

pub(crate) struct PageGuide {
    id: &'static str,
    screens: &'static [GuideScreen],
    steps: &'static [TourStep],
    mode: Mode,
    /// Los pasos cuyo control estaba en pantalla al empezar el recorrido.
    present: Vec<usize>,
    pub targets: Targets,
    /// El desplazamiento de la pantalla, para traer a la vista lo señalado.
    pub scroll: ScrollHandle,
    scroll_due: bool,
    blocked: bool,
    offered: bool,
    focus: FocusHandle,
    trap: FocusHandle,
    example: Option<Example>,
}

impl PageGuide {
    pub fn new(id: &'static str, screens: &'static [GuideScreen], steps: &'static [TourStep], cx: &mut Context<Self>) -> Self {
        PageGuide { id, screens, steps, mode: Mode::Closed, present: Vec::new(), targets: Targets::default(), scroll: ScrollHandle::new(), scroll_due: false, blocked: false, offered: false, focus: cx.focus_handle(), trap: cx.focus_handle(), example: None }
    }

    pub fn with_example(mut self, example: Example) -> Self {
        self.example = Some(example);
        self
    }

    /// Lo dice la pantalla en cada pintado: si ya se puede ofrecer y si hay algo corriendo.
    pub fn sync(&mut self, ready: bool, blocked: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked != blocked {
            self.blocked = blocked;
            cx.notify();
        }
        if blocked {
            self.go(Mode::Closed, window, cx);
        } else if ready && !self.offered {
            self.offered = true;
            let platform = Backend::core(cx).platform();
            if !platform.guide_seen(self.id) {
                // Se apunta al salir, no al cerrarla: irse a media guía no la hace volver.
                platform.mark_guide_seen(self.id);
                self.go(Mode::Slides(0), window, cx);
            }
        }
    }

    fn go(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.scroll_due = matches!(mode, Mode::Tour(_));
        if mode != Mode::Closed {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn start_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let targets = self.targets.borrow();
        self.present = (0..self.steps.len()).filter(|&n| targets.get(self.steps[n].target).is_some_and(|bounds| bounds.size.height > px(0.))).collect();
        drop(targets);
        let mode = if self.present.is_empty() { Mode::Closed } else { Mode::Tour(0) };
        self.go(mode, window, cx);
    }

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Slides(n) if n + 1 < self.screens.len() => self.go(Mode::Slides(n + 1), window, cx),
            Mode::Slides(_) => self.start_tour(window, cx),
            Mode::Tour(n) if n + 1 < self.present.len() => self.go(Mode::Tour(n + 1), window, cx),
            _ => self.go(Mode::Closed, window, cx),
        }
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Slides(n) if n > 0 => self.go(Mode::Slides(n - 1), window, cx),
            Mode::Tour(n) if n > 0 => self.go(Mode::Tour(n - 1), window, cx),
            _ => {}
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => self.go(Mode::Closed, window, cx),
            // Con el foco en un botón de la guía, Intro es de ese botón.
            "enter" if !self.focus.is_focused(window) => {}
            "right" | "enter" => self.next(window, cx),
            "left" => self.back(window, cx),
            _ => {}
        }
        // Ninguna tecla llega a lo de debajo.
        cx.stop_propagation();
    }

    fn counter(&self, current: usize, total: usize, cx: &App) -> impl IntoElement {
        let text = cac_core::text_with(locale(cx), "common:guide.step", &[("current", &current.to_string()), ("total", &total.to_string())]);
        div().id("guide-step").aria_label(text.clone()).text_xs().text_color(cx.theme().muted_foreground).child(text).test_support()
    }

    fn footer(&self, first: bool, next: &'static str, close: Option<Button>, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .gap_2()
            .map(|row| if close.is_some() { row.justify_end() } else { row.justify_between() })
            .children(close)
            .child(Button::new("guide-back").outline().small().label(tr(cx, "common:guide.back")).disabled(first).on_click(cx.listener(|this, _, window, cx| this.back(window, cx))))
            .child(Button::new("guide-next").primary().small().label(tr(cx, next)).on_click(cx.listener(|this, _, window, cx| this.next(window, cx))))
    }

    /// Tab es una acción de gpui, no una tecla: sólo la trampa de foco la
    /// retiene. Va por fuera porque cambia el id de lo que envuelve.
    fn trap(&self, id: &'static str, content: impl IntoElement, size: Size<Pixels>) -> impl IntoElement {
        div().w(size.width).h(size.height).child(content).focus_trap(id, &self.trap)
    }

    fn slides(&self, n: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(screen) = self.screens.get(n) else { return div().into_any_element() };
        let theme = cx.theme().clone();
        let size = window.viewport_size();
        let title = tr(cx, screen.title);
        let next = if n + 1 < self.screens.len() { "common:guide.next" } else { "common:guide.show" };
        let body = tr(cx, screen.body);
        let icon = screen.icon;
        let example = self.example.clone().and_then(|build| build(n, window, cx));
        let wide = example.is_some() && f32::from(size.width) >= SIDE_BY_SIDE;
        let text = div()
            .max_w(px(520.))
            .flex()
            .flex_col()
            .gap_4()
            .map(|column| if wide { column.flex_1().min_w_0().items_start() } else { column.items_center().text_center() })
            .child(div().p_4().rounded_full().bg(theme.muted).child(Icon::new(icon).size_8()))
            .child(div().text_size(rems(1.5)).line_height(rems(1.9)).font_weight(FontWeight::SEMIBOLD).child(title.clone()))
            .child(div().text_color(theme.muted_foreground).flex().flex_col().gap_1().children(body.split('\n').map(|line| div().child(line.to_string())).collect::<Vec<_>>()));
        let example = example.map(|example| {
            let label = tr(cx, "common:guide.example");
            div()
                .id("guide-example")
                .aria_label(label.clone())
                .w_full()
                .max_w(px(520.))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(px(12.))
                .border_1()
                .border_dashed()
                .border_color(theme.border)
                .child(div().text_xs().font_weight(FontWeight::MEDIUM).text_color(theme.muted_foreground).child(label))
                .child(example)
                .test_support()
        });
        div()
            .id("guide-slides")
            .aria_label(title.clone())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .w(size.width)
            .h(size.height)
            .occlude()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .p_4()
                    .child(self.counter(n + 1, self.screens.len(), cx))
                    .child(Button::new("guide-skip").ghost().small().label(tr(cx, "common:guide.skip")).on_click(cx.listener(|this, _, window, cx| this.go(Mode::Closed, window, cx)))),
            )
            .child(
                div()
                    .id("guide-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1040.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_8()
                            .when(!wide, |pair| pair.flex_col())
                            .child(text)
                            .children(example.map(|example| div().flex().justify_center().when(wide, |side| side.flex_1().min_w_0()).when(!wide, |side| side.w_full()).child(example))),
                    ),
            )
            .child(self.footer(n == 0, next, None, cx).p_4().border_t_1().border_color(theme.border).bg(theme.muted.opacity(0.5)))
            .test_support()
            .map(|slides| self.trap("guide-trap", slides, size))
            .into_any_element()
    }

    fn tour(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(step) = self.present.get(n).map(|&at| &self.steps[at]) else { return div().into_any_element() };
        let Some(bounds) = self.targets.borrow().get(step.target).copied() else { return div().into_any_element() };
        let view = self.scroll.bounds();
        if self.scroll_due && view.size.height > px(0.) {
            self.scroll_due = false;
            if bounds.top() < view.top() || bounds.bottom() > view.bottom() {
                let offset = self.scroll.offset();
                self.scroll.set_offset(point(offset.x, (offset.y - (bounds.top() - view.top() - px(12.))).min(px(0.))));
                window.request_animation_frame();
            }
        }
        let theme = cx.theme().clone();
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let (left, top) = (f32::from(bounds.left()) - 4., f32::from(bounds.top()) - 4.);
        let (right, bottom) = (f32::from(bounds.right()) + 4., f32::from(bounds.bottom()) + 4.);
        // Cuatro paños alrededor del hueco: lo señalado queda sin velo.
        let shade = |x: f32, y: f32, w: f32, h: f32| div().absolute().left(px(x)).top(px(y)).w(px(w.max(0.))).h(px(h.max(0.))).bg(gpui_kit::black().opacity(0.45));
        let (card_left, card_top, card_bottom) = card_position((left, top, right, bottom), (width, height));
        let next = if n + 1 < self.present.len() { "common:guide.next" } else { "common:guide.done" };
        let title = tr(cx, step.title);
        let card = div()
            .id("guide-card")
            .aria_label(title.clone())
            .absolute()
            .left(px(card_left))
            .when_some(card_top, |card, y| card.top(px(y)))
            .when_some(card_bottom, |card, y| card.bottom(px(y)))
            .w(px(CARD_WIDTH))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(14.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .shadow_2xl()
            .child(self.counter(n + 1, self.present.len(), cx))
            .child(div().font_weight(FontWeight::MEDIUM).child(title))
            .child(div().leading_sm().text_color(theme.muted_foreground).child(tr(cx, step.body)))
            .child({
                let close = Button::new("guide-skip").ghost().small().label(tr(cx, "common:guide.close")).on_click(cx.listener(|this, _, window, cx| this.go(Mode::Closed, window, cx)));
                self.footer(n == 0, next, Some(close), cx)
            })
            .test_support();
        // Todo el velo tapa los clics: desde el recorrido no se corre ni se confirma nada.
        div()
            .id("guide-tour")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .relative()
            .w(size.width)
            .h(size.height)
            .occlude()
            .text_color(theme.foreground)
            .child(shade(0., 0., width, top))
            .child(shade(0., bottom, width, height - bottom))
            .child(shade(0., top, left, bottom - top))
            .child(shade(right, top, width - right, bottom - top))
            .child(div().absolute().left(px(left)).top(px(top)).w(px(right - left)).h(px(bottom - top)).rounded(px(10.)).border_2().border_color(theme.ring))
            .child(card)
            .test_support()
            .map(|tour| self.trap("tour-trap", tour, size))
            .into_any_element()
    }
}

impl Render for PageGuide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let overlay = match self.mode {
            Mode::Closed => None,
            Mode::Slides(n) => Some(self.slides(n, window, cx)),
            Mode::Tour(n) => Some(self.tour(n, window, cx)),
        };
        let muted = cx.theme().muted_foreground;
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .when(self.blocked, |row| row.child(div().id("guide-blocked").text_xs().text_color(muted).child(tr(cx, "common:guide.blocked")).test_support()))
            .child(
                Button::new("guide-open")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::CircleQuestionMark))
                    .label(tr(cx, "common:guide.open"))
                    .disabled(self.blocked)
                    .on_click(cx.listener(|this, _, window, cx| this.go(Mode::Slides(0), window, cx))),
            )
            .children(overlay.map(|overlay| deferred(anchored().position(Point::default()).child(overlay)).with_priority(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::card_position;

    #[test]
    fn the_card_stays_in_the_window_and_off_a_tall_control() {
        let view = (1280., 800.);
        assert_eq!(card_position((1200., 10., 1270., 60.), view), (920., Some(72.), None));
        assert_eq!(card_position((16., 700., 400., 780.), view), (16., None, Some(112.)));
        assert_eq!(card_position((16., 20., 430., 790.), view), (442., None, Some(8.)));
        assert_eq!(card_position((850., 20., 1260., 790.), view), (486., None, Some(8.)));
    }
}
