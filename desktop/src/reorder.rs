//! Arrastrar para ordenar: la fila que va en el aire y las tres zonas de
//! una fila donde puede caer (antes, dentro, después), como `Reorderable` en
//! `SpacesNavigator.tsx` y las filas de Notas y de páginas de un doc.
//!
//! Qué gesto vale y qué pide al servidor lo decide el core (`drop_body`,
//! `drop_page_body`, `Notes::drop_note`); aquí sólo se pinta y se entrega.

use cac_core::{DropWhere, NodeKind};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::theme::Leading as _;

/// De qué árbol es lo que se arrastra: una fila de un árbol no cae en otro.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Scope {
    Tree,
    DocPage,
    Note,
}

/// La fila que va en el aire: de qué árbol, cuál y lo que se pinta bajo el
/// puntero.
#[derive(Clone)]
pub(crate) struct LiftedRow {
    pub scope: Scope,
    /// Sólo en el árbol de espacios: qué clase de nodo es; en los demás, el que sea.
    pub kind: NodeKind,
    pub id: String,
    pub label: SharedString,
}

impl Render for LiftedRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div().px_2().py_1().rounded(px(4.)).bg(theme.background).text_color(theme.foreground).leading_sm().shadow_md().opacity(0.95).child(self.label.clone())
    }
}

/// Las zonas de una fila: un cuarto arriba («antes»), la mitad de en medio
/// («dentro», sólo si `nest`) y un cuarto abajo («después»). Se ponen encima
/// de la fila, que tiene que ser `relative`; sólo reaccionan a un arrastre,
/// así que el clic de la fila sigue siendo suyo.
///
/// `allowed` dice si un gesto vale: uno que no vale se pinta en rojo, que es
/// una respuesta, y al soltarlo no pasa nada.
pub(crate) fn drop_zones(
    key: &str,
    scope: Scope,
    nest: bool,
    allowed: impl Fn(&LiftedRow, DropWhere, &App) -> bool + Clone + 'static,
    on_drop: impl Fn(&LiftedRow, DropWhere, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let (primary, danger) = (theme.primary, theme.danger);
    let zone = |at: DropWhere| {
        let slug = match at {
            DropWhere::Before => "before",
            DropWhere::Inside => "inside",
            DropWhere::After => "after",
        };
        let (allowed, on_drop) = (allowed.clone(), on_drop.clone());
        let allowed_over = allowed.clone();
        let mut zone = div().id(SharedString::from(format!("drop-{slug}-{key}"))).w_full();
        zone = match at {
            DropWhere::Before => zone.h(relative(0.25)),
            DropWhere::After => zone.h(relative(0.25)),
            DropWhere::Inside => zone.flex_1(),
        };
        zone.drag_over::<LiftedRow>(move |style, lifted, _, cx| {
            if lifted.scope != scope {
                return style;
            }
            let tone = if allowed_over(lifted, at, cx) { primary } else { danger };
            match at {
                DropWhere::Before => style.border_t_2().border_color(tone),
                DropWhere::After => style.border_b_2().border_color(tone),
                DropWhere::Inside => style.bg(tone.opacity(0.12)),
            }
        })
        .on_drop(move |lifted: &LiftedRow, window, cx| {
            if lifted.scope == scope && allowed(lifted, at, cx) {
                on_drop(lifted, at, window, cx);
            }
        })
    };
    div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .child(zone(DropWhere::Before))
        .when(nest, |this| this.child(zone(DropWhere::Inside)))
        .when(!nest, |this| this.child(div().flex_1()))
        .child(zone(DropWhere::After))
}
