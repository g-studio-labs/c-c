//! «Mapa de autoridad» (command-and-control-605): qué decide cada agente solo
//! y qué le pregunta a una persona. Cambiar una regla (command-and-control-611)
//! es de un administrador en persona: el botón sólo sale a quien administra, y
//! el servidor lo vuelve a exigir. Las reglas y el modo de la organización los
//! trae el core con «Por atender» (`Requests::refresh_policy`); aquí se piden
//! al abrir la pestaña y se pinta.

use cac_core::{class_label, rule_change, text_with, AuthorityRule, PolicyMode, RuleChange};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Selectable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::OrgView;
use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;

/// La regla que se está cambiando: la clase elegida y el porqué.
pub(super) struct RuleDraft {
    rule: AuthorityRule,
    class: i64,
    why: Entity<InputState>,
    _on_why: Subscription,
}

#[derive(Default)]
pub(super) struct AuthorityTab {
    pub(super) changing: Option<RuleDraft>,
    /// Se pidió una vez al abrirla; volver a la pestaña no repite la petición
    /// (cambiar de organización la deja en blanco, `OrgView::load`).
    asked: bool,
}

impl OrgView {
    fn start_change(&mut self, rule: AuthorityRule, window: &mut Window, cx: &mut Context<Self>) {
        let why = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "org:authority.change.whyPlaceholder")));
        why.update(cx, |input, cx| input.focus(window, cx));
        let subscription = cx.subscribe_in(&why, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.authority.changing = Some(RuleDraft { class: rule.class, rule, why, _on_why: subscription });
        self.notice = None;
        cx.notify();
    }

    fn confirm_change(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.authority.changing.as_ref() else { return };
        let (rule, class, why) = (draft.rule.clone(), draft.class, draft.why.read(cx).value().to_string());
        if cac_core::rule_replacement("", &rule, class, &why).is_none() {
            return;
        }
        self.act(
            move |core| async move { core.requests().replace_rule(&rule, class, &why).await },
            |this, cx| {
                this.authority.changing = None;
                let text = tr(cx, "org:authority.change.done");
                this.say(text, false, cx);
            },
            "org:authority.change.err",
            cx,
        );
    }

    /// Lo que se cambia se enseña antes de guardar: la regla de hoy junto a la
    /// de mañana, y el porqué, que el servidor exige.
    pub(super) fn render_rule_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let draft = self.authority.changing.as_ref()?;
        // Otra persona la reemplazó y el mapa ya se releyó: ahí está la nueva, y el diálogo era de la vieja.
        let state = Backend::snapshot(cx).read(cx).requests.clone();
        if !state.rules.is_empty() && !state.rules.iter().any(|rule| rule.id == draft.rule.id) {
            self.authority.changing = None;
            return None;
        }
        let (rule, chosen, why) = (draft.rule.clone(), draft.class, draft.why.clone());
        let theme = cx.theme();
        let (background, foreground, muted, danger) = (theme.background, theme.foreground, theme.muted_foreground, theme.danger);
        let language = locale(cx);
        let ready = cac_core::rule_replacement("", &rule, chosen, &why.read(cx).value()).is_some() && !self.busy;
        let problem = self.notice.clone().filter(|notice| notice.problem).map(|notice| notice.text);
        let chips = (1..=4_i64).map(|class| {
            Button::new(SharedString::from(format!("org-authority-pick-{class}")))
                .outline()
                .small()
                .selected(chosen == class)
                .label(format!("{class} · {}", class_label(class, language)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(draft) = this.authority.changing.as_mut() {
                        draft.class = class;
                    }
                    cx.notify();
                }))
        });
        let before = format!("{} · {}", rule.class, class_label(rule.class, language));
        let after = format!("{chosen} · {}", class_label(chosen, language));
        let card = div()
            .id("org-authority-dialog")
            .w_full()
            .max_w(px(448.))
            .flex()
            .flex_col()
            .gap_4()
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
                    this.authority.changing = None;
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(div().text_size(rems(1.)).font_weight(FontWeight::SEMIBOLD).child(text_with(language, "org:authority.change.title", &[("action", &rule.action), ("surface", &rule.surface)])))
            .child(div().flex().flex_wrap().gap_1p5().children(chips))
            .child(div().id("org-authority-diff").leading_xs().text_color(muted).aria_label(format!("{before} → {after}")).child(format!("{} {before} → {} {after}", tr(cx, "org:authority.change.before"), tr(cx, "org:authority.change.after"))).test_support())
            .child(div().flex().flex_col().gap_1p5().child(div().leading_xs().text_color(muted).child(tr(cx, "org:authority.change.why"))).child(Input::new(&why).id("org-authority-why")))
            .children(problem.map(|problem| div().id("org-authority-problem").leading_xs().text_color(danger).aria_label(problem.clone()).child(problem).test_support()))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("org-authority-cancel").ghost().small().label(tr(cx, "org:cancel")).on_click(cx.listener(|this, _, _, cx| {
                        this.authority.changing = None;
                        cx.notify();
                    })))
                    .child(Button::new("org-authority-save").primary().small().label(tr(cx, "org:authority.change.save")).disabled(!ready).on_click(cx.listener(|this, _, _, cx| this.confirm_change(cx)))),
            )
            .test_support();
        Some(crate::platform::veil("org-authority-veil", card, window).into_any_element())
    }

    pub(super) fn render_authority(&mut self, manage: bool, cx: &mut Context<Self>) -> AnyElement {
        if !self.authority.asked {
            self.authority.asked = true;
            Backend::run(cx, move |core| async move { core.requests().refresh_policy().await });
        }
        let state = Backend::snapshot(cx).read(cx).requests.clone();
        let theme = cx.theme().clone();
        let (muted, border, card_bg) = (theme.muted_foreground, theme.border, theme.group_box);
        let language = locale(cx);
        let mode_key = match state.policy_mode {
            PolicyMode::Off => "org:authority.mode.off",
            PolicyMode::Shadow => "org:authority.mode.shadow",
            PolicyMode::Enforce => "org:authority.mode.enforce",
        };
        let rows: Vec<AnyElement> = state
            .rules
            .iter()
            .map(|rule| {
                let id = &rule.id;
                let owner = {
                    let key = format!("org:authority.owners.{}", rule.owner_kind);
                    let said = tr(cx, &key);
                    // Un tipo que esta versión no conoce se dice como llega, no como la clave.
                    if said == key { rule.owner_kind.clone() } else { said }
                };
                let mut tags = Vec::new();
                if rule.locked {
                    tags.push(tr(cx, "org:authority.locked"));
                }
                if rule.promotable {
                    tags.push(tr(cx, "org:authority.promotable"));
                }
                if rule.fallback_after_minutes > 0 {
                    tags.push(text_with(language, "org:authority.relay", &[("min", &rule.fallback_after_minutes.to_string())]));
                }
                let class = format!("{} · {}", rule.class, class_label(rule.class, language));
                let change = match rule_change(rule, manage) {
                    RuleChange::Hidden => None,
                    RuleChange::Locked => Some((true, tr(cx, "org:authority.change.lockedWhy"))),
                    RuleChange::Open => Some((false, String::new())),
                };
                let this_rule = rule.clone();
                div()
                    .id(SharedString::from(format!("org-authority-rule-{id}")))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_3p5()
                    .py_3()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(border)
                    .bg(card_bg)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(div().id(SharedString::from(format!("org-authority-action-{id}"))).font_weight(FontWeight::SEMIBOLD).aria_label(rule.action.clone()).child(rule.action.clone()).test_support())
                            .child(div().leading_xs().text_color(muted).child(rule.surface.clone()))
                            .child(div().id(SharedString::from(format!("org-authority-class-{id}"))).ml_auto().px_2().py_0p5().rounded(px(6.)).bg(theme.secondary).text_color(theme.secondary_foreground).leading_xs().font_weight(FontWeight::MEDIUM).aria_label(class.clone()).child(class).test_support()),
                    )
                    .child(div().leading_xs().text_color(muted).child(format!("{}: {owner}", tr(cx, "org:authority.owner"))))
                    .when(!rule.source.is_empty(), |this| this.child(div().leading_xs().text_color(muted).child(format!("{}: {}", tr(cx, "org:authority.source"), rule.source))))
                    .when(!tags.is_empty(), |this| this.child(div().leading_xs().text_color(muted).child(tags.join(" · "))))
                    .children(change.map(|(locked, why)| {
                        let button = Button::new(SharedString::from(format!("org-authority-change-{id}")))
                            .outline()
                            .small()
                            .label(tr(cx, "org:authority.change.button"))
                            .disabled(locked)
                            .on_click(cx.listener(move |this, _, window, cx| this.start_change(this_rule.clone(), window, cx)));
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(button)
                            .when(locked, |row| row.child(div().id(SharedString::from(format!("org-authority-locked-why-{id}"))).leading_xs().text_color(muted).aria_label(why.clone()).child(why.clone()).test_support()))
                    }))
                    .test_support()
                    .into_any_element()
            })
            .collect();
        let body: AnyElement = if rows.is_empty() {
            div().id("org-authority-none").px_3().py_8().rounded(px(12.)).border_1().border_dashed().border_color(border).text_center().text_color(muted).child(tr(cx, "org:authority.none")).test_support().into_any_element()
        } else {
            div().id("org-authority").flex().flex_col().gap_3().children(rows).test_support().into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().max_w(px(660.)).leading_xs().text_color(muted).child(tr(cx, "org:authority.lead")))
            .child(div().id("org-authority-mode").leading_sm().aria_label(tr(cx, mode_key)).child(tr(cx, mode_key)).test_support())
            .child(body)
            .into_any_element()
    }
}
