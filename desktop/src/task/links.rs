//! «Páginas» of a task: what each one is for (command-and-control-766). What
//! there is to say comes from the core (`cac_core::SheetLinks`).

use cac_core::{DocPageHit, DocSection, LinkRelation, DocLinkTarget, SheetDocPage, SheetLink, TaskSheet};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Escape, Input};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::{section_action, section_title, TaskView};
use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;

impl TaskView {
    /// `relation` preselects what the chosen page will be for.
    pub(crate) fn start_linking_as(&mut self, relation: Option<LinkRelation>, window: &mut Window, cx: &mut Context<Self>) {
        self.link_as = relation;
        self.start_linking_page(window, cx);
    }

    /// A page was picked for a typed link: offer its headings, or link it
    /// whole if it has none.
    fn pick_page(&mut self, hit: DocPageHit, relation: LinkRelation, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task_id) = self.linking_page.clone() else { return };
        let (kind, owner, page) = (hit.owner_kind.clone(), hit.owner_id.clone(), hit.id.clone());
        let answer = Backend::ask(cx, move |core| async move { core.tasks().page_sections(&kind, &owner, &page).await });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                if this.linking_page.as_deref() != Some(task_id.as_str()) {
                    return;
                }
                // Without its headings the whole page is still linkable.
                let sections = result.unwrap_or_default();
                if sections.is_empty() {
                    this.set_link(DocLinkTarget::Page { id: hit.id }, relation, window, cx);
                } else {
                    this.section_step = Some((hit, sections));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn set_link(&mut self, target: DocLinkTarget, relation: LinkRelation, window: &mut Window, cx: &mut Context<Self>) {
        if self.linking_page.is_some() {
            self.cancel_linking_page(window, cx);
        }
        self.save(
            "work:task.docLinks.errLink",
            move |core| async move { core.tasks().set_link(&target, relation).await },
            |_, _, _| {},
            window,
            cx,
        );
    }

    pub(crate) fn remove_link(&mut self, link_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.save(
            "work:task.docLinks.errRemove",
            move |core| async move { core.tasks().remove_link(&link_id).await },
            |_, _, _| {},
            window,
            cx,
        );
    }

    pub(crate) fn review_link(&mut self, link_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.save(
            "work:task.docLinks.errReview",
            move |core| async move { core.tasks().review_link(&link_id).await },
            |_, _, _| {},
            window,
            cx,
        );
    }

    pub(super) fn render_doc_pages(&self, sheet: &TaskSheet, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, warning) = (theme.muted_foreground, theme.warning);
        let links = &sheet.links;
        let linking = links.can_edit && self.linking_page.as_deref() == Some(sheet.id.as_str());

        let missing = links.missing_requirement.clone().map(|said| {
            div()
                .id("task-link-missing")
                .test_support()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .leading_xs()
                .child(Icon::new(Lucide::TriangleAlert).size_3p5().flex_none().text_color(warning))
                .child(div().min_w_0().child(said))
                .when(links.can_edit && !linking, |this| {
                    this.child(
                        section_action("task-link-requirement", tr(cx, "work:task.docLinks.addRequirement"), cx)
                            .on_click(cx.listener(|this, _, window, cx| this.start_linking_as(Some(LinkRelation::Requirement), window, cx)))
                            .test_support(),
                    )
                })
        });

        let groups: Vec<Div> = links
            .groups
            .iter()
            .map(|group| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().leading_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(group.label.clone()))
                    .children(group.links.iter().map(|link| self.render_link(link, cx)))
            })
            .collect();

        let client_reads = sheet.client_reads;
        let mentioned = (!links.mentioned.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .when(!links.groups.is_empty(), |this| {
                    this.child(
                        div().leading_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(tr(cx, "work:task.docLinks.mentioned")),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1p5()
                        .children(links.mentioned.iter().map(|page| self.render_doc_page_chip(page, links.can_edit, cx))),
                )
        });

        let picker = linking.then(|| self.render_link_picker(sheet, client_reads, cx));

        div()
            .id("task-doc-pages")
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(section_title(tr(cx, "work:task.docLinks.title"), cx))
                    .when(links.can_edit && !linking, |this| {
                        this.child(
                            section_action("task-link-doc-page", tr(cx, "work:task.docLinks.link"), cx)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.start_linking_as(client_reads.then_some(LinkRelation::Requirement), window, cx)
                                }))
                                .test_support(),
                        )
                    }),
            )
            .children(missing)
            .children(groups)
            .children(mentioned)
            .children(picker)
    }

    /// The menu that says what a destination is for. `current` is left out.
    fn relation_menu(
        id: String,
        label: String,
        target: DocLinkTarget,
        current: Option<LinkRelation>,
        remove: Option<String>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let choices: Vec<(LinkRelation, String)> = LinkRelation::ALL
            .into_iter()
            .filter(|relation| Some(*relation) != current)
            .map(|relation| (relation, tr(cx, relation.label_key())))
            .collect();
        let remove = remove.map(|link_id| (link_id, tr(cx, "work:task.docLinks.remove")));
        let view = cx.entity().downgrade();
        Button::new(SharedString::from(id)).ghost().xsmall().label(label).dropdown_caret(true).dropdown_menu(move |mut menu, _, _| {
            for (relation, name) in choices.clone() {
                let (view, target) = (view.clone(), target.clone());
                menu = menu.item(PopupMenuItem::new(name).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.set_link(target.clone(), relation, window, cx));
                }));
            }
            if let Some((link_id, name)) = remove.clone() {
                let view = view.clone();
                menu = menu.separator().item(PopupMenuItem::new(name).on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.remove_link(link_id.clone(), window, cx));
                }));
            }
            menu
        })
    }

    fn render_link(&self, link: &SheetLink, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, foreground, border, soft, hover, warning, danger) = (
            theme.muted_foreground,
            theme.foreground,
            theme.border,
            theme.muted,
            crate::theme::ghost_hover(cx),
            theme.warning,
            theme.danger,
        );
        let open_url = link.url.clone();
        let name = match &link.heading {
            Some(heading) => format!("{} › {heading}", link.title),
            None => link.title.clone(),
        };
        let tooltip = if link.path.is_empty() { name.clone() } else { format!("{} › {name}", link.path) };

        let control = match (&link.retarget, link.can_remove) {
            (Some(target), _) => Some(
                div()
                    .id(SharedString::from(format!("task-link-change-{}", link.id)))
                    .test_support()
                    .flex_none()
                    .child(Self::relation_menu(
                        format!("task-link-type-{}", link.id),
                        tr(cx, link.relation.label_key()),
                        target.clone(),
                        Some(link.relation),
                        link.can_remove.then(|| link.id.clone()),
                        cx,
                    ))
                    .into_any_element(),
            ),
            // Its destination is gone: all that is left is to take it off.
            (None, true) => {
                let link_id = link.id.clone();
                Some(
                    div()
                        .id(SharedString::from(format!("task-link-remove-{}", link.id)))
                        .test_support()
                        .flex_none()
                        .child(
                            Button::new(SharedString::from(format!("task-link-remove-button-{}", link.id)))
                                .ghost()
                                .xsmall()
                                .label(tr(cx, "work:task.docLinks.remove"))
                                .on_click(cx.listener(move |this, _, window, cx| this.remove_link(link_id.clone(), window, cx))),
                        )
                        .into_any_element(),
                )
            }
            (None, false) => None,
        };

        let review = link.can_review.then(|| {
            let link_id = link.id.clone();
            section_action("task-link-review", tr(cx, "work:task.docLinks.review"), cx)
                .id(SharedString::from(format!("task-link-review-{}", link.id)))
                .on_click(cx.listener(move |this, _, window, cx| this.review_link(link_id.clone(), window, cx)))
                .test_support()
        });
        let notes: Vec<(SharedString, Hsla, String)> = [
            ("removed", danger, link.removed.clone()),
            ("changed", warning, link.changed.clone()),
            ("inherited", muted, link.inherited.clone()),
            ("reviewed", muted, link.reviewed.clone()),
        ]
        .into_iter()
        .filter_map(|(key, color, said)| said.map(|said| (SharedString::from(format!("task-link-{key}-{}", link.id)), color, said)))
        .collect();

        div()
            .id(SharedString::from(format!("task-link-{}", link.id)))
            .test_support()
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .border_1()
            .border_color(if link.changed.is_some() { warning.opacity(0.6) } else { border })
            .bg(soft.opacity(0.45))
            .leading_xs()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .id(SharedString::from(format!("task-link-open-{}", link.id)))
                            .aria_label(name.clone())
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .rounded(px(4.))
                            .when(!open_url.is_empty(), |this| {
                                this.cursor_pointer().hover(move |style| style.bg(hover)).on_click(move |_, _, cx| {
                                    Backend::core(cx).tasks().close();
                                    crate::links::open(&open_url, cx);
                                })
                            })
                            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                            .child(Icon::new(Lucide::FileText).size_3p5().flex_none().text_color(muted))
                            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(foreground).child(name)),
                    )
                    .children(control),
            )
            .when(!notes.is_empty(), |this| {
                this.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x_2()
                        .children(notes.into_iter().map(|(id, color, said)| div().id(id).text_color(color).child(said).test_support()))
                        .children(review),
                )
            })
    }

    fn render_link_picker(&self, sheet: &TaskSheet, client_reads: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, foreground, border, soft, hover, radius) =
            (theme.muted_foreground, theme.foreground, theme.border, theme.muted, crate::theme::ghost_hover(cx), theme.radius);
        let link_as = self.link_as;
        let untitled = tr(cx, "work:docs.untitled");

        // A mention lives in the description, which a client reads.
        let kinds: Vec<Option<LinkRelation>> =
            LinkRelation::ALL.into_iter().map(Some).chain((!client_reads).then_some(None)).collect();
        let kind_bar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .leading_xs()
            .child(div().text_color(muted).child(tr(cx, "work:task.docLinks.linkAs")))
            .children(kinds.into_iter().map(|kind| {
                let (id, label) = match kind {
                    Some(relation) => (format!("task-link-as-{}", relation.wire()), tr(cx, relation.label_key())),
                    None => ("task-link-as-mention".to_string(), tr(cx, "work:task.docLinks.mention")),
                };
                let button = Button::new(SharedString::from(format!("{id}-button")));
                let button = if kind == link_as { button.primary() } else { button.ghost() };
                div().id(SharedString::from(id.clone())).test_support().child(
                    button
                        .xsmall()
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.link_as = kind;
                            this.section_step = None;
                            cx.notify();
                        })),
                )
            }));

        let row = |id: String, title: String, side: String, indent: f32| {
            div()
                .id(SharedString::from(id))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .pl(px(8. + indent))
                .pr_2()
                .py_1()
                .rounded(px(4.))
                .leading_sm()
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .child(div().min_w_0().truncate().text_color(foreground).child(title))
                .when(!side.is_empty(), |this| {
                    this.child(div().flex_none().max_w(px(180.)).truncate().leading_xs().text_color(muted).child(side))
                })
        };
        let list_of = |id: &'static str| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .max_h(px(220.))
                .overflow_y_scroll()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .bg(soft.opacity(0.35))
                .p_1()
        };

        let body = if let (Some((hit, sections)), Some(relation)) = (&self.section_step, link_as) {
            let title = if hit.title.trim().is_empty() { untitled.clone() } else { hit.title.clone() };
            let ask = cac_core::text_with(locale(cx), "work:task.docLinks.chooseSection", &[("title", &title)]);
            let page = hit.id.clone();
            let top = sections.iter().map(|section| section.level).min().unwrap_or(1);
            let whole = row("task-link-whole-page".into(), tr(cx, "work:task.docLinks.wholePage"), String::new(), 0.)
                .test_support()
                .on_click(cx.listener(move |this, _, window, cx| this.set_link(DocLinkTarget::Page { id: page.clone() }, relation, window, cx)));
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().leading_xs().text_color(muted).child(ask))
                .child(list_of("task-link-sections").child(whole).children(sections.iter().map(|section: &DocSection| {
                    let id = section.id.clone();
                    row(
                        format!("task-link-section-{}", section.id),
                        section.heading.clone(),
                        String::new(),
                        f32::from(section.level.saturating_sub(top)) * 14.,
                    )
                    .test_support()
                    .on_click(cx.listener(move |this, _, window, cx| this.set_link(DocLinkTarget::Section { id: id.clone() }, relation, window, cx)))
                })))
                .into_any_element()
        } else {
            // Mentioning a page twice says nothing; a typed link may point at
            // another section of a page already linked.
            let hits: Vec<DocPageHit> = self
                .page_hits
                .iter()
                .filter(|hit| link_as.is_some() || !sheet.doc_pages.iter().any(|linked| linked.page_id == hit.id))
                .cloned()
                .collect();
            if !hits.is_empty() {
                list_of("task-doc-page-hits")
                    .children(hits.into_iter().map(|hit| {
                        let title = if hit.title.trim().is_empty() { untitled.clone() } else { hit.title.clone() };
                        row(format!("task-doc-page-hit-{}", hit.id), title, hit.path.clone(), 0.)
                            .test_support()
                            .on_click(cx.listener(move |this, _, window, cx| match this.link_as {
                                Some(relation) => this.pick_page(hit.clone(), relation, window, cx),
                                None => this.link_doc_page(hit.clone(), window, cx),
                            }))
                    }))
                    .into_any_element()
            } else if self.page_search_answered && !self.page_searching {
                div()
                    .id("task-doc-page-empty")
                    .test_support()
                    .px_2()
                    .py_1()
                    .leading_xs()
                    .text_color(muted)
                    .child(tr(cx, "work:task.docPages.noMatches"))
                    .into_any_element()
            } else {
                div().into_any_element()
            }
        };

        div()
            .id("task-doc-page-picker")
            .test_support()
            .flex()
            .flex_col()
            .gap_1p5()
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                this.cancel_linking_page(window, cx);
                cx.stop_propagation();
            }))
            .child(kind_bar)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(div().id("task-doc-page-search").flex_1().min_w_0().child(Input::new(&self.page_search)).test_support())
                    .child(
                        Button::new("task-doc-page-picker-cancel")
                            .ghost()
                            .xsmall()
                            .h_7()
                            .px_2p5()
                            .label(tr(cx, "work:task.cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.cancel_linking_page(window, cx))),
                    ),
            )
            .child(body)
    }

    fn render_doc_page_chip(&self, page: &SheetDocPage, can_type: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, foreground, border, soft, hover) =
            (theme.muted_foreground, theme.foreground, theme.border, theme.muted, crate::theme::ghost_hover(cx));
        let tooltip = if page.path.is_empty() { page.title.clone() } else { format!("{} › {}", page.path, page.title) };
        let open_url = page.url.clone();
        let page_id = page.page_id.clone();
        let unlink_hint = cac_core::text_with(locale(cx), "work:task.docPages.unlink", &[("title", &page.title)]);
        let change = can_type.then(|| {
            div()
                .id(SharedString::from(format!("task-doc-page-change-{}", page.page_id)))
                .test_support()
                .flex_none()
                .child(Self::relation_menu(
                    format!("task-doc-page-type-{}", page.page_id),
                    tr(cx, "work:task.docLinks.change"),
                    DocLinkTarget::Page { id: page.page_id.clone() },
                    None,
                    None,
                    cx,
                ))
        });
        div()
            .id(SharedString::from(format!("task-doc-page-{}", page.page_id)))
            .test_support()
            .flex()
            .items_center()
            .gap_1()
            .max_w_full()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .bg(soft.opacity(0.45))
            .leading_xs()
            .child(
                div()
                    .id(SharedString::from(format!("task-doc-page-open-{}", page.page_id)))
                    .aria_label(page.title.clone())
                    .test_support()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .rounded(px(4.))
                    .when(!open_url.is_empty(), |this| {
                        this.cursor_pointer().hover(move |style| style.bg(hover)).on_click(move |_, _, cx| {
                            Backend::core(cx).tasks().close();
                            crate::links::open(&open_url, cx);
                        })
                    })
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                    .child(Icon::new(Lucide::FileText).size_3p5().flex_none().text_color(muted))
                    .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(foreground).child(page.title.clone()))
                    .when(!page.path.is_empty(), |this| {
                        this.child(div().min_w_0().truncate().text_color(muted).child(format!("· {}", page.path)))
                    }),
            )
            .children(change)
            .when(page.removable, |this| {
                this.child(
                    div()
                        .id(SharedString::from(format!("task-doc-page-remove-{}", page.page_id)))
                        .test_support()
                        .flex_none()
                        .p_0p5()
                        .rounded(px(4.))
                        .text_color(muted)
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover).text_color(foreground))
                        .on_click(cx.listener(move |this, _, window, cx| this.unlink_doc_page(page_id.clone(), window, cx)))
                        .child(Icon::new(Lucide::X).size_3())
                        .tooltip(move |window, cx| Tooltip::new(unlink_hint.clone()).build(window, cx)),
                )
            })
    }
}
