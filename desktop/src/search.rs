//! El buscador de la barra de arriba (`CommandPalette.tsx`), con ⌘K o Ctrl+K.
//!
//! Qué se pregunta, qué grupos salen y cómo se parte un fragmento resaltado
//! lo decide el core (`cac_core::search`); aquí se escribe, se mueve el
//! resaltado y se pinta. Cada respuesta lleva el número de la petición que la
//! pidió: escribiendo rápido, una respuesta lenta de antes no pisa a una de
//! después.

use std::time::Duration;

use cac_core::{search_ready, search_sections, SearchKind, SearchResults, SearchRow, SearchSection};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Enter, Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;

/// La pausa antes de preguntar, para no pedir una búsqueda por letra.
const DEBOUNCE: Duration = Duration::from_millis(180);
const WIDTH: f32 = 576.;

pub struct PaletteClosed;

/// Lo que se puede hacer desde aquí, en vez de buscar: con la caja vacía
/// (`CommandPalette.tsx`, `ACCIONES`). Cada una entrega a la pantalla que ya
/// sabe hacerlo; no se crea nada en la paleta.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaletteAction {
    NewTask,
    NewSpace,
}

pub const PALETTE_ACTIONS: [(PaletteAction, &str, Lucide); 2] = [
    (PaletteAction::NewTask, "common:palette.newTask", Lucide::Plus),
    (PaletteAction::NewSpace, "common:palette.newSpace", Lucide::Boxes),
];

/// Cuántas filas se mueven con las flechas: las acciones con la caja sin
/// preguntar, los aciertos si no.
pub fn selectable_rows(ready: bool, hits: usize) -> usize {
    if ready {
        hits
    } else {
        PALETTE_ACTIONS.len()
    }
}

pub struct PaletteChose(pub PaletteAction);
impl EventEmitter<PaletteChose> for SearchPalette {}

pub struct SearchPalette {
    field: Entity<InputState>,
    focus: FocusHandle,
    results: SearchResults,
    loading: bool,
    /// La petición vigente: lo que llega con otro número es de una anterior.
    serial: u64,
    highlight: usize,
    scroll: ScrollHandle,
    _on_change: Subscription,
}

impl EventEmitter<PaletteClosed> for SearchPalette {}

impl Focusable for SearchPalette {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn icon_of(kind: SearchKind) -> Lucide {
    match kind {
        SearchKind::Tasks => Lucide::SquareKanban,
        SearchKind::Docs => Lucide::FileText,
        SearchKind::Channels => Lucide::Hash,
        SearchKind::Dms => Lucide::MessageSquare,
        SearchKind::Notes => Lucide::NotebookPen,
        SearchKind::People => Lucide::UserRound,
    }
}

impl SearchPalette {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = tr(cx, "common:palette.searchPlaceholder");
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let on_change = cx.subscribe_in(&field, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.ask(cx);
            }
        });
        Self { field, focus: cx.focus_handle(), results: SearchResults::default(), loading: false, serial: 0, highlight: 0, scroll: ScrollHandle::new(), _on_change: on_change }
    }

    /// Se abre vacío y con el cursor en la caja.
    pub fn opened(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            field.set_value("", window, cx);
            field.focus(window, cx);
        });
        self.results = SearchResults::default();
        self.loading = false;
        self.serial += 1;
        self.highlight = 0;
        cx.notify();
    }

    fn query(&self, cx: &App) -> String {
        self.field.read(cx).value().to_string()
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        self.serial += 1;
        let serial = self.serial;
        self.highlight = 0;
        self.scroll.scroll_to_item(0);
        let query = self.query(cx);
        if !search_ready(&query) {
            self.results = SearchResults::default();
            self.loading = false;
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let Ok(still) = this.update(cx, |this, cx| {
                let current = this.serial == serial;
                if current {
                    this.loading = true;
                    cx.notify();
                }
                current
            }) else {
                return;
            };
            if !still {
                return;
            }
            let answer = cx.update(|cx| Backend::ask(cx, move |core| async move { core.search(&query).await }));
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                if this.serial != serial {
                    return;
                }
                this.loading = false;
                this.results = result.unwrap_or_default();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn sections(&self, cx: &App) -> Vec<SearchSection> {
        search_sections(&self.results, locale(cx))
    }

    fn rows(&self, cx: &App) -> Vec<SearchRow> {
        self.sections(cx).into_iter().flat_map(|section| section.rows).collect()
    }

    fn move_highlight(&mut self, by: isize, cx: &mut Context<Self>) {
        let rows = selectable_rows(search_ready(&self.query(cx)), self.rows(cx).len());
        self.highlight = (self.highlight as isize + by).clamp(0, rows.saturating_sub(1) as isize) as usize;
        self.scroll.scroll_to_item(self.highlight);
        cx.notify();
    }

    fn open_row(&mut self, row: &SearchRow, cx: &mut Context<Self>) {
        cx.emit(PaletteClosed);
        crate::links::open(&row.link, cx);
    }

    fn choose_action(&mut self, action: PaletteAction, cx: &mut Context<Self>) {
        cx.emit(PaletteChose(action));
    }

    fn choose_highlighted(&mut self, cx: &mut Context<Self>) {
        if !search_ready(&self.query(cx)) {
            if let Some((action, _, _)) = PALETTE_ACTIONS.get(self.highlight) {
                self.choose_action(*action, cx);
            }
            return;
        }
        if let Some(row) = self.rows(cx).get(self.highlight).cloned() {
            self.open_row(&row, cx);
        }
    }

    fn render_row(&self, index: usize, kind: SearchKind, row: &SearchRow, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, accent, foreground, mark) = (theme.muted_foreground, theme.accent, theme.foreground, theme.warning.opacity(0.3));
        let picked = row.clone();
        div()
            .id(SharedString::from(format!("search-row-{index}")))
            .flex()
            .items_start()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded(px(4.))
            .cursor_pointer()
            .when(index == self.highlight, |this| this.bg(accent))
            .hover(move |style| style.bg(accent))
            .child(div().mt_0p5().flex_none().text_color(muted).child(Icon::new(icon_of(kind)).size_3p5()))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().min_w_0().flex_1().truncate().text_color(foreground).leading_sm().child(row.title.clone()))
                            .when(!row.place.is_empty(), |this| this.child(div().flex_none().max_w(relative(0.45)).truncate().leading_xs().text_color(muted).child(row.place.clone()))),
                    )
                    .when(!row.snippet.is_empty(), |this| {
                        this.child(div().mt_0p5().max_h(px(32.)).overflow_hidden().leading_xs().text_color(muted).child(StyledText::new(row.snippet.iter().map(|part| part.text.as_str()).collect::<String>()).with_highlights({
                            let mut at = 0;
                            row.snippet
                                .iter()
                                .filter_map(|part| {
                                    let range = at..at + part.text.len();
                                    at = range.end;
                                    part.found.then(|| (range, HighlightStyle { background_color: Some(mark), color: Some(foreground), ..Default::default() }))
                                })
                                .collect::<Vec<_>>()
                        })))
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_row(&picked, cx)))
            .test_support()
    }
}

impl Render for SearchPalette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, popover, border, muted) = (theme.background, theme.popover, theme.border, theme.muted_foreground);
        let ready = search_ready(&self.query(cx));
        let sections = self.sections(cx);
        let mut index = 0;
        let mut body = div().id("search-results").flex().flex_col().max_h(px(420.)).overflow_y_scroll().track_scroll(&self.scroll).p_1();
        if !ready {
            let (accent, foreground) = (cx.theme().accent, cx.theme().foreground);
            for (index, (action, key, icon)) in PALETTE_ACTIONS.iter().enumerate() {
                let action = *action;
                body = body.child(
                    div()
                        .id(SharedString::from(format!("palette-action-{index}")))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_1p5()
                        .rounded(px(4.))
                        .leading_sm()
                        .text_color(foreground)
                        .cursor_pointer()
                        .when(index == self.highlight, |this| this.bg(accent))
                        .hover(move |style| style.bg(accent))
                        .child(div().flex_none().text_color(muted).child(Icon::new(*icon).size_3p5()))
                        .child(tr(cx, key))
                        .on_click(cx.listener(move |this, _, _, cx| this.choose_action(action, cx)))
                        .test_support(),
                );
            }
            body = body.child(div().px_3().py_3().text_center().leading_xs().text_color(muted).child(tr(cx, "common:palette.typeTwoLetters")));
        } else if sections.is_empty() && !self.loading {
            body = body.child(div().id("search-empty").px_3().py_6().text_center().leading_xs().text_color(muted).child(tr(cx, "common:palette.nothingFound")));
        } else {
            for section in sections {
                body = body.child(div().px_3().py_1().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(muted).child(section.label.to_uppercase()));
                for row in &section.rows {
                    body = body.child(self.render_row(index, section.kind, row, cx));
                    index += 1;
                }
            }
        }
        div()
            .id("search-palette")
            .test_support()
            .size_full()
            .track_focus(&self.focus)
            .occlude()
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.emit(PaletteClosed);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &Enter, _, cx| {
                this.choose_highlighted(cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                this.move_highlight(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                this.move_highlight(-1, cx);
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(PaletteClosed);
                    cx.stop_propagation();
                }
            }))
            .flex()
            .flex_col()
            .items_center()
            .pt(relative(0.15))
            .px_4()
            .bg(background.opacity(0.6))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(PaletteClosed)))
            .child(
                div()
                    .id("search-card")
                    .occlude()
                    .w(px(WIDTH))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(border)
                    .bg(popover)
                    .shadow_lg()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .border_b_1()
                            .border_color(border)
                            .child(Icon::new(IconName::Search).size_4().text_color(muted))
                            .child(div().flex_1().min_w_0().child(Input::new(&self.field).id("search-field").appearance(false)))
                            .when(self.loading, |this| this.child(Spinner::new().color(muted))),
                    )
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{selectable_rows, PaletteAction, PALETTE_ACTIONS};

    /// Con la caja sin preguntar las flechas recorren las acciones, no los
    /// aciertos de una búsqueda anterior que ya no se ven.
    ///
    /// Roturas que atrapa: contar los aciertos con la caja vacía (la
    /// resaltada saldría de las dos acciones); quitar una acción.
    #[test]
    fn the_arrows_walk_the_actions_until_something_is_asked() {
        assert_eq!(selectable_rows(false, 7), 2);
        assert_eq!(selectable_rows(true, 7), 7);
        assert_eq!(PALETTE_ACTIONS.map(|(action, _, _)| action), [PaletteAction::NewTask, PaletteAction::NewSpace]);
    }
}
