//! «Mapa de autoridad» (command-and-control-605): qué decide cada agente solo
//! y qué le pregunta a una persona. De sólo lectura: cambiar una regla es de
//! un administrador en persona y todavía no está en esta pantalla. Las reglas
//! y el modo de la organización los trae el core con «Por atender»
//! (`Requests::refresh_policy`); aquí se piden al abrir la pestaña y se pinta.

use cac_core::{class_label, text_with, PolicyMode};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::OrgView;
use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;

#[derive(Default)]
pub(super) struct AuthorityTab {
    /// Se pidió una vez al abrirla; volver a la pestaña no repite la petición
    /// (cambiar de organización la deja en blanco, `OrgView::load`).
    asked: bool,
}

impl OrgView {
    pub(super) fn render_authority(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
