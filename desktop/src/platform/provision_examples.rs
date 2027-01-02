//! Lo que la guía de Aprovisionar enseña junto a cada pantalla: dibujos. No
//! hay botones, ni foco, ni el servidor abierto: desde un ejemplo no hay nada
//! que se pueda pulsar ni escribir.

use gpui_kit::component::ActiveTheme;

use super::super::services::pill;
use super::*;

pub(super) fn guide_with_examples(cx: &mut Context<ProvisionView>) -> Entity<PageGuide> {
    cx.new(|cx| {
        PageGuide::new("provision", super::super::provision_guide::SCREENS, super::super::provision_guide::STEPS, cx)
            .with_example(std::rc::Rc::new(|n, _, cx| Some(example(n, cx))))
    })
}

/// Algo con la forma de un botón, que no lo es.
fn drawn_button(label: String, primary: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let (background, color) = if primary { (theme.primary, theme.primary_foreground) } else { (theme.secondary, theme.secondary_foreground) };
    div().flex().child(div().px_3().py_1().rounded(px(6.)).bg(background).text_color(color).text_xs().leading_xs().child(label))
}

fn drawn_box(cx: &App) -> Div {
    div().flex().flex_col().gap_2().p_3().rounded(px(8.)).border_1().border_color(cx.theme().border).leading_sm()
}

fn example(n: usize, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (muted, secondary, secondary_fg, mono) = (theme.muted_foreground, theme.secondary, theme.secondary_foreground, theme.mono_font_family.clone());
    let language = locale(cx);
    let badge = |key: &str| pill(tr(cx, key), secondary, secondary_fg);
    let title = |playbook: &str| div().font_weight(FontWeight::MEDIUM).child(format!("{playbook} · demo-vps"));
    let output = |lines: &[&str]| {
        div().p_2().rounded(px(6.)).bg(secondary).font_family(mono.clone()).text_xs().children(lines.iter().map(|line| div().child(line.to_string())).collect::<Vec<_>>())
    };
    let drawing = match n {
        0 => drawn_box(cx).child(title("base")).child(badge("common:provision.status.succeeded")).child(div().text_xs().text_color(muted).child("demo-vps : ok=12 changed=2 failed=0")),
        1 => {
            let pinned = cac_core::text_with(language, "common:provisionSource.pinned", &[("name", "infra"), ("seq", "2")]);
            let pin = cac_core::text_with(language, "common:provisionSource.pin", &[("seq", "2")]);
            drawn_box(cx)
                .child(pinned)
                .child(div().flex().gap_1().child(badge_text("infra", cx)).child(badge_text("v2", cx)))
                .child(drawn_button(pin, true, cx))
                .child(div().flex().gap_1().child(badge_text("Base", cx)).child(badge_text("Swarm", cx)))
        }
        2 => drawn_box(cx)
            .child(drawn_button(tr(cx, "common:provision.rehearse"), true, cx))
            .child(output(&["TASK [firewall]", "changed: [demo-vps]", "PLAY RECAP", "demo-vps : ok=12 changed=2 failed=0"])),
        _ => {
            let failed = n == 4;
            let summary = cac_core::text_with(language, "common:provisionRequests.checkSummary", &[("hosts", "demo-vps"), ("changed", if failed { "0" } else { "2" }), ("ok", "12")]);
            let card = drawn_box(cx)
                .child(title("base"))
                .child(badge(if failed { "common:provisionRequests.status.failed" } else { "common:provisionRequests.status.awaiting_approval" }))
                .child(div().text_xs().child(summary));
            if failed {
                card.child(output(&["demo-vps · docker", &tr(cx, "common:guide.sampleFailure")]))
            } else {
                card.child(output(&["firewall", "docker"]))
                    .child(div().flex().gap_2().child(drawn_button(tr(cx, "common:provisionRequests.approve"), true, cx)).child(drawn_button(tr(cx, "common:provisionRequests.reject"), false, cx)))
            }
        }
    };
    drawing.id(SharedString::from(format!("guide-drawing-{n}"))).test_support().into_any_element()
}

fn badge_text(text: &str, cx: &App) -> Div {
    let theme = cx.theme();
    pill(text.to_string(), theme.secondary, theme.secondary_foreground)
}
