//! «Quién la cumple»: the tasks that meet each section of what is being read,
//! and the sections nobody meets (command-and-control-766). Asked for, never
//! in the way of reading.

use cac_core::{coverage_sheet, CoverageRow, CoverageSheet};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;

enum Answer {
    Loading,
    Failed,
    Sheet(CoverageSheet),
}

pub(crate) struct CoveragePanel {
    /// Node, page and tab it was asked for: reading something else closes it.
    of: (String, Option<String>, String),
    answer: Answer,
}

pub(crate) struct CloseCoverage;

impl EventEmitter<CloseCoverage> for CoveragePanel {}

impl CoveragePanel {
    pub(crate) fn new(of: (String, Option<String>, String), cx: &mut Context<Self>) -> Self {
        let answer = Backend::ask(cx, |core| async move { core.docs().coverage().await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.answer = match result {
                    Ok(coverage) => Answer::Sheet(coverage_sheet(&coverage, locale(cx))),
                    Err(_) => Answer::Failed,
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
        Self { of, answer: Answer::Loading }
    }

    pub(crate) fn of(&self) -> &(String, Option<String>, String) {
        &self.of
    }

    fn render_row(&self, block: &str, row: &CoverageRow, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, warning, hover) = (theme.muted_foreground, theme.warning, crate::theme::ghost_hover(cx));
        let task = row.task_id.clone();
        let name = match &row.reference {
            Some(reference) => format!("{reference} · {}", row.title),
            None => row.title.clone(),
        };
        div()
            .id(SharedString::from(format!("doc-coverage-task-{block}-{}", row.task_id)))
            .aria_label(name.clone())
            .test_support()
            .flex()
            .flex_col()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(move |_, _, cx| crate::links::open(&format!("/tasks?task={task}"), cx))
            .child(div().min_w_0().child(name))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x_2()
                    .leading_xs()
                    .text_color(muted)
                    .child(row.status_name.clone())
                    .children(row.changed.clone().map(|said| div().text_color(warning).child(said))),
            )
    }
}

impl Render for CoveragePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, background, warning) = (theme.muted_foreground, theme.border, theme.background, theme.warning);
        let note = |id: &'static str, said: String| div().id(id).px_2().leading_sm().text_color(muted).child(said).test_support();

        let body: Vec<AnyElement> = match &self.answer {
            Answer::Loading => vec![note("doc-coverage-loading", tr(cx, "work:docs.coverage.loading")).into_any_element()],
            Answer::Failed => vec![note("doc-coverage-error", tr(cx, "work:docs.coverage.error")).into_any_element()],
            Answer::Sheet(sheet) => {
                let summary = note("doc-coverage-summary", sheet.summary.clone()).into_any_element();
                let blocks = sheet.blocks.iter().map(|block| {
                    let id = if block.id.is_empty() { "page".to_string() } else { block.id.clone() };
                    div()
                        .id(SharedString::from(format!("doc-coverage-block-{id}")))
                        .test_support()
                        .flex()
                        .flex_col()
                        .pl(px((block.level.clamp(1, 4) - 1) as f32 * 8.))
                        .child(div().px_2().leading_sm().font_weight(FontWeight::SEMIBOLD).child(block.heading.clone()))
                        .children(block.empty.clone().map(|said| {
                            div()
                                .id(SharedString::from(format!("doc-coverage-empty-{id}")))
                                .test_support()
                                .px_2()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .leading_xs()
                                .text_color(muted)
                                .child(Icon::new(Lucide::TriangleAlert).size_3().flex_none().text_color(warning))
                                .child(said)
                        }))
                        .children(block.rows.iter().map(|row| self.render_row(&id, row, cx)))
                        .into_any_element()
                });
                std::iter::once(summary).chain(blocks).collect()
            }
        };

        div()
            .id("doc-coverage")
            .test_support()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(360.))
            .max_w_full()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(border)
            .bg(background)
            .shadow_lg()
            // What is under it does not get the clicks.
            .occlude()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(border)
                    .child(div().min_w_0().font_weight(FontWeight::SEMIBOLD).child(tr(cx, "work:docs.coverage.title")))
                    .child(
                        div().id("doc-coverage-close").test_support().flex_none().child(
                            Button::new("doc-coverage-close-button")
                                .ghost()
                                .xsmall()
                                .label(tr(cx, "work:docs.coverage.close"))
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(CloseCoverage))),
                        ),
                    ),
            )
            .child(
                div()
                    .id("doc-coverage-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_2()
                    .children(body),
            )
    }
}
