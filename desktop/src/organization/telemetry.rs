//! Los ajustes de telemetría de una integración (`TelemetrySettings.tsx`):
//! cuánto se guarda, qué cuenta como estar mal y cada cuánto debe latir un
//! dispositivo. Plegado en la ficha y guardado aparte, entero. La lógica del
//! formulario vive en `cac_core::telemetry_config`.

use cac_core::telemetry_config::{self, ConditionForm, ConfigForm, FormError, RuleForm, OPS};
use cac_core::{text_with, ReportProject};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::pickers::{choice_chip, Choice};
use super::{Notice, OrgView};
use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;

struct ConditionInputs {
    path: Entity<InputState>,
    op: String,
    value: Entity<InputState>,
}

struct RuleInputs {
    condition: ConditionInputs,
    severity: String,
    message: Entity<InputState>,
}

/// El editor abierto de una integración.
pub(super) struct TelemetryEditor {
    project_id: String,
    retention: Entity<InputState>,
    rules: Vec<RuleInputs>,
    heartbeat_on: bool,
    interval: Entity<InputState>,
    grace: Entity<InputState>,
    active_when: ConditionInputs,
    /// Las rutas del estado de un dispositivo del proyecto, para sugerir.
    paths: Vec<String>,
}

fn field(value: &str, placeholder: String, window: &mut Window, cx: &mut Context<OrgView>) -> Entity<InputState> {
    cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder);
        state.set_value(value.to_string(), window, cx);
        state
    })
}

fn condition_inputs(form: &ConditionForm, window: &mut Window, cx: &mut Context<OrgView>) -> ConditionInputs {
    ConditionInputs { path: field(&form.path, tr(cx, "diagnostics:settings.path"), window, cx), op: form.op.clone(), value: field(&form.value, tr(cx, "diagnostics:settings.value"), window, cx) }
}

fn rule_inputs(rule: &RuleForm, window: &mut Window, cx: &mut Context<OrgView>) -> RuleInputs {
    RuleInputs { condition: condition_inputs(&rule.condition, window, cx), severity: rule.severity.clone(), message: field(&rule.message, tr(cx, "diagnostics:settings.message"), window, cx) }
}

fn read_condition(inputs: &ConditionInputs, cx: &App) -> ConditionForm {
    ConditionForm { path: inputs.path.read(cx).value().to_string(), op: inputs.op.clone(), value: inputs.value.read(cx).value().to_string() }
}

impl TelemetryEditor {
    fn form(&self, cx: &App) -> ConfigForm {
        ConfigForm {
            retention_days: self.retention.read(cx).value().to_string(),
            rules: self
                .rules
                .iter()
                .map(|rule| RuleForm { condition: read_condition(&rule.condition, cx), severity: rule.severity.clone(), message: rule.message.read(cx).value().to_string() })
                .collect(),
            heartbeat_on: self.heartbeat_on,
            interval_seconds: self.interval.read(cx).value().to_string(),
            grace_seconds: self.grace.read(cx).value().to_string(),
            active_when: read_condition(&self.active_when, cx),
        }
    }
}

fn error_text(cx: &App, error: &FormError) -> String {
    let lang = locale(cx);
    match error {
        FormError::Retention => tr(cx, "diagnostics:settings.errors.retention"),
        FormError::Interval => tr(cx, "diagnostics:settings.errors.interval"),
        FormError::Grace => tr(cx, "diagnostics:settings.errors.grace"),
        FormError::ActiveWhen => tr(cx, "diagnostics:settings.errors.activeWhen"),
        FormError::RuleMessage(index) => text_with(lang, "diagnostics:settings.errors.ruleMessage", &[("n", &(index + 1).to_string())]),
        FormError::RuleNumber(index) => text_with(lang, "diagnostics:settings.errors.ruleNumber", &[("n", &(index + 1).to_string())]),
    }
}

impl OrgView {
    fn open_telemetry(&mut self, project: &ReportProject, window: &mut Window, cx: &mut Context<Self>) {
        let form = telemetry_config::to_form(project.telemetry_config().as_ref());
        let editor = TelemetryEditor {
            project_id: project.id.clone(),
            retention: field(&form.retention_days, String::new(), window, cx),
            rules: form.rules.iter().map(|rule| rule_inputs(rule, window, cx)).collect(),
            heartbeat_on: form.heartbeat_on,
            interval: field(&form.interval_seconds, String::new(), window, cx),
            grace: field(&form.grace_seconds, String::new(), window, cx),
            active_when: condition_inputs(&form.active_when, window, cx),
            paths: Vec::new(),
        };
        self.integrations.telemetry = Some(editor);
        self.notice = None;
        let id = project.id.clone();
        let answer = Backend::ask(cx, {
            let id = id.clone();
            move |core| async move { core.orgs().telemetry_sample_paths(&id).await }
        });
        cx.spawn(async move |this, cx| {
            let Ok(paths) = answer.await else { return };
            this.update(cx, |this, cx| {
                if let Some(editor) = this.integrations.telemetry.as_mut().filter(|editor| editor.project_id == id) {
                    editor.paths = paths;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn save_telemetry(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.integrations.telemetry.as_ref() else { return };
        let form = editor.form(cx);
        let errors = telemetry_config::form_errors(&form);
        if !errors.is_empty() {
            let text = errors.iter().map(|error| error_text(cx, error)).collect::<Vec<_>>().join(" ");
            self.notice = Some(Notice { text, problem: true });
            cx.notify();
            return;
        }
        let (id, config) = (editor.project_id.clone(), telemetry_config::from_form(&form));
        self.act(
            move |core| async move { core.orgs().set_report_project_telemetry(&id, config).await },
            |this, cx| {
                this.notice = Some(Notice { text: tr(cx, "diagnostics:settings.saved"), problem: false });
                this.refresh_projects(cx);
            },
            "org:errSave",
            cx,
        );
    }

    fn condition_row(&self, id: &str, inputs: &ConditionInputs, disabled: bool, on_op: impl Fn(&mut Self, String) + Clone + 'static, cx: &mut Context<Self>) -> Div {
        let view = cx.entity().downgrade();
        let op = choice_chip(
            SharedString::from(format!("{id}-op")),
            inputs.op.clone(),
            OPS.iter().map(|op| Choice::option(*op, *op)).collect(),
            inputs.op.clone(),
            disabled,
            move |value, _, cx| {
                let on_op = on_op.clone();
                view.update(cx, |this, cx| {
                    on_op(this, value);
                    cx.notify();
                })
                .ok();
            },
        );
        let typed = inputs.path.read(cx).value().to_string();
        let suggestions = self.integrations.telemetry.as_ref().map(|editor| cac_core::telemetry_path_suggestions(&editor.paths, &typed)).unwrap_or_default();
        let path = inputs.path.clone();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(div().min_w(px(208.)).flex_1().child(Input::new(&inputs.path).id(SharedString::from(format!("{id}-path")))))
                    .child(op)
                    .when(!telemetry_config::no_value(&inputs.op), |this| this.child(div().w(px(112.)).child(Input::new(&inputs.value).id(SharedString::from(format!("{id}-value")))))),
            )
            .when(!suggestions.is_empty() && !disabled, |column| {
                column.child(div().id(SharedString::from(format!("{id}-suggestions"))).flex().flex_wrap().gap_1().children(suggestions.into_iter().enumerate().map(|(position, name)| {
                    let (path, picked) = (path.clone(), name.clone());
                    Button::new(SharedString::from(format!("{id}-suggest-{position}")))
                        .ghost()
                        .xsmall()
                        .label(name)
                        .on_click(move |_, window, cx| path.update(cx, |input, cx| input.set_value(picked.clone(), window, cx)))
                })))
            })
    }

    /// La sección plegada al pie de la ficha: cerrada es una línea.
    pub(super) fn render_telemetry(&self, project: &ReportProject, manage: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let id = project.id.clone();
        let configured = project.telemetry_config().is_some_and(|config| config.is_configured());
        let open = self.integrations.telemetry.as_ref().is_some_and(|editor| editor.project_id == id);
        let summary = format!("{} · {}", tr(cx, "diagnostics:settings.title"), tr(cx, if configured { "diagnostics:settings.configured" } else { "diagnostics:settings.notConfigured" }));
        let target = project.clone();
        let header = div()
            .id(SharedString::from(format!("org-telemetry-toggle-{id}")))
            .flex()
            .items_center()
            .gap_1p5()
            .px_3p5()
            .py_2()
            .cursor_pointer()
            .text_size(px(12.))
            .child(Icon::new(if open { Lucide::ChevronDown } else { Lucide::ChevronRight }).size_3p5())
            .child(summary)
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.integrations.telemetry.as_ref().is_some_and(|editor| editor.project_id == target.id) {
                    this.integrations.telemetry = None;
                    cx.notify();
                } else {
                    this.open_telemetry(&target, window, cx);
                }
            }));

        let mut section = div().border_t_1().border_color(border).child(header);
        if !open {
            return section.into_any_element();
        }
        let disabled = !manage || self.busy;
        let busy = self.busy;
        // Se toman las entradas para no prestar `self` mientras se pintan.
        let Some(editor) = self.integrations.telemetry.as_ref() else { return section.into_any_element() };
        let (retention, interval, grace) = (editor.retention.clone(), editor.interval.clone(), editor.grace.clone());
        let heartbeat_on = editor.heartbeat_on;
        let mut rule_rows = Vec::new();
        for index in 0..editor.rules.len() {
            let rule = &self.integrations.telemetry.as_ref().expect("open").rules[index];
            let (message, severity) = (rule.message.clone(), rule.severity.clone());
            let row_id = format!("org-telemetry-rule-{index}");
            let condition = ConditionInputs { path: rule.condition.path.clone(), op: rule.condition.op.clone(), value: rule.condition.value.clone() };
            let view = cx.entity().downgrade();
            let severity_chip = choice_chip(
                SharedString::from(format!("{row_id}-severity")),
                tr(cx, if severity == "error" { "diagnostics:settings.severityError" } else { "diagnostics:settings.severityWarn" }),
                vec![Choice::option("warn", tr(cx, "diagnostics:settings.severityWarn")), Choice::option("error", tr(cx, "diagnostics:settings.severityError"))],
                severity,
                disabled,
                move |value, _, cx| {
                    view.update(cx, |this, cx| {
                        if let Some(rule) = this.integrations.telemetry.as_mut().and_then(|editor| editor.rules.get_mut(index)) {
                            rule.severity = value;
                        }
                        cx.notify();
                    })
                    .ok();
                },
            );
            let row = self
                .condition_row(&row_id, &condition, disabled, move |this, value| {
                    if let Some(rule) = this.integrations.telemetry.as_mut().and_then(|editor| editor.rules.get_mut(index)) {
                        rule.condition.op = value;
                    }
                }, cx)
                .child(severity_chip)
                .child(div().min_w(px(160.)).flex_1().child(Input::new(&message).id(SharedString::from(format!("{row_id}-message")))))
                .when(manage, |this| {
                    this.child(Button::new(SharedString::from(format!("{row_id}-remove"))).ghost().small().icon(Icon::new(Lucide::X)).tooltip(tr(cx, "diagnostics:settings.removeRule")).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(editor) = this.integrations.telemetry.as_mut() {
                            editor.rules.remove(index);
                        }
                        cx.notify();
                    })))
                });
            rule_rows.push(div().p_2().rounded(px(6.)).border_1().border_color(border).child(row).into_any_element());
        }
        let active = {
            let editor = self.integrations.telemetry.as_ref().expect("open");
            ConditionInputs { path: editor.active_when.path.clone(), op: editor.active_when.op.clone(), value: editor.active_when.value.clone() }
        };
        let active_row = self.condition_row("org-telemetry-active", &active, disabled, |this, value| {
            if let Some(editor) = this.integrations.telemetry.as_mut() {
                editor.active_when.op = value;
            }
        }, cx);

        let labelled = |key: &str, input: AnyElement| div().flex().flex_col().gap_1().child(div().text_color(muted).child(tr(cx, key))).child(input);
        section = section.child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .px_3p5()
                .pb_3()
                .leading_xs()
                .child(div().text_color(muted).child(tr(cx, "diagnostics:settings.intro")))
                .when(!manage, |this| this.child(div().text_color(cx.theme().warning).child(tr(cx, "diagnostics:settings.readOnly"))))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(tr(cx, "diagnostics:settings.retention"))
                        .child(div().w(px(80.)).child(Input::new(&retention).id("org-telemetry-retention").disabled(disabled)))
                        .child(div().text_color(muted).child(format!("{} · {}", tr(cx, "diagnostics:settings.retentionDays"), tr(cx, "diagnostics:settings.retentionDefault")))),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(div().font_weight(FontWeight::MEDIUM).child(tr(cx, "diagnostics:settings.rules")))
                        .child(div().text_color(muted).child(tr(cx, "diagnostics:settings.rulesHint")))
                        .children(rule_rows)
                        .when(manage, |this| {
                            this.child(div().flex().child(Button::new("org-telemetry-add-rule").ghost().small().icon(Icon::new(Lucide::Plus)).label(tr(cx, "diagnostics:settings.addRule")).on_click(cx.listener(|this, _, window, cx| {
                                let rule = rule_inputs(&RuleForm::empty(), window, cx);
                                if let Some(editor) = this.integrations.telemetry.as_mut() {
                                    editor.rules.push(rule);
                                }
                                cx.notify();
                            }))))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(div().font_weight(FontWeight::MEDIUM).child(tr(cx, "diagnostics:settings.heartbeat")))
                        .child(
                            Checkbox::new("org-telemetry-heartbeat")
                                .small()
                                .checked(heartbeat_on)
                                .disabled(disabled)
                                .label(tr(cx, "diagnostics:settings.heartbeatOn"))
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    if let Some(editor) = this.integrations.telemetry.as_mut() {
                                        editor.heartbeat_on = *checked;
                                    }
                                    cx.notify();
                                })),
                        )
                        .when(heartbeat_on, |this| {
                            this.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .pl_5()
                                    .child(
                                        div()
                                            .flex()
                                            .gap_3()
                                            .child(labelled("diagnostics:settings.interval", div().w(px(112.)).child(Input::new(&interval).id("org-telemetry-interval").disabled(disabled)).into_any_element()))
                                            .child(labelled("diagnostics:settings.grace", div().w(px(112.)).child(Input::new(&grace).id("org-telemetry-grace").disabled(disabled)).into_any_element())),
                                    )
                                    .child(div().text_color(muted).child(tr(cx, "diagnostics:settings.activeWhen")))
                                    .child(active_row)
                                    .child(div().text_color(muted).child(tr(cx, "diagnostics:settings.activeWhenHint"))),
                            )
                        }),
                )
                .when(manage, |this| this.child(div().flex().child(Button::new("org-telemetry-save").primary().small().label(tr(cx, "diagnostics:settings.save")).disabled(busy).on_click(cx.listener(|this, _, _, cx| this.save_telemetry(cx)))))),
        );
        section.into_any_element()
    }
}
