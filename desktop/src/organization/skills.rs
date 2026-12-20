//! Organization Skills catalog, inspector, and editor (`OrgSkills.tsx`, `OrgSkillDialog.tsx`).
//!
//! Viewers can browse, search, filter by scope, inspect rendered `SKILL.md`,
//! inspect resolved decisions and supporting files, and browse version history.
//! Members, admins, and platform superadmins can create skills, publish new
//! versions, toggle enabled state, and delete with confirmation.

use std::collections::HashMap;
use std::time::Duration;

use cac_core::{
    date_with_year, filter_org_skills, slugify_skill_name, text_with, validate_skill_input,
    OrgSkillDecisionCandidate, OrgSkillDetail, OrgSkillFile, OrgSkillInput, OrgSkillSummary,
    Organization,
};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::pickers::{choice_chip, Choice};
use super::OrgView;
use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

const DECISION_SEARCH_DEBOUNCE: Duration = Duration::from_millis(200);

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum SkillDetailTab {
    #[default]
    Rendered,
    Parts,
    History,
}

struct SkillFileDraft {
    path: Entity<InputState>,
    content: Entity<TextareaState>,
}

pub(super) struct SkillDialog {
    editing_id: Option<String>,
    name: Entity<InputState>,
    slug: Entity<InputState>,
    slug_edited: bool,
    description: Entity<TextareaState>,
    body: Entity<TextareaState>,
    space_id: String,
    enabled: bool,
    decision_ids: Vec<String>,
    decision_titles: HashMap<String, String>,
    decision_query: Entity<InputState>,
    decision_hits: Vec<OrgSkillDecisionCandidate>,
    decision_search_turn: u64,
    manual_decision_id: Entity<InputState>,
    files: Vec<SkillFileDraft>,
    change_note: Entity<InputState>,
    saving: bool,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

pub(super) struct SkillsTab {
    search: Entity<InputState>,
    space_filter: String,
    detail_tab: SkillDetailTab,
    asked_org: Option<String>,
    last_loaded_detail_key: Option<(String, Option<i64>)>,
    dialog: Option<SkillDialog>,
    _search_subscription: Subscription,
}

impl SkillsTab {
    pub(super) fn new(window: &mut Window, cx: &mut Context<OrgView>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "org:skills.searchPlaceholder")));
        let subscription = cx.subscribe_in(&search, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            search,
            space_filter: String::new(),
            detail_tab: SkillDetailTab::Rendered,
            asked_org: None,
            last_loaded_detail_key: None,
            dialog: None,
            _search_subscription: subscription,
        }
    }

    pub(super) fn reset_for_org(&mut self, window: &mut Window, cx: &mut Context<OrgView>) {
        self.search.update(cx, |input, cx| input.set_value(String::new(), window, cx));
        self.space_filter.clear();
        self.detail_tab = SkillDetailTab::Rendered;
        self.asked_org = None;
        self.last_loaded_detail_key = None;
        self.dialog = None;
    }
}

impl OrgView {
    pub(super) fn load_skills(&mut self, cx: &mut Context<Self>) {
        let Some((org, _)) = Self::current(cx) else { return };
        self.skills.asked_org = Some(org.id.clone());
        self.skills.last_loaded_detail_key = None;
        let org_id = org.id.clone();
        let asked_for = self.loaded_for.clone();
        let answer = Backend::ask(cx, move |core| async move { core.org_skills().list(&org_id).await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                if this.loaded_for != asked_for {
                    return;
                }
                if let Err(error) = result {
                    let text = error_text(cx, &error, "org:errLoad");
                    this.say(text, true, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn load_skill_detail(&mut self, slug_or_id: String, version: Option<i64>, cx: &mut Context<Self>) {
        let Some((org, _)) = Self::current(cx) else { return };
        self.skills.last_loaded_detail_key = Some((slug_or_id.clone(), version));
        let org_id = org.id.clone();
        let asked_for = self.loaded_for.clone();
        let answer = Backend::ask(cx, move |core| async move { core.org_skills().load_detail(&org_id, &slug_or_id, version).await });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                if this.loaded_for != asked_for {
                    return;
                }
                if let Err(error) = result {
                    let text = error_text(cx, &error, "org:skills.errLoadDetail");
                    this.say(text, true, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn toggle_skill_enabled(&mut self, skill: &OrgSkillDetail, cx: &mut Context<Self>) {
        let Some((org, _)) = Self::current(cx) else { return };
        let (org_id, skill_id, next_enabled) = (org.id.clone(), skill.id.clone(), !skill.enabled);
        self.act_with(
            move |core| async move { core.org_skills().set_enabled(&org_id, &skill_id, next_enabled).await },
            |this, updated, cx| {
                let key = if updated.enabled { "org:skills.enabledToast" } else { "org:skills.disabledToast" };
                this.say(tr(cx, key), false, cx);
            },
            "org:skills.errSave",
            cx,
        );
    }

    fn ask_delete_skill(&mut self, skill: OrgSkillDetail, window: &mut Window, cx: &mut Context<Self>) {
        let lang = locale(cx);
        let title = text_with(lang, "org:skills.deleteTitle", &[("name", &skill.name)]);
        let body = text_with(lang, "org:skills.deleteBody", &[("slug", &skill.slug)]);
        let (confirm, cancel) = (tr(cx, "org:delete"), tr(cx, "org:cancel"));
        let answer = window.prompt(PromptLevel::Warning, &title, Some(&body), &[confirm.as_str(), cancel.as_str()], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            this.update(cx, |this, cx| {
                let Some((org, _)) = Self::current(cx) else { return };
                let (org_id, skill_id) = (org.id.clone(), skill.id.clone());
                this.act(
                    move |core| async move { core.org_skills().delete(&org_id, &skill_id).await },
                    |this, cx| {
                        this.skills.last_loaded_detail_key = None;
                        let text = tr(cx, "org:skills.deletedToast");
                        this.say(text, false, cx);
                    },
                    "org:skills.errDelete",
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    fn open_skill_dialog(&mut self, initial: Option<&OrgSkillDetail>, window: &mut Window, cx: &mut Context<Self>) {
        let prefill = initial.map(OrgSkillInput::from_detail).unwrap_or_default();
        let is_editing = initial.is_some();

        let input_with = |value: String, placeholder: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                if !value.is_empty() {
                    state.set_value(value, window, cx);
                }
                state
            })
        };
        let textarea_with = |value: String, placeholder: String, min_rows: usize, max_rows: usize, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut state = TextareaState::new(window, cx).placeholder(placeholder).auto_grow(min_rows, max_rows);
                if !value.is_empty() {
                    state.set_value(value, window, cx);
                }
                state
            })
        };

        let name = input_with(prefill.name.clone(), tr(cx, "org:skills.namePlaceholder"), window, cx);
        let slug = input_with(prefill.slug.clone(), tr(cx, "org:skills.slugPlaceholder"), window, cx);
        let description = textarea_with(prefill.description.clone(), tr(cx, "org:skills.descriptionPlaceholder"), 2, 5, window, cx);
        let body = textarea_with(prefill.body.clone(), tr(cx, "org:skills.bodyPlaceholder"), 6, 14, window, cx);
        let decision_query = input_with(String::new(), tr(cx, "org:skills.searchDecisionsPlaceholder"), window, cx);
        let manual_decision_id = input_with(String::new(), tr(cx, "org:skills.decisionIdPlaceholder"), window, cx);
        let change_note = input_with(String::new(), tr(cx, "org:skills.changeNotePlaceholder"), window, cx);

        let mut decision_titles = HashMap::new();
        if let Some(detail) = initial {
            for d in &detail.resolved_decisions {
                decision_titles.insert(d.id.clone(), d.title.clone());
                if let Some(from) = &d.resolved_from_id {
                    decision_titles.insert(from.clone(), d.title.clone());
                }
            }
        }

        let files = prefill
            .files
            .iter()
            .map(|f| SkillFileDraft {
                path: input_with(f.path.clone(), tr(cx, "org:skills.filePathPlaceholder"), window, cx),
                content: textarea_with(f.content.clone(), tr(cx, "org:skills.fileContentPlaceholder"), 3, 8, window, cx),
            })
            .collect();

        name.update(cx, |input, cx| input.focus(window, cx));

        let on_name = cx.subscribe_in(&name, window, |this, input, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).value().to_string();
                let slug_to_set = this.skills.dialog.as_ref().and_then(|d| {
                    (d.editing_id.is_none() && !d.slug_edited).then(|| (d.slug.clone(), slugify_skill_name(&value)))
                });
                if let Some((slug_entity, next_slug)) = slug_to_set {
                    slug_entity.update(cx, |s, cx| s.set_value(next_slug, window, cx));
                }
                cx.notify();
            }
        });
        let on_slug = cx.subscribe_in(&slug, window, |this, input, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                let raw = input.read(cx).value().to_string();
                let lower = raw.to_ascii_lowercase();
                if let Some(dialog) = this.skills.dialog.as_mut() {
                    if dialog.editing_id.is_none() {
                        dialog.slug_edited = true;
                    }
                }
                if lower != raw {
                    input.update(cx, |s, cx| s.set_value(lower, window, cx));
                }
                cx.notify();
            }
        });
        let on_decision_query = cx.subscribe_in(&decision_query, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.schedule_decision_search(cx);
            }
        });

        self.skills.dialog = Some(SkillDialog {
            editing_id: initial.map(|d| d.id.clone()),
            name,
            slug,
            slug_edited: is_editing,
            description,
            body,
            space_id: prefill.space_id,
            enabled: prefill.enabled,
            decision_ids: prefill.decision_ids,
            decision_titles,
            decision_query,
            decision_hits: Vec::new(),
            decision_search_turn: 0,
            manual_decision_id,
            files,
            change_note,
            saving: false,
            error: None,
            _subscriptions: vec![on_name, on_slug, on_decision_query],
        });
        self.notice = None;
        cx.notify();
    }

    fn schedule_decision_search(&mut self, cx: &mut Context<Self>) {
        let Some((org, _)) = Self::current(cx) else { return };
        let Some(dialog) = self.skills.dialog.as_mut() else { return };
        dialog.decision_search_turn += 1;
        let turn = dialog.decision_search_turn;
        let query = dialog.decision_query.read(cx).value().trim().to_string();
        if query.chars().count() < cac_core::SEARCH_MIN_CHARS {
            dialog.decision_hits.clear();
            cx.notify();
            return;
        }
        let org_id = org.id.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DECISION_SEARCH_DEBOUNCE).await;
            let Ok(still_current) = this.update(cx, |this, _| {
                this.skills.dialog.as_ref().is_some_and(|d| d.decision_search_turn == turn)
            }) else {
                return;
            };
            if !still_current {
                return;
            }
            let answer = cx.update(|cx| Backend::ask(cx, move |core| async move { core.org_skills().search_decisions(&org_id, &query).await }));
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                if let Some(dialog) = this.skills.dialog.as_mut().filter(|d| d.decision_search_turn == turn) {
                    dialog.decision_hits = result.unwrap_or_default();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn add_skill_decision(&mut self, id: String, title: Option<String>, cx: &mut Context<Self>) {
        let clean = id.trim().to_string();
        if clean.is_empty() {
            return;
        }
        if let Some(dialog) = self.skills.dialog.as_mut() {
            if !dialog.decision_ids.contains(&clean) {
                dialog.decision_ids.push(clean.clone());
            }
            if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
                dialog.decision_titles.insert(clean, title);
            }
        }
        cx.notify();
    }

    fn remove_skill_decision(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(dialog) = self.skills.dialog.as_mut() {
            dialog.decision_ids.retain(|item| item != id);
        }
        cx.notify();
    }

    fn add_skill_file_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(tr(cx, "org:skills.filePathPlaceholder"));
            state.set_value("references/notes.md", window, cx);
            state
        });
        let content = cx.new(|cx| TextareaState::new(window, cx).placeholder(tr(cx, "org:skills.fileContentPlaceholder")).auto_grow(3, 8));
        if let Some(dialog) = self.skills.dialog.as_mut() {
            dialog.files.push(SkillFileDraft { path, content });
        }
        cx.notify();
    }

    fn remove_skill_file_row(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(dialog) = self.skills.dialog.as_mut() {
            if index < dialog.files.len() {
                dialog.files.remove(index);
            }
        }
        cx.notify();
    }

    fn submit_skill_dialog(&mut self, cx: &mut Context<Self>) {
        let Some((org, _)) = Self::current(cx) else { return };
        let Some(dialog) = self.skills.dialog.as_ref() else { return };
        if dialog.saving {
            return;
        }
        let is_create = dialog.editing_id.is_none();
        let input = OrgSkillInput {
            slug: dialog.slug.read(cx).value().trim().to_string(),
            name: dialog.name.read(cx).value().to_string(),
            description: dialog.description.read(cx).value().to_string(),
            body: dialog.body.read(cx).value().to_string(),
            space_id: dialog.space_id.clone(),
            decision_ids: dialog.decision_ids.clone(),
            files: dialog
                .files
                .iter()
                .map(|f| OrgSkillFile {
                    path: f.path.read(cx).value().to_string(),
                    content: f.content.read(cx).value().to_string(),
                })
                .collect(),
            enabled: dialog.enabled,
            change_note: dialog.change_note.read(cx).value().to_string(),
        };

        if let Err(err_key) = validate_skill_input(&input, is_create) {
            if let Some(dialog) = self.skills.dialog.as_mut() {
                dialog.error = Some(tr(cx, err_key));
            }
            cx.notify();
            return;
        }

        let editing_id = dialog.editing_id.clone();
        if let Some(dialog) = self.skills.dialog.as_mut() {
            dialog.saving = true;
            dialog.error = None;
        }
        cx.notify();

        let org_id = org.id.clone();
        let asked_for = self.loaded_for.clone();
        let answer = Backend::ask(cx, move |core| async move {
            match editing_id {
                Some(id) => core.org_skills().update_skill(&org_id, &id, &input).await,
                None => core.org_skills().create(&org_id, &input).await,
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                if this.loaded_for != asked_for {
                    return;
                }
                match result {
                    Ok(saved) => {
                        this.skills.last_loaded_detail_key = Some((saved.slug.clone(), None));
                        this.skills.dialog = None;
                        let key = if is_create { "org:skills.created" } else { "org:skills.updated" };
                        this.say(tr(cx, key), false, cx);
                    }
                    Err(error) => {
                        if let Some(dialog) = this.skills.dialog.as_mut() {
                            dialog.saving = false;
                            dialog.error = Some(error_text(cx, &error, "org:skills.errSave"));
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn render_skill_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.skills.dialog.as_ref()?;
        let is_editing = dialog.editing_id.is_some();
        let theme = cx.theme();
        let (background, foreground, muted, border, danger, chip, mono) = (
            theme.background,
            theme.foreground,
            theme.muted_foreground,
            theme.border,
            theme.danger,
            theme.muted,
            theme.mono_font_family.clone(),
        );
        let spaces = Self::current_spaces(cx).unwrap_or_default();
        let scope_label = if dialog.space_id.is_empty() {
            tr(cx, "org:skills.orgWide")
        } else {
            spaces
                .iter()
                .find(|sp| sp.id == dialog.space_id)
                .map(|sp| sp.name.clone())
                .unwrap_or_else(|| tr(cx, "org:skills.spaceScoped"))
        };
        let mut scope_choices = vec![Choice::option("", tr(cx, "org:skills.orgWide"))];
        scope_choices.extend(spaces.iter().map(|sp| Choice::option(sp.id.clone(), sp.name.clone())));
        let view = cx.entity().downgrade();
        let scope_picker = choice_chip(
            "org-skill-field-scope",
            scope_label,
            scope_choices,
            dialog.space_id.clone(),
            false,
            move |value, _, cx| {
                view.update(cx, |this, cx| {
                    if let Some(dialog) = this.skills.dialog.as_mut() {
                        dialog.space_id = value;
                    }
                    cx.notify();
                })
                .ok();
            },
        );

        let label = |key: &str, cx: &App| div().leading_xs().font_weight(FontWeight::MEDIUM).text_color(muted).child(tr(cx, key));

        let decision_chips = (!dialog.decision_ids.is_empty()).then(|| {
            div().flex().flex_wrap().gap_1p5().children(dialog.decision_ids.iter().map(|id| {
                let title = dialog.decision_titles.get(id).cloned();
                let chip_label = match title {
                    Some(t) => {
                        let short: String = id.chars().take(8).collect();
                        format!("{t} ({short})")
                    }
                    None => id.clone(),
                };
                let remove_id = id.clone();
                div()
                    .id(SharedString::from(format!("org-skill-decision-chip-{id}")))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_0p5()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(border)
                    .bg(chip.opacity(0.5))
                    .leading_xs()
                    .child(div().max_w(px(220.)).truncate().child(chip_label))
                    .child(
                        Button::new(SharedString::from(format!("org-skill-decision-remove-{id}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Lucide::X))
                            .tooltip(tr(cx, "org:skills.removeDecision"))
                            .on_click(cx.listener(move |this, _, _, cx| this.remove_skill_decision(&remove_id, cx))),
                    )
                    .test_support()
            }))
        });

        let decision_hits = (!dialog.decision_hits.is_empty()).then(|| {
            div()
                .id("org-skill-decision-hits")
                .max_h(px(140.))
                .overflow_y_scroll()
                .rounded(px(6.))
                .border_1()
                .border_color(border)
                .flex()
                .flex_col()
                .children(dialog.decision_hits.iter().map(|hit| {
                    let hit_id = hit.id.clone();
                    let hit_title = hit.title.clone();
                    div()
                        .id(SharedString::from(format!("org-skill-decision-hit-{hit_id}")))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2p5()
                        .py_1p5()
                        .border_b_1()
                        .border_color(border.opacity(0.5))
                        .leading_xs()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(div().font_weight(FontWeight::MEDIUM).truncate().child(hit.title.clone()))
                                .children(hit.place.clone().filter(|p| !p.is_empty()).map(|p| div().text_color(muted).truncate().child(p))),
                        )
                        .child(
                            Button::new(SharedString::from(format!("org-skill-decision-hit-add-{hit_id}")))
                                .ghost()
                                .small()
                                .label(tr(cx, "org:skills.add"))
                                .on_click(cx.listener(move |this, _, _, cx| this.add_skill_decision(hit_id.clone(), Some(hit_title.clone()), cx))),
                        )
                        .test_support()
                }))
                .test_support()
        });

        let files_body: AnyElement = if dialog.files.is_empty() {
            div().leading_xs().text_color(muted).child(tr(cx, "org:skills.noFilesHint")).into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(dialog.files.iter().enumerate().map(|(idx, file)| {
                    div()
                        .id(SharedString::from(format!("org-skill-file-row-{idx}")))
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .p_2()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(border)
                        .bg(chip.opacity(0.25))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().min_w_0().font_family(mono.clone()).child(Input::new(&file.path).id(SharedString::from(format!("org-skill-file-path-{idx}")))))
                                .child(
                                    Button::new(SharedString::from(format!("org-skill-file-remove-{idx}")))
                                        .ghost()
                                        .small()
                                        .text_color(danger)
                                        .icon(Icon::new(Lucide::Trash))
                                        .tooltip(tr(cx, "org:skills.removeFile"))
                                        .on_click(cx.listener(move |this, _, _, cx| this.remove_skill_file_row(idx, cx))),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("org-skill-file-content-{idx}")))
                                .font_family(mono.clone())
                                .child(Textarea::new(&file.content))
                                .test_support(),
                        )
                        .test_support()
                }))
                .into_any_element()
        };

        let manual_input = dialog.manual_decision_id.clone();
        let error_banner = dialog.error.clone().map(|err| {
            div()
                .id("org-skill-dialog-error")
                .px_3()
                .py_2()
                .rounded(px(8.))
                .border_1()
                .border_color(danger.opacity(0.4))
                .leading_xs()
                .text_color(danger)
                .aria_label(err.clone())
                .child(err)
                .test_support()
        });

        let max_card_h = (window.viewport_size().height - px(48.)).max(px(360.));
        let scroll_body = div()
            .id("org-skill-dialog-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .pr_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(label("org:skills.fieldName", cx))
                            .child(Input::new(&dialog.name).id("org-skill-field-name")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(label("org:skills.fieldSlug", cx))
                            .child(div().font_family(mono.clone()).child(Input::new(&dialog.slug).id("org-skill-field-slug").disabled(is_editing))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap_4()
                    .child(div().flex().flex_col().gap_1().child(label("org:skills.fieldScope", cx)).child(scope_picker))
                    .child(
                        div().pb_1().child(
                            Checkbox::new("org-skill-field-enabled")
                                .checked(dialog.enabled)
                                .label(tr(cx, "org:skills.fieldEnabled"))
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    if let Some(dialog) = this.skills.dialog.as_mut() {
                                        dialog.enabled = *checked;
                                    }
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(label("org:skills.fieldDescription", cx))
                    .child(div().id("org-skill-field-description").child(Textarea::new(&dialog.description)).test_support()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(label("org:skills.fieldBody", cx))
                    .child(div().id("org-skill-field-body").font_family(mono.clone()).child(Textarea::new(&dialog.body)).test_support()),
            )
            .child(
                div()
                    .id("org-skill-decisions-section")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .child(div().leading_xs().font_weight(FontWeight::MEDIUM).child(tr(cx, "org:skills.fieldDecisions")))
                    .children(decision_chips)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .child(div().flex_1().min_w(px(200.)).child(Input::new(&dialog.decision_query).id("org-skill-decision-search")))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(div().flex_1().min_w_0().font_family(mono.clone()).child(Input::new(&dialog.manual_decision_id).id("org-skill-decision-manual")))
                                    .child(
                                        Button::new("org-skill-decision-add-manual")
                                            .outline()
                                            .small()
                                            .label(tr(cx, "org:skills.add"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                let id = manual_input.read(cx).value().to_string();
                                                this.add_skill_decision(id, None, cx);
                                                manual_input.update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                            })),
                                    ),
                            ),
                    )
                    .children(decision_hits),
            )
            .child(
                div()
                    .id("org-skill-files-section")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().leading_xs().font_weight(FontWeight::MEDIUM).child(tr(cx, "org:skills.fieldFiles")))
                            .child(
                                Button::new("org-skill-file-add")
                                    .outline()
                                    .small()
                                    .icon(Icon::new(Lucide::Plus))
                                    .label(tr(cx, "org:skills.addFile"))
                                    .on_click(cx.listener(|this, _, window, cx| this.add_skill_file_row(window, cx))),
                            ),
                    )
                    .child(files_body),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(label("org:skills.fieldChangeNote", cx))
                    .child(Input::new(&dialog.change_note).id("org-skill-field-change-note")),
            )
            .test_support();

        let card = div()
            .id("org-skill-dialog")
            .w_full()
            .max_w(px(672.))
            .max_h(max_card_h)
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .rounded(px(14.))
            .border_1()
            .border_color(foreground.opacity(0.1))
            .bg(background)
            .shadow_2xl()
            .leading_sm()
            .text_color(foreground)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.skills.dialog = None;
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .text_size(rems(1.05))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr(cx, if is_editing { "org:skills.editTitle" } else { "org:skills.createTitle" })),
            )
            .child(scroll_body)
            .children(error_banner)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("org-skill-dialog-cancel").outline().small().label(tr(cx, "org:cancel")).on_click(cx.listener(|this, _, _, cx| {
                        this.skills.dialog = None;
                        cx.notify();
                    })))
                    .child(
                        Button::new("org-skill-dialog-submit")
                            .primary()
                            .small()
                            .label(if dialog.saving {
                                tr(cx, "org:skills.saving")
                            } else if is_editing {
                                tr(cx, "org:skills.save")
                            } else {
                                tr(cx, "org:create")
                            })
                            .disabled(dialog.saving)
                            .on_click(cx.listener(|this, _, _, cx| this.submit_skill_dialog(cx))),
                    ),
            )
            .test_support();

        Some(crate::platform::veil("org-skill-dialog-veil", card, window).into_any_element())
    }

    pub(super) fn render_skills(&mut self, org: &Organization, can_write: bool, cx: &mut Context<Self>) -> AnyElement {
        if !can_write {
            self.skills.dialog = None;
        }
        let raw_state = Backend::snapshot(cx).read(cx).org_skills.clone();
        let same_org = raw_state.org_id.as_deref() == Some(org.id.as_str());
        let state = if same_org {
            raw_state
        } else {
            cac_core::OrgSkillsState { org_id: Some(org.id.clone()), loading: true, ..Default::default() }
        };
        if !same_org && self.skills.asked_org.as_deref() != Some(org.id.as_str()) {
            self.load_skills(cx);
        } else if same_org && !state.detail_loading && state.detail_error.is_none() {
            if let Some(slug) = state.selected_slug.as_deref() {
                let desired = (slug.to_string(), state.selected_version);
                let detail_matches = state.detail.as_ref().is_some_and(|d| {
                    d.slug == slug && state.selected_version.map_or(d.effective_version == d.version, |v| d.effective_version == v)
                });
                if !detail_matches && self.skills.last_loaded_detail_key.as_ref() != Some(&desired) {
                    self.load_skill_detail(slug.to_string(), state.selected_version, cx);
                }
            }
        }

        let theme = cx.theme().clone();
        let (border, muted, primary, danger, secondary, secondary_fg, card_bg, hover_border, mono) = (
            theme.border,
            theme.muted_foreground,
            theme.primary,
            theme.danger,
            theme.secondary,
            theme.secondary_foreground,
            theme.group_box,
            theme.foreground.opacity(0.25),
            theme.mono_font_family.clone(),
        );
        let lang = locale(cx);
        let spaces = Self::current_spaces(cx).unwrap_or_default();
        let space_names: HashMap<String, String> = spaces.iter().map(|sp| (sp.id.clone(), sp.name.clone())).collect();

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(div().flex_1().min_w(px(240.)).leading_xs().text_color(muted).child(tr(cx, "org:skills.lead")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("org-skills-refresh")
                            .ghost()
                            .small()
                            .icon(Icon::new(Lucide::RotateCw))
                            .tooltip(tr(cx, "org:skills.refresh"))
                            .disabled(state.loading)
                            .on_click(cx.listener(|this, _, _, cx| this.load_skills(cx))),
                    )
                    .when(can_write, |row| {
                        row.child(
                            Button::new("org-skills-new")
                                .primary()
                                .small()
                                .icon(Icon::new(Lucide::Plus))
                                .label(tr(cx, "org:skills.newSkill"))
                                .on_click(cx.listener(|this, _, window, cx| this.open_skill_dialog(None, window, cx))),
                        )
                    }),
            );

        let scope_label = match self.skills.space_filter.as_str() {
            "" => tr(cx, "org:skills.allSpaces"),
            "__org__" => tr(cx, "org:skills.orgWide"),
            id => space_names.get(id).cloned().unwrap_or_else(|| tr(cx, "org:skills.spaceScoped")),
        };
        let mut scope_choices = vec![
            Choice::option("", tr(cx, "org:skills.allSpaces")),
            Choice::option("__org__", tr(cx, "org:skills.orgWide")),
        ];
        scope_choices.extend(spaces.iter().map(|sp| Choice::option(sp.id.clone(), sp.name.clone())));
        let view = cx.entity().downgrade();
        let scope_filter = choice_chip(
            "org-skills-scope-filter",
            scope_label,
            scope_choices,
            self.skills.space_filter.clone(),
            false,
            move |value, _, cx| {
                view.update(cx, |this, cx| {
                    this.skills.space_filter = value;
                    cx.notify();
                })
                .ok();
            },
        );

        let filters = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .w(px(300.))
                    .max_w_full()
                    .child(Input::new(&self.skills.search).id("org-skills-search").cleanable(true).prefix(Icon::new(IconName::Search).size_3p5().text_color(muted))),
            )
            .child(scope_filter);

        let query = self.skills.search.read(cx).value().to_string();
        let visible_skills: Vec<OrgSkillSummary> = filter_org_skills(&state.skills, &query, &self.skills.space_filter);

        let content: AnyElement = if let Some(err) = state.error.as_ref().filter(|_| state.skills.is_empty()) {
            div()
                .id("org-skills-error")
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .p_4()
                .rounded(px(12.))
                .border_1()
                .border_color(danger.opacity(0.4))
                .bg(card_bg)
                .child(div().text_color(danger).child(err.clone()))
                .child(Button::new("org-skills-retry").outline().small().label(tr(cx, "org:skills.retry")).on_click(cx.listener(|this, _, _, cx| this.load_skills(cx))))
                .test_support()
                .into_any_element()
        } else if state.loading && state.skills.is_empty() {
            div()
                .id("org-skills-loading")
                .py_8()
                .rounded(px(12.))
                .border_1()
                .border_color(border)
                .bg(card_bg)
                .text_center()
                .text_color(muted)
                .child(tr(cx, "common:servers.loading"))
                .test_support()
                .into_any_element()
        } else if visible_skills.is_empty() {
            div()
                .id("org-skills-empty")
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .px_4()
                .py_10()
                .rounded(px(12.))
                .border_1()
                .border_dashed()
                .border_color(border)
                .text_center()
                .child(Icon::new(Lucide::Zap).size_6().text_color(muted))
                .child(div().font_weight(FontWeight::MEDIUM).child(tr(cx, "org:skills.emptyTitle")))
                .child(div().max_w(px(440.)).leading_xs().text_color(muted).child(tr(cx, "org:skills.emptyBody")))
                .test_support()
                .into_any_element()
        } else {
            let list_column = div()
                .id("org-skills-list")
                .w(px(320.))
                .max_w_full()
                .flex()
                .flex_col()
                .gap_2()
                .children(visible_skills.iter().map(|sk| {
                    let active = state.selected_slug.as_deref() == Some(sk.slug.as_str());
                    let scope_text = if sk.space_id.is_empty() {
                        tr(cx, "org:skills.orgWide")
                    } else {
                        space_names.get(&sk.space_id).cloned().unwrap_or_else(|| tr(cx, "org:skills.spaceScoped"))
                    };
                    let status_label = tr(cx, if sk.enabled { "org:skills.enabled" } else { "org:skills.disabled" });
                    let decisions_label = text_with(lang, "org:skills.decisionCount", &[("count", &sk.decision_ids.len().to_string())]);
                    let files_label = text_with(lang, "org:skills.fileCount", &[("count", &sk.file_count.to_string())]);
                    let slug_to_select = sk.slug.clone();
                    div()
                        .id(SharedString::from(format!("org-skill-card-{}", sk.slug)))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_3()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(if active { primary } else { border })
                        .bg(card_bg)
                        .cursor_pointer()
                        .when(!active, |el| el.hover(move |style| style.border_color(hover_border)))
                        .on_click(cx.listener(move |this, _, _, cx| this.load_skill_detail(slug_to_select.clone(), None, cx)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(sk.name.clone()))
                                .child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(4.))
                                        .bg(secondary)
                                        .text_color(secondary_fg)
                                        .font_family(mono.clone())
                                        .text_size(px(11.))
                                        .child(format!("v{}", sk.version)),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("org-skill-status-{}", sk.slug)))
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(if sk.enabled { border } else { danger.opacity(0.5) })
                                        .text_color(if sk.enabled { muted } else { danger })
                                        .text_size(px(11.))
                                        .aria_label(status_label.clone())
                                        .child(status_label)
                                        .test_support(),
                                ),
                        )
                        .child(div().truncate().font_family(mono.clone()).text_size(px(11.)).text_color(muted).child(sk.slug.clone()))
                        .child(div().leading_xs().text_color(muted).child(sk.description.clone()))
                        .child(
                            div()
                                .mt_1()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1p5()
                                .text_size(px(11.))
                                .text_color(muted)
                                .child(scope_text)
                                .child("·")
                                .child(decisions_label)
                                .child("·")
                                .child(files_label),
                        )
                        .test_support()
                }))
                .test_support();

            let detail_column = self.render_skill_detail_pane(&state, can_write, &theme, cx);

            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap_4()
                .child(list_column)
                .child(detail_column)
                .into_any_element()
        };

        div()
            .id("org-skills-tab")
            .flex()
            .flex_col()
            .gap_4()
            .child(header)
            .child(filters)
            .child(content)
            .test_support()
            .into_any_element()
    }

    fn render_skill_detail_pane(&mut self, state: &cac_core::OrgSkillsState, can_write: bool, theme: &gpui_kit::component::Theme, cx: &mut Context<Self>) -> AnyElement {
        let (border, muted, danger, secondary, secondary_fg, card_bg, background, mono) = (
            theme.border,
            theme.muted_foreground,
            theme.danger,
            theme.secondary,
            theme.secondary_foreground,
            theme.group_box,
            theme.background,
            theme.mono_font_family.clone(),
        );
        let lang = locale(cx);

        let inner: AnyElement = if state.detail_loading && state.detail.is_none() {
            div().id("org-skill-detail-loading").py_10().text_center().text_color(muted).child(tr(cx, "common:servers.loading")).test_support().into_any_element()
        } else if let Some(detail) = state.detail.as_ref() {
            let short_sha: String = detail.rendered_sha256.chars().take(12).collect();
            let detail_for_toggle = detail.clone();
            let detail_for_edit = detail.clone();
            let detail_for_delete = detail.clone();
            let slug_for_latest = detail.slug.clone();

            let detail_header = div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap_3()
                .pb_3()
                .border_b_1()
                .border_color(border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("org-skill-detail-name")
                                        .text_size(rems(1.05))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .aria_label(detail.name.clone())
                                        .child(detail.name.clone())
                                        .test_support(),
                                )
                                .child(
                                    div()
                                        .id("org-skill-detail-version")
                                        .px_2()
                                        .py_0p5()
                                        .rounded(px(6.))
                                        .bg(secondary)
                                        .text_color(secondary_fg)
                                        .font_family(mono.clone())
                                        .leading_xs()
                                        .aria_label(format!("v{}", detail.effective_version))
                                        .child(format!("v{}", detail.effective_version))
                                        .test_support(),
                                )
                                .when(detail.effective_version != detail.version, |row| {
                                    row.child(
                                        Button::new("org-skill-back-to-latest")
                                            .outline()
                                            .small()
                                            .label(text_with(lang, "org:skills.backToLatest", &[("version", &detail.version.to_string())]))
                                            .on_click(cx.listener(move |this, _, _, cx| this.load_skill_detail(slug_for_latest.clone(), None, cx))),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1p5()
                                .leading_xs()
                                .text_color(muted)
                                .font_family(mono.clone())
                                .child(detail.slug.clone())
                                .child("·")
                                .child(format!("sha256:{short_sha}")),
                        ),
                )
                .when(can_write, |row| {
                    row.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("org-skill-toggle-enabled")
                                    .outline()
                                    .small()
                                    .disabled(self.busy)
                                    .label(tr(cx, if detail.enabled { "org:skills.disable" } else { "org:skills.enable" }))
                                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_skill_enabled(&detail_for_toggle, cx))),
                            )
                            .child(
                                Button::new("org-skill-edit")
                                    .outline()
                                    .small()
                                    .icon(Icon::new(Lucide::Pencil))
                                    .label(tr(cx, "org:edit"))
                                    .on_click(cx.listener(move |this, _, window, cx| this.open_skill_dialog(Some(&detail_for_edit), window, cx))),
                            )
                            .child(
                                Button::new("org-skill-delete")
                                    .ghost()
                                    .small()
                                    .text_color(danger)
                                    .icon(Icon::new(Lucide::Trash))
                                    .tooltip(tr(cx, "org:delete"))
                                    .on_click(cx.listener(move |this, _, window, cx| this.ask_delete_skill(detail_for_delete.clone(), window, cx))),
                            ),
                    )
                });

            let sub_tab_btn = |id: &'static str, tab: SkillDetailTab, icon: Lucide, label: String, active: bool, cx: &mut Context<Self>| {
                let btn = Button::new(id).small().icon(Icon::new(icon)).label(label).on_click(cx.listener(move |this, _, _, cx| {
                    this.skills.detail_tab = tab;
                    cx.notify();
                }));
                if active { btn.secondary() } else { btn.ghost() }
            };
            let sub_tabs = div()
                .flex()
                .flex_wrap()
                .gap_1p5()
                .pb_2()
                .border_b_1()
                .border_color(border)
                .child(sub_tab_btn("org-skill-tab-rendered", SkillDetailTab::Rendered, Lucide::Code, tr(cx, "org:skills.tabRendered"), self.skills.detail_tab == SkillDetailTab::Rendered, cx))
                .child(sub_tab_btn("org-skill-tab-parts", SkillDetailTab::Parts, Lucide::GitBranch, tr(cx, "org:skills.tabParts"), self.skills.detail_tab == SkillDetailTab::Parts, cx))
                .child(sub_tab_btn(
                    "org-skill-tab-history",
                    SkillDetailTab::History,
                    Lucide::RotateCcwClock,
                    text_with(lang, "org:skills.tabHistory", &[("count", &detail.versions.len().to_string())]),
                    self.skills.detail_tab == SkillDetailTab::History,
                    cx,
                ));

            let sub_body: AnyElement = match self.skills.detail_tab {
                SkillDetailTab::Rendered => {
                    let markdown = detail.rendered_markdown.clone();
                    div()
                        .id("org-skill-rendered-pane")
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(div().leading_xs().text_color(muted).child(tr(cx, "org:skills.renderedHint")))
                                .child(
                                    Button::new("org-skill-copy-markdown")
                                        .outline()
                                        .small()
                                        .icon(Icon::new(Lucide::Copy))
                                        .label(tr(cx, "org:skills.copyMarkdown"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(markdown.clone()));
                                            this.say(tr(cx, "org:skills.copied"), false, cx);
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .id("org-skill-rendered-body")
                                .p_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(border)
                                .bg(background)
                                .aria_label(detail.rendered_markdown.clone())
                                .child(crate::theme::prose_with_links(
                                    "org-skill-rendered-markdown",
                                    detail.rendered_markdown.clone(),
                                    |url, _, cx| crate::links::open(url, cx),
                                    cx,
                                ))
                                .test_support(),
                        )
                        .test_support()
                        .into_any_element()
                }
                SkillDetailTab::Parts => {
                    let decisions_el: AnyElement = if detail.resolved_decisions.is_empty() {
                        div().leading_xs().text_color(muted).child(tr(cx, "org:skills.noDecisions")).into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(detail.resolved_decisions.iter().map(|d| {
                                div()
                                    .id(SharedString::from(format!("org-skill-decision-{}", d.id)))
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .p_3()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(border)
                                    .bg(background)
                                    .leading_xs()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_2()
                                            .child(div().font_weight(FontWeight::MEDIUM).child(d.title.clone()))
                                            .child(div().font_family(mono.clone()).text_size(px(11.)).text_color(muted).child(d.id.clone()))
                                            .when(d.superseded, |row| {
                                                row.child(
                                                    div()
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded(px(4.))
                                                        .border_1()
                                                        .border_color(border)
                                                        .text_size(px(10.))
                                                        .child(tr(cx, "org:skills.supersededHead")),
                                                )
                                            }),
                                    )
                                    .when(!d.body.trim().is_empty(), |card| card.child(div().text_color(muted).child(d.body.clone())))
                                    .test_support()
                            }))
                            .into_any_element()
                    };

                    let files_el: AnyElement = if detail.files.is_empty() {
                        div().leading_xs().text_color(muted).child(tr(cx, "org:skills.noFiles")).into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(detail.files.iter().enumerate().map(|(idx, f)| {
                                div()
                                    .id(SharedString::from(format!("org-skill-file-{idx}")))
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
                                    .p_3()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(border)
                                    .bg(background)
                                    .child(div().font_family(mono.clone()).leading_xs().font_weight(FontWeight::MEDIUM).child(f.path.clone()))
                                    .child(div().font_family(mono.clone()).text_size(px(11.5)).text_color(muted).child(f.content.clone()))
                                    .test_support()
                            }))
                            .into_any_element()
                    };

                    div()
                        .id("org-skill-parts-pane")
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child(tr(cx, "org:skills.resolvedDecisionsTitle").to_uppercase()))
                                .child(decisions_el),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(muted).child(tr(cx, "org:skills.supportingFilesTitle").to_uppercase()))
                                .child(files_el),
                        )
                        .test_support()
                        .into_any_element()
                }
                SkillDetailTab::History => div()
                    .id("org-skill-history-pane")
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(detail.versions.iter().map(|v| {
                        let viewing = detail.effective_version == v.version;
                        let note = if v.change_note.trim().is_empty() {
                            tr(cx, "org:skills.noChangeNote")
                        } else {
                            v.change_note.clone()
                        };
                        let who = if v.created_by_name.trim().is_empty() {
                            v.created_by_id.clone()
                        } else {
                            v.created_by_name.clone()
                        };
                        let when = date_with_year(lang, &v.created_at);
                        let short_sha: String = v.rendered_sha256.chars().take(10).collect();
                        let meta = [who, when, short_sha].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
                        let slug = detail.slug.clone();
                        let version = v.version;
                        div()
                            .id(SharedString::from(format!("org-skill-version-{version}")))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .p_2p5()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(border)
                            .bg(background)
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(px(4.))
                                    .bg(if viewing { theme.primary } else { secondary })
                                    .text_color(if viewing { theme.primary_foreground } else { secondary_fg })
                                    .font_family(mono.clone())
                                    .text_size(px(11.))
                                    .child(format!("v{version}")),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(div().truncate().leading_xs().font_weight(FontWeight::MEDIUM).child(note))
                                    .child(div().truncate().text_size(px(11.)).text_color(muted).child(meta)),
                            )
                            .when(!viewing, |row| {
                                row.child(
                                    Button::new(SharedString::from(format!("org-skill-inspect-{version}")))
                                        .outline()
                                        .small()
                                        .label(tr(cx, "org:skills.inspectVersion"))
                                        .on_click(cx.listener(move |this, _, _, cx| this.load_skill_detail(slug.clone(), Some(version), cx))),
                                )
                            })
                            .test_support()
                    }))
                    .test_support()
                    .into_any_element(),
            };

            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(detail_header)
                .child(sub_tabs)
                .child(sub_body)
                .into_any_element()
        } else {
            div()
                .id("org-skill-select-prompt")
                .py_12()
                .text_center()
                .text_color(muted)
                .child(tr(cx, "org:skills.selectPrompt"))
                .test_support()
                .into_any_element()
        };

        div()
            .id("org-skill-detail")
            .flex_1()
            .min_w(px(340.))
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(border)
            .bg(card_bg)
            .child(inner)
            .test_support()
            .into_any_element()
    }
}
