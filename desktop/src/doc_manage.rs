//! Cuidar un documento desde un diálogo: el historial de una página (ver qué
//! cambia y volver a una versión), la papelera de páginas, mandar la página a
//! la papelera y fijar la línea del documento (command-and-control-657).
//!
//! Qué se llama y cómo se compara lo dice el core (`cac_core::doc_manage`);
//! aquí se pinta y se le pasa cada gesto. El marco es el de `PageShare`.

use cac_core::{page_diff, PageDiffKind, DocPageItem, DocPageVersion};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

const DIALOG_WIDTH: f32 = 560.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManageWhat {
    History,
    Trash,
    TrashPage,
    PinnedLine,
}

/// El diálogo se cerró: quien lo tiene lo quita.
pub struct DocManageClosed;

pub struct DocManage {
    what: ManageWhat,
    /// `None` mientras llegan.
    versions: Option<Vec<DocPageVersion>>,
    trashed: Option<Vec<DocPageItem>>,
    /// La versión cuyo cambio se mira.
    viewing: Option<usize>,
    busy: bool,
    problem: Option<String>,
    line: Entity<InputState>,
    focus: FocusHandle,
    _typed: Subscription,
}

impl EventEmitter<DocManageClosed> for DocManage {}

fn local(cx: &App, iso: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(iso).map(|at| cac_core::date_and_time(locale(cx), at.with_timezone(&chrono::Local).naive_local())).unwrap_or_default()
}

impl DocManage {
    pub fn new(what: ManageWhat, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pinned = Backend::snapshot(cx).read(cx).docs.info.as_ref().and_then(|info| info.pinned_line.clone()).unwrap_or_default();
        let line = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "work:docs.pinLabel")).default_value(pinned));
        let typed = cx.subscribe_in(&line, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && this.what == ManageWhat::PinnedLine {
                this.save_line(cx);
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self { what, versions: None, trashed: None, viewing: None, busy: false, problem: None, line, focus, _typed: typed };
        this.load(cx);
        this
    }

    pub fn what(&self) -> ManageWhat {
        self.what
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        match self.what {
            ManageWhat::History => {
                let loaded = Backend::ask(cx, |core| async move { core.docs().page_versions().await });
                cx.spawn(async move |this, cx| {
                    let Ok(loaded) = loaded.await else { return };
                    this.update(cx, |this, cx| {
                        match loaded {
                            Ok(versions) => this.versions = Some(versions),
                            Err(error) => {
                                this.versions = Some(Vec::new());
                                this.problem = Some(error_text(cx, &error, "work:docs.errSave"));
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            ManageWhat::Trash => {
                let loaded = Backend::ask(cx, |core| async move { core.docs().trashed_pages().await });
                cx.spawn(async move |this, cx| {
                    let Ok(loaded) = loaded.await else { return };
                    this.update(cx, |this, cx| {
                        match loaded {
                            Ok(pages) => this.trashed = Some(pages),
                            Err(error) => {
                                this.trashed = Some(Vec::new());
                                this.problem = Some(error_text(cx, &error, "work:docs.errLoadTrash"));
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            ManageWhat::TrashPage | ManageWhat::PinnedLine => {}
        }
    }

    /// Lanza un gesto; si sale bien se cierra, si no se dice por qué.
    fn run<F, Fut>(&mut self, fallback: &'static str, gesture: F, close_after: bool, cx: &mut Context<Self>)
    where
        F: FnOnce(cac_core::Core) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<(), cac_core::ApiError>> + Send + 'static,
    {
        if self.busy {
            return;
        }
        self.busy = true;
        self.problem = None;
        cx.notify();
        let done = Backend::ask(cx, gesture);
        cx.spawn(async move |this, cx| {
            let Ok(result) = done.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) if close_after => cx.emit(DocManageClosed),
                    Ok(()) => this.load(cx),
                    Err(error) => this.problem = Some(error_text(cx, &error, fallback)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn restore_version(&mut self, id: String, cx: &mut Context<Self>) {
        self.run("work:docs.errSave", move |core| async move { core.docs().restore_page_version(&id).await }, true, cx);
    }

    fn restore_page(&mut self, id: String, cx: &mut Context<Self>) {
        self.run("work:docs.errRestore", move |core| async move { core.docs().restore_trashed_page(&id).await }, false, cx);
    }

    fn trash_page(&mut self, cx: &mut Context<Self>) {
        self.run("work:docs.errRestore", |core| async move { core.docs().trash_current_page().await }, true, cx);
    }

    fn save_line(&mut self, cx: &mut Context<Self>) {
        let line = self.line.read(cx).value().to_string();
        self.run("work:docs.errSave", move |core| async move { core.docs().set_pinned_line(&line).await }, true, cx);
    }

    fn row(id: SharedString, cx: &App) -> Stateful<Div> {
        let hover = crate::theme::ghost_hover(cx);
        div().id(id).flex().items_center().gap_2().px_2().py_1p5().rounded(px(8.)).hover(move |style| style.bg(hover))
    }

    fn history(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let (danger, success) = (cx.theme().danger, Hsla::from(rgb(0x00bc7d)));
        let Some(versions) = &self.versions else { return vec![Spinner::new().color(muted).into_any_element()] };
        if versions.is_empty() {
            return vec![div().id("doc-history-empty").leading_sm().text_color(muted).child(tr(cx, "work:docs.noHistory")).test_support().into_any_element()];
        }
        let current = Backend::snapshot(cx).read(cx).docs.page.as_ref().map(|view| view.page.body.clone()).unwrap_or_default();
        let mut out: Vec<AnyElement> = versions
            .iter()
            .enumerate()
            .map(|(at, version)| {
                let who = version.author_name.clone().unwrap_or_default();
                Self::row(SharedString::from(format!("doc-version-{at}")), cx)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.viewing = Some(at);
                        cx.notify();
                    }))
                    .child(div().flex_1().min_w_0().child(div().leading_sm().child(local(cx, &version.created_at))).child(div().leading_xs().truncate().text_color(muted).child(who)))
                    .child(
                        Button::new(SharedString::from(format!("doc-version-restore-{at}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Lucide::RotateCcw))
                            .tooltip(tr(cx, "work:docs.restore"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.viewing = Some(at);
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        if let Some(version) = self.viewing.and_then(|at| versions.get(at)) {
            let diff = page_diff(&version.body, &current);
            let id = version.id.clone();
            let lines = diff.into_iter().enumerate().map(|(at, line)| {
                let (mark, tone) = match line.kind {
                    PageDiffKind::Same => (" ", muted),
                    PageDiffKind::Added => ("−", danger),
                    PageDiffKind::Removed => ("+", success),
                };
                div().id(SharedString::from(format!("doc-diff-{at}"))).flex().gap_2().leading_xs().text_color(tone).child(mark).child(div().min_w_0().flex_1().child(line.text))
            });
            out.push(
                div()
                    .id("doc-version-diff")
                    .mt_2()
                    .p_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(muted.opacity(0.3))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .children(lines)
                    .into_any_element(),
            );
            let why = cac_core::text_with(locale(cx), "work:docs.restoreWhy", &[("date", &local(cx, &version.created_at))]);
            out.push(div().leading_xs().text_color(muted).child(why).into_any_element());
            out.push(
                Button::new("doc-version-restore")
                    .primary()
                    .small()
                    .label(tr(cx, "work:docs.restoreThis"))
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.restore_version(id.clone(), cx)))
                    .into_any_element(),
            );
        }
        out
    }

    fn trash(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let Some(pages) = &self.trashed else { return vec![Spinner::new().color(muted).into_any_element()] };
        if pages.is_empty() {
            return vec![div().id("doc-trash-empty").leading_sm().text_color(muted).child(tr(cx, "work:docs.trashEmpty")).test_support().into_any_element()];
        }
        pages
            .iter()
            .map(|page| {
                let (id, title) = (page.id.clone(), if page.title.trim().is_empty() { tr(cx, "work:docs.untitled") } else { page.title.clone() });
                let detail = [page.deleted_at.as_deref().map(|at| local(cx, at)), (page.subpages > 0).then(|| cac_core::text_count(locale(cx), "work:docs.subpages", page.subpages as i64))]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                let button_id = id.clone();
                Self::row(SharedString::from(format!("doc-trashed-{id}")), cx)
                    .child(div().flex_1().min_w_0().child(div().leading_sm().truncate().child(title)).child(div().leading_xs().text_color(muted).child(detail)))
                    .child(
                        Button::new(SharedString::from(format!("doc-trashed-restore-{id}")))
                            .outline()
                            .xsmall()
                            .icon(Icon::new(Lucide::RotateCcw))
                            .label(tr(cx, "work:docs.restore"))
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, _, cx| this.restore_page(button_id.clone(), cx))),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for DocManage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground, muted, danger) = (theme.background, theme.foreground, theme.muted_foreground, theme.danger);
        let docs = Backend::snapshot(cx).read(cx).docs.clone();
        let title = match self.what {
            ManageWhat::History => tr(cx, "work:docs.history"),
            ManageWhat::Trash => tr(cx, "work:docs.trash"),
            ManageWhat::TrashPage => {
                let page = docs.page_title(locale(cx)).unwrap_or_default();
                cac_core::text_with(locale(cx), "work:docs.trashPageTitle", &[("title", &page)])
            }
            ManageWhat::PinnedLine => tr(cx, "work:docs.pinTitle"),
        };
        let body: Vec<AnyElement> = match self.what {
            ManageWhat::History => self.history(cx),
            ManageWhat::Trash => self.trash(cx),
            ManageWhat::TrashPage => {
                let count = Backend::core(cx).docs().pages_going_with_current().saturating_sub(1);
                let why = if count > 0 { cac_core::text_count(locale(cx), "work:docs.trashPageWithSubpages", count as i64) } else { tr(cx, "work:docs.trashPageWhy") };
                vec![
                    div().id("doc-trash-why").leading_sm().text_color(muted).child(why).test_support().into_any_element(),
                    div()
                        .flex()
                        .gap_2()
                        .child(Button::new("doc-trash-confirm").primary().small().label(tr(cx, "work:docs.trashPage")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.trash_page(cx))))
                        .child(Button::new("doc-trash-cancel").ghost().small().label(tr(cx, "work:docs.cancelAction")).on_click(cx.listener(|_, _, _, cx| cx.emit(DocManageClosed))))
                        .into_any_element(),
                ]
            }
            ManageWhat::PinnedLine => vec![
                div().leading_sm().text_color(muted).child(tr(cx, "work:docs.pinWhy")).into_any_element(),
                Input::new(&self.line).id("doc-pinned-input").into_any_element(),
                div()
                    .flex()
                    .gap_2()
                    .child(Button::new("doc-pinned-save").primary().small().label(tr(cx, "work:docs.save")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.save_line(cx))))
                    .child(Button::new("doc-pinned-cancel").ghost().small().label(tr(cx, "work:docs.cancelAction")).on_click(cx.listener(|_, _, _, cx| cx.emit(DocManageClosed))))
                    .into_any_element(),
            ],
        };
        let dialog = div()
            .id("doc-manage")
            .relative()
            .w(px(DIALOG_WIDTH))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(foreground.opacity(0.1))
            .bg(background)
            .text_color(foreground)
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().text_size(px(16.)).line_height(px(16.)).font_weight(FontWeight::MEDIUM).child(title))
            .child(
                div().absolute().top_2().right_2().child(
                    Button::new("doc-manage-dismiss").ghost().xsmall().icon(Icon::new(Lucide::X)).tooltip(tr(cx, "common:action.close")).on_click(cx.listener(|_, _, _, cx| cx.emit(DocManageClosed))),
                ),
            )
            .children(body)
            .children(self.problem.clone().map(|problem| div().id("doc-manage-problem").leading_xs().text_color(danger).aria_label(problem.clone()).child(problem).test_support()));
        div()
            .id("doc-manage-backdrop")
            .size_full()
            .track_focus(&self.focus)
            .occlude()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(DocManageClosed);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(DocManageClosed)))
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(black().opacity(0.35))
            .child(dialog)
    }
}
