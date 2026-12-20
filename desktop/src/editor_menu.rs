//! La lista que se abre al escribir `[[` (enlazar una página), `#` (citar
//! una tarea) o `/` (insertar un bloque) en el editor y en el chat.
//!
//! Cuándo se abre, qué ofrece y qué deja escrito lo decide el core
//! (`cac_core::editor_menu`). Aquí queda lo de una pantalla: preguntar a la
//! búsqueda sin atropellarse, recordar cuál va marcado y pintarla. Es una
//! entidad con su propio estado: quien la pone sólo le pasa las teclas
//! (flechas, Tab, Enter, Escape) cuando [`EditorMenu::is_open`] dice que son
//! suyas.

use std::rc::Rc;
use std::time::Duration;

use cac_core::{
    card_links, link_markdown, menu_trigger, own_paragraph, page_links, search_ready, slash_apply, slash_rows, MenuKind, MenuKinds, MenuLink, MenuTrigger, SlashCommand,
};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::tr;
use crate::theme::Leading as _;

const DEBOUNCE: Duration = Duration::from_millis(180);

/// Crea la subpágina de `/page` en el servidor y contesta con su enlace (o
/// con nada, si falló: el aviso ya lo dio quien la crea). `None`: este
/// editor no tiene dónde colgarla y el comando no se ofrece.
pub type MakeSubpage = Rc<dyn Fn(&App) -> tokio::sync::oneshot::Receiver<Option<MenuLink>>>;

/// Qué hace elegir una fila.
#[derive(Clone)]
enum Pick {
    Block(SlashCommand),
    Link(MenuLink),
    /// «Crear nota y enlazarla»: sólo donde se escribe una nota.
    NewNote(String),
}

#[derive(Clone)]
struct Row {
    title: String,
    /// A la derecha: la marca de markdown de un bloque, o dónde vive lo
    /// enlazado.
    detail: String,
    pick: Pick,
}

/// De qué menú y de qué búsqueda son las filas que se tienen.
type Key = (MenuKind, String);

pub struct EditorMenu {
    field: Entity<TextareaState>,
    kinds: MenuKinds,
    subpage: Option<MakeSubpage>,
    /// When set, `[[` queries `/api/v1/docs/pages` scoped to this organization.
    page_org: Option<String>,
    /// La lista sale junto al cursor, y no donde la ponga quien la usa.
    at_caret: bool,
    key: Option<Key>,
    rows: Vec<Row>,
    /// La búsqueda ya contestó (y por eso «ninguna» es una respuesta).
    answered: bool,
    highlighted: usize,
    /// El disparador cerrado con Escape: no vuelve a abrirse hasta que se
    /// escriba otro.
    dismissed: Option<usize>,
    serial: u64,
    scroll: ScrollHandle,
    _change: Subscription,
}

impl EditorMenu {
    pub fn new(field: &Entity<TextareaState>, kinds: MenuKinds, subpage: Option<MakeSubpage>, at_caret: bool, cx: &mut Context<Self>) -> Self {
        let change = cx.subscribe(field, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.refresh(cx);
            }
        });
        Self { field: field.clone(), kinds, subpage, page_org: None, at_caret, key: None, rows: Vec::new(), answered: false, highlighted: 0, dismissed: None, serial: 0, scroll: ScrollHandle::new(), _change: change }
    }

    /// Updates menu permissions and org scope when task visibility or audience toggles change.
    pub fn configure(&mut self, kinds: MenuKinds, page_org: Option<String>) {
        if self.kinds == kinds && self.page_org == page_org {
            return;
        }
        self.kinds = kinds;
        self.page_org = page_org;
        self.key = None;
        self.rows.clear();
        self.answered = false;
        self.serial += 1;
    }

    fn written(&self, cx: &App) -> (String, usize) {
        let field = self.field.read(cx);
        (field.value().to_string(), field.cursor())
    }

    /// El menú que se está escribiendo ahora, si se puede ofrecer.
    fn trigger(&self, cx: &App) -> Option<MenuTrigger> {
        let (text, cursor) = self.written(cx);
        let trigger = menu_trigger(&text, cursor, self.kinds)?;
        (self.dismissed != Some(trigger.start)).then_some(trigger)
    }

    /// Lo escrito cambió: si es otro menú u otra búsqueda, se piden las filas.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(trigger) = self.trigger(cx) else {
            self.key = None;
            self.rows.clear();
            self.answered = false;
            self.dismissed = None;
            cx.notify();
            return;
        };
        let key = (trigger.kind, trigger.query.clone());
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.key = Some(key);
        self.highlighted = 0;
        self.scroll.scroll_to_item(0);
        self.serial += 1;
        match trigger.kind {
            MenuKind::Slash => {
                self.rows = slash_rows(&trigger.query, self.subpage.is_some(), |key| tr(cx, key))
                    .into_iter()
                    .map(|row| Row { title: tr(cx, row.title_key), detail: row.hint.to_string(), pick: Pick::Block(row.command) })
                    .collect();
                self.answered = true;
            }
            kind => self.search(kind, trigger.query, cx),
        }
        cx.notify();
    }

    /// Las filas de `[[` y `#` salen de la búsqueda del servidor, que sólo
    /// contesta con dos letras; con menos, no se ofrece nada.
    fn search(&mut self, kind: MenuKind, query: String, cx: &mut Context<Self>) {
        if kind == MenuKind::Page {
            if let Some(org_id) = self.page_org.clone().filter(|id| !id.is_empty()) {
                self.search_org_doc_pages(org_id, query, cx);
                return;
            }
        }
        if !search_ready(&query) {
            self.rows.clear();
            self.answered = false;
            return;
        }
        self.answered = false;
        let serial = self.serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let Ok(current) = this.update(cx, |this, _| this.serial == serial) else { return };
            if !current {
                return;
            }
            let asked = query.clone();
            let answer = cx.update(|cx| Backend::ask(cx, move |core| async move { core.search(&asked).await }));
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                if this.serial != serial {
                    return;
                }
                let results = result.unwrap_or_default();
                let tab_name = |tab: &str| {
                    let key = match tab {
                        "overview" => "work:docs.overview",
                        "runbook" => "work:docs.runbook",
                        "decisions" => "work:docs.decisions",
                        "links" => "work:docs.links",
                        _ => return None,
                    };
                    Some(tr(cx, key))
                };
                let links = if kind == MenuKind::Page { page_links(&results, tab_name) } else { card_links(&results) };
                this.rows = links.into_iter().map(|link| Row { title: link.title.clone(), detail: link.place.clone(), pick: Pick::Link(link) }).collect();
                let typed = query.trim();
                if kind == MenuKind::Page && this.subpage.is_some() && !typed.is_empty() && !this.rows.iter().any(|row| row.title.to_lowercase() == typed.to_lowercase()) {
                    this.rows.push(Row { title: format!("{}: “{typed}”", tr(cx, "work:notes.newPage")), detail: String::new(), pick: Pick::NewNote(typed.to_string()) });
                }
                this.answered = true;
                this.highlighted = 0;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn search_org_doc_pages(&mut self, org_id: String, query: String, cx: &mut Context<Self>) {
        self.answered = false;
        let serial = self.serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DEBOUNCE).await;
            let Ok(current) = this.update(cx, |this, _| this.serial == serial) else { return };
            if !current {
                return;
            }
            let asked = query.clone();
            let answer = cx.update(|cx| Backend::ask(cx, move |core| async move { core.tasks().search_doc_pages(&org_id, &asked).await }));
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                if this.serial != serial {
                    return;
                }
                let untitled = tr(cx, "work:docs.untitled");
                let hits = result.unwrap_or_default();
                this.rows = hits
                    .into_iter()
                    .take(cac_core::MENU_LIMIT)
                    .filter_map(|hit| {
                        let href = cac_core::canonical_doc_page_url(&hit.owner_kind, &hit.owner_id, &hit.id, &hit.url);
                        if href.is_empty() {
                            return None;
                        }
                        let title = if hit.title.trim().is_empty() { untitled.clone() } else { hit.title };
                        let link = MenuLink { title: title.clone(), place: hit.path.clone(), href };
                        Some(Row { title, detail: hit.path, pick: Pick::Link(link) })
                    })
                    .collect();
                this.answered = true;
                this.highlighted = 0;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// El menú que hay que enseñar, con sus filas ya al día con lo escrito.
    fn current(&self, cx: &App) -> Option<MenuTrigger> {
        let trigger = self.trigger(cx)?;
        (self.key.as_ref() == Some(&(trigger.kind, trigger.query.clone()))).then_some(trigger)
    }

    /// Si hay filas que elegir: entonces las flechas, Tab, Enter y Escape
    /// son de la lista y no de la caja.
    pub fn is_open(&self, cx: &App) -> bool {
        !self.rows.is_empty() && self.current(cx).is_some()
    }

    pub fn move_by(&mut self, by: i32, cx: &mut Context<Self>) -> bool {
        if !self.is_open(cx) {
            return false;
        }
        let last = self.rows.len() as i32 - 1;
        self.highlighted = (self.highlighted as i32 + by).rem_euclid(last + 1) as usize;
        self.scroll.scroll_to_item(self.highlighted);
        cx.notify();
        true
    }

    /// Escribe la fila marcada en lugar de lo tecleado.
    pub fn pick_highlighted(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.pick_row(self.highlighted, window, cx)
    }

    fn pick_row(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(trigger) = self.current(cx) else { return false };
        let Some(row) = self.rows.get(at).cloned() else { return false };
        match row.pick {
            Pick::Block(command) => {
                let (text, _) = self.written(cx);
                crate::editor::put(&self.field, slash_apply(&text, &trigger, command), window, cx);
                if command == SlashCommand::Page {
                    self.hang_subpage(trigger.start, window, cx);
                }
            }
            Pick::NewNote(title) => {
                // Lo tecleado se quita ya; el enlace entra donde estaba
                // cuando la nota exista.
                let answer = Backend::ask(cx, move |core| async move { core.notes().create_for_link(None, &title).await });
                let at = trigger.start;
                self.field.update(cx, |field, cx| {
                    field.set_selected_range(trigger.start..trigger.end, cx);
                    field.replace(String::new(), window, cx);
                    field.focus(window, cx);
                });
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(Some(link)) = answer.await else { return };
                    this.update_in(cx, |this, window, cx| {
                        let value = this.field.read(cx).value().to_string();
                        let mut at = at.min(value.len());
                        while !value.is_char_boundary(at) {
                            at -= 1;
                        }
                        this.field.update(cx, |field, cx| {
                            field.set_selected_range(at..at, cx);
                            field.replace(link_markdown(&link), window, cx);
                        });
                    })
                    .ok();
                })
                .detach();
            }
            Pick::Link(link) => {
                // Sólo se reemplaza el rango tecleado: el resto de la caja
                // (las fichas del chat) no se toca.
                let put = link_markdown(&link);
                self.field.update(cx, |field, cx| {
                    field.set_selected_range(trigger.start..trigger.end, cx);
                    field.replace(put, window, cx);
                    field.focus(window, cx);
                });
            }
        }
        self.key = None;
        self.rows.clear();
        cx.notify();
        true
    }

    /// `/page`: se crea la subpágina y, al llegar, su enlace entra donde se
    /// escribió el comando (mirando otra vez el texto: pudo cambiar).
    fn hang_subpage(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(make) = self.subpage.clone() else { return };
        let answer = make(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(link)) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                let (text, _) = this.written(cx);
                crate::editor::put(&this.field, own_paragraph(&text, at, &link), window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Escape: cierra la lista de ese disparador sin elegir nada.
    pub fn close(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(trigger) = self.trigger(cx) else { return false };
        if !self.is_open(cx) {
            return false;
        }
        self.dismissed = Some(trigger.start);
        cx.notify();
        true
    }
}

impl Render for EditorMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(trigger) = self.current(cx) else { return div().into_any_element() };
        let theme = cx.theme();
        let (border, popover, hover, muted, radius) = (theme.border, theme.popover, theme.accent, theme.muted_foreground, theme.radius);
        // Una búsqueda que contestó «nada» lo dice; un bloque sin coincidencia
        // se cierra solo, como en la web.
        let empty = self.rows.is_empty();
        if empty && !(self.answered && trigger.kind != MenuKind::Slash) {
            return div().into_any_element();
        }
        let caret = self.at_caret.then(|| self.field.read(cx).prepaint_caret_geometry()).flatten().map(|geometry| {
            let cursor = geometry.cursor_bounds().origin;
            point(cursor.x - px(4.), cursor.y + geometry.scroll_offset().y + geometry.line_height() + px(4.))
        });
        let list = div().id("editor-menu").test_support().flex().flex_col().p_1().max_h(px(220.)).overflow_y_scroll().track_scroll(&self.scroll).rounded(radius).border_1().border_color(border).bg(popover).shadow_lg();
        // Junto al cursor: anclada a la ventana y diferida, para que no la
        // recorte la caja ni la tape lo que viene después.
        let place = move |list: AnyElement| match caret {
            Some(at) => deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(div().w(px(320.)).child(list))).with_priority(2).into_any_element(),
            None => list,
        };
        if empty {
            let key = if trigger.kind == MenuKind::Page { "work:docs.noPagesMatch" } else { "common:editor.slash.noCardsMatch" };
            return place(list.child(div().px_2().py_1p5().leading_sm().text_color(muted).child(tr(cx, key))).into_any_element());
        }
        let highlighted = self.highlighted;
        place(list.children(self.rows.iter().cloned().enumerate().map(|(at, row)| {
            div()
                .id(SharedString::from(format!("editor-menu-{at}")))
                .test_support()
                .when(at == highlighted, |this| this.bg(hover))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .leading_sm()
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_row(at, window, cx);
                }))
                .child(div().min_w_0().truncate().child(row.title))
                .when(!row.detail.is_empty(), |this| this.child(div().flex_none().max_w(px(140.)).truncate().text_color(muted).child(row.detail)))
        }))
        .into_any_element())
    }
}
