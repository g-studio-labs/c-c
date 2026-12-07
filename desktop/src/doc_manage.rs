//! Cuidar un documento desde un diálogo: el historial de una página (ver qué
//! cambia y volver a una versión), la papelera de páginas, mandar la página a
//! la papelera y fijar la línea del documento (command-and-control-657).
//!
//! Qué se llama y cómo se compara lo dice el core (`cac_core::doc_manage`);
//! aquí se pinta y se le pasa cada gesto. El marco es el de `PageShare`.

use cac_core::{doc_share_message, fold_diff, move_targets, page_diff, share_title_and_link, Conversation, DocPageItem, DocPageVersion, PageDiffKind, ShareWhat};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

const DIALOG_WIDTH: f32 = 560.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManageWhat {
    History,
    /// El historial de la pestaña que se lee, y no el de una página.
    TabHistory,
    Trash,
    TrashPage,
    PinnedLine,
    /// El menú de una página: renombrar, mover o tirarla.
    PageMenu,
    Rename,
    Move,
    Owner,
    Share,
}

/// El diálogo se cerró: quien lo tiene lo quita.
pub struct DocManageClosed;

pub struct DocManage {
    what: ManageWhat,
    /// La página del árbol sobre la que se actúa (menú, renombrar, mover,
    /// tirar); `None` es la que se lee.
    page: Option<String>,
    /// Mover: adónde (`Some(None)` es la portada); `None`, nada elegido.
    destination: Option<Option<String>>,
    /// Compartir: el documento entero en vez de la parte que se lee.
    share_whole: bool,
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
    pub fn new(what: ManageWhat, page: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let docs = Backend::snapshot(cx).read(cx).docs.clone();
        let page_title = page.as_deref().and_then(|id| docs.pages.iter().find(|item| item.id == id)).map(|item| item.title.clone()).unwrap_or_default();
        let (initial, placeholder) = match what {
            ManageWhat::Rename => (page_title, "work:docs.pageTitle"),
            ManageWhat::Share => (String::new(), "work:docs.whereTo"),
            _ => (docs.info.as_ref().and_then(|info| info.pinned_line.clone()).unwrap_or_default(), "work:docs.pinLabel"),
        };
        let line = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, placeholder)).default_value(initial));
        let typed = cx.subscribe_in(&line, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::PressEnter { .. } if this.what == ManageWhat::PinnedLine => this.save_line(cx),
            InputEvent::PressEnter { .. } if this.what == ManageWhat::Rename => this.save_rename(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self { what, page, destination: None, share_whole: false, versions: None, trashed: None, viewing: None, busy: false, problem: None, line, focus, _typed: typed };
        this.load(cx);
        this
    }

    pub fn what(&self) -> ManageWhat {
        self.what
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        match self.what {
            ManageWhat::History | ManageWhat::TabHistory => {
                let tab = self.what == ManageWhat::TabHistory;
                let loaded = Backend::ask(cx, move |core| async move {
                    if tab {
                        core.docs().tab_versions().await
                    } else {
                        core.docs().page_versions().await
                    }
                });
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
            ManageWhat::Owner => {
                let loaded = Backend::ask(cx, |core| async move { core.comms().load_people().await });
                cx.spawn(async move |this, cx| {
                    if loaded.await.is_ok() {
                        this.update(cx, |_, cx| cx.notify()).ok();
                    }
                })
                .detach();
            }
            ManageWhat::TrashPage | ManageWhat::PinnedLine | ManageWhat::PageMenu | ManageWhat::Rename | ManageWhat::Move | ManageWhat::Share => {}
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
        if self.what == ManageWhat::TabHistory {
            self.run("work:docs.errSave", move |core| async move { core.docs().restore_tab_version(&id).await }, true, cx);
        } else {
            self.run("work:docs.errSave", move |core| async move { core.docs().restore_page_version(&id).await }, true, cx);
        }
    }

    fn restore_page(&mut self, id: String, cx: &mut Context<Self>) {
        self.run("work:docs.errRestore", move |core| async move { core.docs().restore_trashed_page(&id).await }, false, cx);
    }

    fn trash_page(&mut self, cx: &mut Context<Self>) {
        match self.page.clone() {
            Some(id) => self.run("work:docs.errTrash", move |core| async move { core.docs().trash_page(&id).await }, true, cx),
            None => self.run("work:docs.errTrash", |core| async move { core.docs().trash_current_page().await }, true, cx),
        }
    }

    fn save_rename(&mut self, cx: &mut Context<Self>) {
        let (title, Some(id)) = (self.line.read(cx).value().trim().to_string(), self.page.clone()) else { return };
        if title.is_empty() {
            return;
        }
        self.run("work:docs.errSave", move |core| async move { core.docs().rename_page(&id, &title).await }, true, cx);
    }

    fn move_here(&mut self, cx: &mut Context<Self>) {
        let (Some(destination), Some(id)) = (self.destination.clone(), self.page.clone()) else { return };
        self.run("work:docs.errMove", move |core| async move { core.docs().move_page(&id, destination.as_deref()).await }, true, cx);
    }

    fn pick_owner(&mut self, user_id: Option<String>, cx: &mut Context<Self>) {
        self.run("work:docs.errSave", move |core| async move { core.docs().set_maintainer(user_id.as_deref()).await }, true, cx);
    }

    /// Qué se manda: la página que se lee, o la pestaña si se está en la
    /// portada, o todo el documento.
    fn share_what(&self, cx: &App) -> ShareWhat {
        let docs = Backend::snapshot(cx).read(cx).docs.clone();
        if self.share_whole {
            return ShareWhat::Whole;
        }
        match docs.page.as_ref() {
            Some(view) => ShareWhat::Page { id: view.page.id.clone(), title: view.page.title.clone() },
            None => ShareWhat::Tab { key: docs.tab.clone() },
        }
    }

    fn share_to(&mut self, conversation: Conversation, cx: &mut Context<Self>) {
        let what = self.share_what(cx);
        let here = locale(cx);
        self.run("work:docs.errShare", move |core| async move { core.docs().share_to(conversation, &what, here).await }, true, cx);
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
        let docs = Backend::snapshot(cx).read(cx).docs.clone();
        let current = if self.what == ManageWhat::TabHistory {
            docs.tabs.iter().find(|tab| tab.key == docs.tab).map(|tab| tab.body.clone()).unwrap_or_default()
        } else {
            docs.page.as_ref().map(|view| view.page.body.clone()).unwrap_or_default()
        };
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
            let here = locale(cx);
            let lines = fold_diff(&diff, 3).into_iter().enumerate().map(|(at, row)| match row {
                cac_core::FoldedRow::Skipped(count) => {
                    div().id(SharedString::from(format!("doc-diff-{at}"))).leading_xs().text_color(muted).child(cac_core::text_count(here, "work:docs.unchangedLines", count as i64))
                }
                cac_core::FoldedRow::Line(line) => {
                    let (mark, tone) = match line.kind {
                        PageDiffKind::Same => (" ", muted),
                        PageDiffKind::Added => ("−", danger),
                        PageDiffKind::Removed => ("+", success),
                    };
                    div().id(SharedString::from(format!("doc-diff-{at}"))).flex().gap_2().leading_xs().text_color(tone).child(mark).child(div().min_w_0().flex_1().child(line.text))
                }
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

impl DocManage {
    fn buttons(&self, ok_id: &'static str, ok: String, ok_disabled: bool, on_ok: impl Fn(&mut Self, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .gap_2()
            .child(Button::new(ok_id).primary().small().label(ok).disabled(self.busy || ok_disabled).on_click(cx.listener(move |this, _, _, cx| on_ok(this, cx))))
            .child(Button::new("doc-manage-cancel").ghost().small().label(tr(cx, "work:docs.cancelAction")).on_click(cx.listener(|_, _, _, cx| cx.emit(DocManageClosed))))
            .into_any_element()
    }

    fn page_menu(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let danger = cx.theme().danger;
        let item = |id: &'static str, icon: Lucide, label: String, to: ManageWhat, tone: Option<Hsla>, cx: &mut Context<Self>| {
            Self::row(id.into(), cx)
                .cursor_pointer()
                .when_some(tone, |this, tone| this.text_color(tone))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.what = to;
                    if to == ManageWhat::Rename {
                        let title = this.page.as_deref().and_then(|id| Backend::snapshot(cx).read(cx).docs.pages.iter().find(|item| item.id == id).map(|item| item.title.clone())).unwrap_or_default();
                        this.line.update(cx, |line, cx| {
                            line.set_value(title, window, cx);
                            line.focus(window, cx);
                        });
                    }
                    cx.notify();
                }))
                .child(Icon::new(icon).size_4())
                .child(label)
                .test_support()
                .into_any_element()
        };
        let mut items = vec![
            item("doc-menu-rename", Lucide::Pencil, tr(cx, "work:docs.rename"), ManageWhat::Rename, None, cx),
            item("doc-menu-move", Lucide::FolderInput, tr(cx, "work:docs.moveTo"), ManageWhat::Move, None, cx),
        ];
        items.extend(self.pin_item(cx));
        items.push(item("doc-menu-trash", Lucide::Trash, tr(cx, "work:docs.trashPage"), ManageWhat::TrashPage, Some(danger), cx));
        items
    }

    /// Fijar la página en «En vivo» del resumen, o quitarla
    /// (command-and-control-670). Se fija en el espacio del que cuelga su
    /// documento; sin saberlo (el árbol aún no llegó) no se ofrece.
    fn pin_item(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let snapshot = Backend::snapshot(cx).read(cx);
        let page_id = self.page.clone().or_else(|| snapshot.docs.page.as_ref().map(|view| view.page.id.clone()))?;
        let target = snapshot.docs.target.clone()?;
        let pinned = cac_core::pin_id_for(&snapshot.overview.pins, cac_core::PinKind::DocPage, &page_id).is_some();
        let space_id = Backend::core(cx).tree().space_id_of(target.kind, &target.id)?;
        let label = tr(cx, if pinned { "common:admin.live.unpin" } else { "common:admin.live.pin" });
        Some(
            Self::row("doc-menu-pin".into(), cx)
                .cursor_pointer()
                .on_click(cx.listener(move |_, _, _, cx| {
                    let (space_id, page_id) = (space_id.clone(), page_id.clone());
                    Backend::run(cx, move |core| async move { core.overview().toggle_pin(&space_id, cac_core::PinKind::DocPage, &page_id).await });
                    cx.emit(DocManageClosed);
                }))
                .child(Icon::new(Lucide::Pin).size_4())
                .child(label)
                .test_support()
                .into_any_element(),
        )
    }

    fn mover(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (muted, accent) = (cx.theme().muted_foreground, cx.theme().accent);
        let docs = Backend::snapshot(cx).read(cx).docs.clone();
        let Some(moving) = self.page.clone() else { return Vec::new() };
        let targets = move_targets(&docs.pages, &moving, &tr(cx, "work:docs.home"), &tr(cx, "work:docs.untitled"));
        let here = tr(cx, "work:docs.currentParent");
        let rows = targets.into_iter().enumerate().map(|(at, target)| {
            let chosen = self.destination.as_ref() == Some(&target.id);
            let id = target.id.clone();
            Self::row(SharedString::from(format!("doc-move-{at}")), cx)
                .pl(px(8. + target.depth as f32 * 14.))
                .when(chosen, |this| this.bg(accent))
                .when(!target.allowed, |this| this.opacity(0.4))
                .when(target.allowed, |this| {
                    this.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                        this.destination = Some(id.clone());
                        cx.notify();
                    }))
                })
                .child(Icon::new(if target.id.is_none() { Lucide::House } else { Lucide::FileText }).size_3p5().flex_none())
                .child(div().min_w_0().flex_1().truncate().child(target.title))
                .when(target.current, |this| this.child(div().leading_xs().text_color(muted).child(here.clone())))
                .test_support()
                .into_any_element()
        });
        let current_parent = docs.pages.iter().find(|item| item.id == moving).map(|item| item.parent_id.clone());
        let unchanged = self.destination.is_none() || self.destination == current_parent;
        let mut out = vec![div().leading_xs().text_color(muted).child(tr(cx, "work:docs.moveToHint")).into_any_element()];
        out.push(div().id("doc-move-list").max_h(px(320.)).overflow_y_scroll().p_1().rounded(px(8.)).border_1().border_color(muted.opacity(0.3)).children(rows).into_any_element());
        out.push(self.buttons("doc-move-confirm", tr(cx, "work:docs.moveHere"), unchanged, |this, cx| this.move_here(cx), cx));
        out
    }

    fn owner(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let docs = Backend::snapshot(cx).read(cx).docs.clone();
        let has_owner = docs.info.as_ref().is_some_and(|info| info.maintainer_id.as_deref().is_some_and(|id| !id.is_empty()));
        let mut rows: Vec<AnyElement> = Vec::new();
        if has_owner {
            rows.push(Self::row("doc-owner-clear".into(), cx).cursor_pointer().on_click(cx.listener(|this, _, _, cx| this.pick_owner(None, cx))).child(tr(cx, "work:docs.clearOwner")).into_any_element());
        }
        let people = Backend::core(cx).comms().colleagues("");
        if people.is_empty() && !has_owner {
            rows.push(Spinner::new().color(muted).into_any_element());
        }
        rows.extend(people.into_iter().map(|person| {
            let (id, name) = (person.id.clone(), person.shown_name().to_string());
            Self::row(SharedString::from(format!("doc-owner-{id}")), cx).cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.pick_owner(Some(id.clone()), cx))).child(name).test_support().into_any_element()
        }));
        vec![div().id("doc-owner-list").max_h(px(320.)).overflow_y_scroll().flex().flex_col().children(rows).into_any_element()]
    }

    fn share(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (muted, accent) = (cx.theme().muted_foreground, cx.theme().accent);
        let docs = Backend::snapshot(cx).read(cx).docs.clone();
        let Some(target) = docs.target.clone() else { return Vec::new() };
        let here = locale(cx);
        let what = self.share_what(cx);
        let (title, _) = share_title_and_link(here, &target, &what);
        let reviewed = doc_share_message(here, &target, &what, docs.info.as_ref().and_then(|info| info.reviewed_at.as_deref())).lines().nth(1).unwrap_or_default().to_string();
        let part = if docs.page.is_some() { tr(cx, "work:docs.thisPage") } else { tr(cx, "work:docs.thisSection") };
        let toggle = [(false, part), (true, tr(cx, "work:docs.wholeDoc"))].into_iter().map(|(whole, label)| {
            div()
                .id(SharedString::from(format!("doc-share-scope-{whole}")))
                .flex_1()
                .px_2()
                .py_1()
                .rounded(px(4.))
                .leading_xs()
                .text_center()
                .cursor_pointer()
                .when(self.share_whole == whole, |this| this.bg(accent))
                .when(self.share_whole != whole, |this| this.text_color(muted))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.share_whole = whole;
                    cx.notify();
                }))
                .child(label)
        });
        let query = self.line.read(cx).value().to_string();
        let destinations = Backend::core(cx).docs().share_destinations(&query);
        let list: Vec<AnyElement> = if destinations.is_empty() {
            vec![div().id("doc-share-none").leading_xs().text_color(muted).p_2().child(tr(cx, "work:docs.noWhere")).into_any_element()]
        } else {
            destinations
                .into_iter()
                .enumerate()
                .map(|(at, destination)| {
                    let conversation = destination.conversation.clone();
                    Self::row(SharedString::from(format!("doc-share-to-{at}")), cx)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.busy {
                                this.share_to(conversation.clone(), cx);
                            }
                        }))
                        .child(Icon::new(if destination.channel { Lucide::Hash } else { Lucide::UserRound }).size_3().flex_none())
                        .child(div().min_w_0().truncate().child(destination.label))
                        .test_support()
                        .into_any_element()
                })
                .collect()
        };
        vec![
            div().flex().p_0p5().rounded(px(8.)).border_1().border_color(muted.opacity(0.3)).children(toggle).into_any_element(),
            div()
                .id("doc-share-preview")
                .px_2()
                .py_1p5()
                .rounded(px(8.))
                .border_1()
                .border_color(muted.opacity(0.3))
                .leading_xs()
                .child(div().font_weight(FontWeight::MEDIUM).child(format!("📄 {title}")))
                .child(div().text_color(muted).child(reviewed))
                .into_any_element(),
            Input::new(&self.line).id("doc-share-filter").into_any_element(),
            div().id("doc-share-list").max_h(px(240.)).overflow_y_scroll().flex().flex_col().children(list).into_any_element(),
        ]
    }
}

impl Render for DocManage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground, muted, danger) = (theme.background, theme.foreground, theme.muted_foreground, theme.danger);
        let docs = Backend::snapshot(cx).read(cx).docs.clone();
        let page_name = |cx: &App| {
            let found = self.page.as_deref().and_then(|id| docs.pages.iter().find(|item| item.id == id)).map(|item| item.title.clone());
            match found {
                Some(title) if !title.trim().is_empty() => title,
                Some(_) => tr(cx, "work:docs.untitled"),
                None => docs.page_title(locale(cx)).unwrap_or_default(),
            }
        };
        let title = match self.what {
            ManageWhat::History | ManageWhat::TabHistory => tr(cx, "work:docs.history"),
            ManageWhat::PageMenu => page_name(cx),
            ManageWhat::Rename => tr(cx, "work:docs.renameTitle"),
            ManageWhat::Move => cac_core::text_with(locale(cx), "work:docs.moveToTitle", &[("title", &page_name(cx))]),
            ManageWhat::Owner => tr(cx, "work:docs.reassignOwner"),
            ManageWhat::Share => tr(cx, "work:docs.share"),
            ManageWhat::Trash => tr(cx, "work:docs.trash"),
            ManageWhat::TrashPage => {
                let page = page_name(cx);
                cac_core::text_with(locale(cx), "work:docs.trashPageTitle", &[("title", &page)])
            }
            ManageWhat::PinnedLine => tr(cx, "work:docs.pinTitle"),
        };
        let body: Vec<AnyElement> = match self.what {
            ManageWhat::History | ManageWhat::TabHistory => self.history(cx),
            ManageWhat::Trash => self.trash(cx),
            ManageWhat::PageMenu => self.page_menu(cx),
            ManageWhat::Move => self.mover(cx),
            ManageWhat::Owner => self.owner(cx),
            ManageWhat::Share => self.share(cx),
            ManageWhat::Rename => vec![
                Input::new(&self.line).id("doc-rename-input").into_any_element(),
                self.buttons("doc-rename-save", tr(cx, "work:docs.save"), self.line.read(cx).value().trim().is_empty(), |this, cx| this.save_rename(cx), cx),
            ],
            ManageWhat::TrashPage => {
                let count = match self.page.as_deref() {
                    Some(id) => Backend::core(cx).docs().pages_going_with(id),
                    None => Backend::core(cx).docs().pages_going_with_current(),
                }
                .saturating_sub(1);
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
