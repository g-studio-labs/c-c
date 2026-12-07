//! «Guardar en 1Password» de una llave que se enseña una sola vez
//! (`RevealedSecrets.tsx`): ese es el único momento en que el valor existe
//! fuera del servidor, y lo que la gente hace si no se le ofrece es dejarlo en
//! un fichero suelto. Si 1Password no contesta (sin `op`, sin sesión), la
//! oferta no sale y los botones de copiar siguen valiendo.

use cac_ops::op::OpVault;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::tr;
use crate::organization::pickers::{choice_chip, Choice};
use crate::theme::Leading as _;

pub struct SaveToOp {
    title: String,
    /// El nombre del campo en 1Password y su valor.
    fields: Vec<(String, String)>,
    /// `None` mientras se le pregunta a 1Password.
    places: Option<Vec<OpVault>>,
    chosen: usize,
    saving: bool,
    refs: Option<Vec<(String, String)>>,
    problem: Option<String>,
}

impl SaveToOp {
    pub fn new(title: String, fields: Vec<(String, String)>, cx: &mut Context<Self>) -> Self {
        let asking = Backend::ask(cx, move |_| async move { tokio::task::spawn_blocking(cac_ops::op::list_vaults).await.unwrap_or_default() });
        cx.spawn(async move |this, cx| {
            let Ok(places) = asking.await else { return };
            this.update(cx, |this, cx| {
                this.places = Some(places);
                cx.notify();
            })
            .ok();
        })
        .detach();
        SaveToOp { title, fields, places: None, chosen: 0, saving: false, refs: None, problem: None }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.places.as_ref().and_then(|places| places.get(self.chosen)).cloned() else { return };
        if self.saving {
            return;
        }
        self.saving = true;
        self.problem = None;
        cx.notify();
        let (title, fields) = (format!("cac · {}", self.title), self.fields.clone());
        let done = Backend::ask(cx, move |_| async move { tokio::task::spawn_blocking(move || cac_ops::op::item_create(&title, &place.account, &place.vault, &fields)).await.unwrap_or_else(|error| Err(error.to_string())) });
        cx.spawn(async move |this, cx| {
            let Ok(result) = done.await else { return };
            this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Ok(refs) => this.refs = Some(refs),
                    Err(error) => this.problem = Some(format!("{}: {error}", tr(cx, "common:last.errSaveTo1Password"))),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for SaveToOp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger, background, mono) = (theme.muted_foreground, theme.danger, theme.background, theme.mono_font_family.clone());
        if let Some(refs) = self.refs.as_ref() {
            return div()
                .id("save-to-op-done")
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded(px(6.))
                .bg(background)
                .leading_xs()
                .child(div().font_weight(FontWeight::MEDIUM).child(tr(cx, "common:last.savedRefs")))
                .children(refs.iter().map(|(_, reference)| div().font_family(mono.clone()).text_color(muted).child(reference.clone())))
                .into_any_element();
        }
        let Some(places) = self.places.as_ref().filter(|places| !places.is_empty()) else { return div().into_any_element() };
        let label = |place: &OpVault| format!("{} · {}", place.vault, place.email);
        let shown = places.get(self.chosen).map(label).unwrap_or_default();
        let choices = places.iter().enumerate().map(|(n, place)| Choice::option(n.to_string(), label(place))).collect();
        let view = cx.entity().downgrade();
        let chip = choice_chip("save-to-op-place", shown, choices, self.chosen.to_string(), self.saving, move |value, _, cx| {
            view.update(cx, |this, cx| {
                this.chosen = value.parse().unwrap_or(0);
                cx.notify();
            })
            .ok();
        });
        div()
            .id("save-to-op")
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .leading_xs()
                    .child(div().text_color(muted).child(tr(cx, "common:last.saveIn")))
                    .child(chip)
                    .child(
                        Button::new("save-to-op-button")
                            .outline()
                            .small()
                            .icon(Icon::new(Lucide::Lock))
                            .label(tr(cx, "common:last.saveTo1Password"))
                            .disabled(self.saving)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
            .children(self.problem.clone().map(|problem| div().leading_xs().text_color(danger).child(problem)))
            .into_any_element()
    }
}
