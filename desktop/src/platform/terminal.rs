//! El cajón de terminales de un servidor (`TerminalPanel.tsx` y
//! `TerminalView.tsx`): pestañas arriba y la pantalla debajo. La sesión y su
//! pantalla viven en `cac_ops::terminal`; aquí se pintan y se les manda el
//! teclado.
//!
//! Vive en el servidor y no en una pestaña: cambiar de pestaña no cierra
//! nada, salir del servidor sí (al soltarse el cajón, cada sesión mata su
//! `ssh`). Sin eso quedaría un `ssh` vivo sin nada que lo represente.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cac_core::{AnsiColor, Server};
use cac_ops::terminal::{key_bytes, paste_bytes, CellColor, KeyPress, SshServer, TerminalEnd, TerminalSession, TerminalTarget};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::tr;

const FONT_SIZE: f32 = 12.5;
const LINE_HEIGHT: f32 = 17.;
const PADDING: f32 = 6.;
const BACKGROUND: u32 = 0x0b0d10;
const FOREGROUND: u32 = 0xd4d4d8;
const DEFAULT_HEIGHT: f32 = 320.;
/// Cada cuánto se mira si llegó algo: el hilo lector no puede despertar a
/// GPUI, así que marca y aquí se repinta.
const FRAME: Duration = Duration::from_millis(33);

enum TabState {
    Opening,
    Live,
    Ended(u32),
    Broken(String),
}

/// Lo que el hilo lector de la sesión le deja a la pantalla.
#[derive(Default)]
struct Mailbox {
    dirty: AtomicBool,
    ended: Mutex<Option<u32>>,
}

struct Tab {
    key: String,
    label: String,
    state: TabState,
    session: Option<Arc<TerminalSession>>,
    mailbox: Arc<Mailbox>,
    size: (u16, u16),
}

/// Cuántas terminales están vivas, para que quien deja el servidor pregunte
/// sin tener que alcanzar el panel.
#[derive(Default)]
struct LiveShells(usize);

impl Global for LiveShells {}

/// Deja el servidor abierto; si hay terminales vivas, pregunta primero
/// (`ServerLayout.tsx`): salir termina las sesiones y lo que corra dentro se
/// para.
pub fn leave_server(window: &mut Window, cx: &mut App) {
    let live = cx.try_global::<LiveShells>().map_or(0, |live| live.0);
    if live == 0 {
        Backend::core(cx).platform().close_server();
        return;
    }
    let title = if live == 1 { tr(cx, "common:servers.closeOneTerminal") } else { cac_core::text_with(crate::lang::locale(cx), "common:servers.closeManyTerminals", &[("count", &live.to_string())]) };
    let (body, leave, cancel) = (tr(cx, "common:servers.closeTerminalsBody"), tr(cx, "common:servers.leave"), tr(cx, "org:cancel"));
    let answer = window.prompt(PromptLevel::Warning, &title, Some(&body), &[leave.as_str(), cancel.as_str()], cx);
    cx.spawn(async move |cx| {
        if answer.await == Ok(0) {
            cx.update(|cx| Backend::core(cx).platform().close_server());
        }
    })
    .detach();
}

pub struct TerminalPanel {
    tabs: Vec<Tab>,
    active: Option<String>,
    maximized: bool,
    focus: FocusHandle,
    /// Lo que midió la pantalla en el último pintado.
    measured: Rc<Cell<Option<Bounds<Pixels>>>>,
    cell_width: Option<Pixels>,
    polling: bool,
}

impl TerminalPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        TerminalPanel { tabs: Vec::new(), active: None, maximized: false, focus: cx.focus_handle(), measured: Rc::new(Cell::new(None)), cell_width: None, polling: false }
    }

    fn publish_live(&self, cx: &mut App) {
        let live = self.tabs.iter().filter(|tab| matches!(tab.state, TabState::Live)).count();
        cx.set_global(LiveShells(live));
    }

    pub fn is_open(&self) -> bool {
        !self.tabs.is_empty()
    }

    pub fn maximized(&self) -> bool {
        self.maximized && self.is_open()
    }

    /// Abre una shell en la máquina o en un servicio. Ya abierta, la trae al
    /// frente: dos pestañas iguales serían dos conexiones a lo mismo.
    pub fn open(&mut self, server: &Server, target: TerminalTarget, window: &mut Window, cx: &mut Context<Self>) {
        let key = match &target {
            TerminalTarget::Host => format!("{}:host", server.id),
            TerminalTarget::Service(name) => format!("{}:svc:{name}", server.id),
        };
        if !self.tabs.iter().any(|tab| tab.key == key) {
            let label = match &target {
                TerminalTarget::Host => server.name.clone(),
                TerminalTarget::Service(name) => name.clone(),
            };
            let size = self.grid_size(window).unwrap_or((24, 80));
            let mailbox = Arc::new(Mailbox::default());
            self.tabs.push(Tab { key: key.clone(), label, state: TabState::Opening, session: None, mailbox: mailbox.clone(), size });
            let ssh = SshServer { id: server.id.clone(), host: server.host.clone(), port: server.ssh_port, user: server.ssh_user.clone() };
            let opened_key = key.clone();
            // Leer el llavero y lanzar `ssh` puede tardar: fuera del hilo de
            // la ventana.
            let opening = cx.background_executor().spawn(async move {
                let (changed, ended) = (mailbox.clone(), mailbox);
                TerminalSession::open_ssh(&ssh, &target, size.0, size.1, move || changed.dirty.store(true, Ordering::Release), move |TerminalEnd::Exited(code)| {
                    if let Ok(mut slot) = ended.ended.lock() {
                        *slot = Some(code);
                    }
                    ended.dirty.store(true, Ordering::Release);
                })
            });
            cx.spawn(async move |this, cx| {
                let opened = opening.await;
                this.update(cx, |this, cx| {
                    // Cerrada mientras abría: la sesión se suelta y con ella muere `ssh`.
                    let Some(tab) = this.tabs.iter_mut().find(|tab| tab.key == opened_key) else { return };
                    match opened {
                        Ok(session) => {
                            tab.session = Some(Arc::new(session));
                            tab.state = TabState::Live;
                        }
                        Err(reason) => tab.state = TabState::Broken(reason),
                    }
                    this.publish_live(cx);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        self.active = Some(key);
        self.focus.focus(window, cx);
        self.start_polling(cx);
        cx.notify();
    }

    fn start_polling(&mut self, cx: &mut Context<Self>) {
        if self.polling {
            return;
        }
        self.polling = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(FRAME).await;
            let keep = this.update(cx, |this, cx| {
                let mut changed = false;
                for tab in &mut this.tabs {
                    if tab.mailbox.dirty.swap(false, Ordering::AcqRel) {
                        changed = true;
                    }
                    let ended = tab.mailbox.ended.lock().ok().and_then(|mut slot| slot.take());
                    if let Some(code) = ended {
                        tab.state = TabState::Ended(code);
                        changed = true;
                    }
                }
                if changed {
                    this.publish_live(cx);
                    cx.notify();
                }
                if this.tabs.is_empty() {
                    this.polling = false;
                }
                this.polling
            });
            if !matches!(keep, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    fn close(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(at) = self.tabs.iter().position(|tab| tab.key == key) else { return };
        let tab = self.tabs.remove(at);
        if let Some(session) = tab.session {
            session.close();
        }
        if self.active.as_deref() == Some(key) {
            // La vecina, no siempre la primera.
            self.active = self.tabs.get(at).or_else(|| at.checked_sub(1).and_then(|before| self.tabs.get(before))).map(|tab| tab.key.clone());
        }
        if self.tabs.is_empty() {
            self.maximized = false;
        }
        self.publish_live(cx);
        cx.notify();
    }

    pub fn close_all(&mut self, cx: &mut Context<Self>) {
        for tab in self.tabs.drain(..) {
            if let Some(session) = tab.session {
                session.close();
            }
        }
        self.active = None;
        self.maximized = false;
        self.publish_live(cx);
        cx.notify();
    }

    fn active_tab(&self) -> Option<&Tab> {
        self.active.as_ref().and_then(|key| self.tabs.iter().find(|tab| &tab.key == key))
    }

    fn cell_width(&mut self, window: &mut Window, cx: &App) -> Pixels {
        *self.cell_width.get_or_insert_with(|| {
            let mut font = window.text_style().font();
            font.family = cx.theme().mono_font_family.clone();
            let run = TextRun { len: 1, font, color: black(), background_color: None, underline: None, strikethrough: None };
            window.text_system().shape_line("M".into(), px(FONT_SIZE), &[run], None).width
        })
    }

    /// Filas y columnas que caben en lo que midió la pantalla.
    fn grid_size(&self, _: &Window) -> Option<(u16, u16)> {
        let bounds = self.measured.get()?;
        let cell = self.cell_width?;
        let rows = ((f32::from(bounds.size.height) - 2. * PADDING) / LINE_HEIGHT).floor().max(1.) as u16;
        let cols = ((f32::from(bounds.size.width) - 2. * PADDING) / f32::from(cell)).floor().max(1.) as u16;
        Some((rows, cols))
    }

    /// Redimensionar de verdad: el pty se lo dice a `ssh`, que manda SIGWINCH
    /// al otro lado. Sin esto `htop` dibuja 80×24 dentro de un panel enorme.
    fn fit(&mut self, window: &mut Window) {
        let Some(size) = self.grid_size(window) else { return };
        let Some(key) = self.active.clone() else { return };
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.key == key) {
            if tab.size != size {
                tab.size = size;
                if let Some(session) = &tab.session {
                    session.resize(size.0, size.1);
                }
            }
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(session) = self.active_tab().and_then(|tab| tab.session.clone()) else { return };
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let paste = keystroke.key == "v" && (modifiers.platform || (modifiers.control && modifiers.shift));
        if paste {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                let bracketed = session.with_grid(|grid| grid.bracketed_paste()).unwrap_or(false);
                let _ = session.write(&paste_bytes(&text, bracketed));
            }
            cx.stop_propagation();
            return;
        }
        let press = KeyPress { key: &keystroke.key, key_char: keystroke.key_char.as_deref(), control: modifiers.control, alt: modifiers.alt, shift: modifiers.shift, platform: modifiers.platform };
        let application = session.with_grid(|grid| grid.application_cursor()).unwrap_or(false);
        if let Some(bytes) = key_bytes(press, application) {
            session.with_grid(|grid| grid.scroll_to_bottom());
            let _ = session.write(&bytes);
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted, foreground, accent, success, warning, danger) = (theme.border, theme.muted_foreground, theme.foreground, theme.accent, theme.success, theme.warning, theme.danger);
        let maximized = self.maximized;
        let max_tip = tr(cx, if maximized { "common:last.restore" } else { "common:last.maximize" });
        let close_tip = tr(cx, "common:last.closeEverySession");
        let close_word = tr(cx, "common:action.close");
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(border)
            .child(div().mr_1().text_color(muted).child(Icon::new(Lucide::SquareTerminal).size_3p5()))
            .child(div().flex_1().min_w_0().flex().items_center().gap_1().overflow_hidden().children(self.tabs.iter().map(|tab| {
                let active = self.active.as_deref() == Some(tab.key.as_str());
                let dot = match tab.state {
                    TabState::Opening => warning,
                    TabState::Live => success,
                    TabState::Ended(_) => muted,
                    TabState::Broken(_) => danger,
                };
                let detail = match &tab.state {
                    TabState::Ended(code) => format!("{} · exit {code}", tab.label),
                    TabState::Broken(reason) => format!("{} · {reason}", tab.label),
                    _ => tab.label.clone(),
                };
                let (activate, close) = (tab.key.clone(), tab.key.clone());
                let close_label = close_word.clone();
                div()
                    .id(SharedString::from(format!("terminal-tab-{}", tab.key)))
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded(px(4.))
                    .text_xs()
                    .when(active, |row| row.bg(accent).text_color(foreground))
                    .when(!active, |row| row.text_color(muted).hover(move |style| style.text_color(foreground)))
                    .child(
                        div()
                            .id(SharedString::from(format!("terminal-open-{}", tab.key)))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .py_1()
                            .pl_2()
                            .pr_1()
                            .cursor_pointer()
                            .tooltip(move |window, cx| Tooltip::new(detail.clone()).build(window, cx))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.active = Some(activate.clone());
                                this.focus.focus(window, cx);
                                cx.notify();
                            }))
                            .child(div().size(px(6.)).rounded_full().bg(dot))
                            .child(div().max_w(px(160.)).truncate().child(tab.label.clone()))
                            .test_support(),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("terminal-close-{}", tab.key)))
                            .mr_1()
                            .p(px(2.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|style| style.bg(gpui_kit::transparent_white().opacity(0.1)))
                            .aria_label(format!("{close_label} {}", tab.label))
                            .on_click(cx.listener(move |this, _, _, cx| this.close(&close, cx)))
                            .child(Icon::new(Lucide::X).size_3())
                            .test_support(),
                    )
                    .test_support()
            })))
            .child(
                div()
                    .id("terminal-maximize")
                    .p_1()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_color(muted)
                    .hover(move |style| style.bg(accent).text_color(foreground))
                    .tooltip(move |window, cx| Tooltip::new(max_tip.clone()).build(window, cx))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.maximized = !this.maximized;
                        cx.notify();
                    }))
                    .child(Icon::new(if maximized { Lucide::Minimize2 } else { Lucide::Maximize2 }).size_3p5())
                    .test_support(),
            )
            .child(
                div()
                    .id("terminal-close-all")
                    .p_1()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_color(muted)
                    .hover(move |style| style.bg(accent).text_color(foreground))
                    .tooltip(move |window, cx| Tooltip::new(close_tip.clone()).build(window, cx))
                    .on_click(cx.listener(|this, _, _, cx| this.close_all(cx)))
                    .child(Icon::new(Lucide::X).size_3p5())
                    .test_support(),
            )
    }

    fn render_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let cell_width = self.cell_width(window, cx);
        self.fit(window);
        let mono = cx.theme().mono_font_family.clone();
        let tab = self.active_tab();
        let screen = tab.and_then(|tab| tab.session.as_ref()).and_then(|session| session.with_grid(|grid| grid.screen()));
        let note = tab.and_then(|tab| match &tab.state {
            TabState::Broken(reason) => Some((reason.clone(), rgb(0xf87171))),
            TabState::Ended(code) => Some((format!("— session ended (exit {code}) —"), rgb(0x71717a))),
            _ => None,
        });
        let rows: Vec<AnyElement> = screen
            .as_ref()
            .map(|screen| {
                screen
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(n, runs)| {
                        let mut text = String::new();
                        let mut highlights = Vec::new();
                        for run in runs {
                            let start = text.len();
                            text.push_str(&run.text);
                            let style = HighlightStyle {
                                color: cell_color(run.fg),
                                background_color: cell_color(run.bg),
                                font_weight: run.bold.then_some(FontWeight::BOLD),
                                font_style: run.italic.then_some(FontStyle::Italic),
                                underline: run.underline.then(|| UnderlineStyle { thickness: px(1.), ..Default::default() }),
                                ..Default::default()
                            };
                            if style != HighlightStyle::default() {
                                highlights.push((start..text.len(), style));
                            }
                        }
                        div().id(("terminal-row", n)).h(px(LINE_HEIGHT)).whitespace_nowrap().aria_label(text.trim_end().to_string()).child(StyledText::new(text).with_highlights(highlights)).test_support().into_any_element()
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cursor = screen.as_ref().and_then(|screen| screen.cursor).filter(|_| self.focus.is_focused(window)).map(|(row, col)| {
            div().absolute().top(px(PADDING + row as f32 * LINE_HEIGHT)).left(px(PADDING) + cell_width * col as f32).w(cell_width).h(px(LINE_HEIGHT)).bg(rgb(FOREGROUND)).opacity(0.5)
        });
        let measured = self.measured.clone();
        div()
            .id("terminal-screen")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .p(px(PADDING))
            .bg(rgb(BACKGROUND))
            .text_color(rgb(FOREGROUND))
            .font_family(mono)
            .text_size(px(FONT_SIZE))
            .line_height(px(LINE_HEIGHT))
            .track_focus(&self.focus)
            .cursor_text()
            .on_click(cx.listener(|this, _, window, cx| this.focus.focus(window, cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.key_down(event, cx)))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let lines = (f32::from(event.delta.pixel_delta(px(LINE_HEIGHT)).y) / LINE_HEIGHT).round() as isize;
                if lines != 0 {
                    if let Some(session) = this.active_tab().and_then(|tab| tab.session.clone()) {
                        session.with_grid(|grid| grid.scroll(lines));
                        cx.notify();
                    }
                }
            }))
            .child(canvas(move |bounds, _, _| measured.set(Some(bounds)), |_, _, _, _| {}).absolute().inset_0())
            .children(rows)
            .children(cursor)
            .children(note.map(|(text, color)| div().id("terminal-note").text_color(color).child(text).test_support()))
            .test_support()
            .into_any_element()
    }
}

/// El fondo y el texto por defecto son los de la pantalla: no se pintan.
fn cell_color(color: CellColor) -> Option<Hsla> {
    let AnsiColor { r, g, b } = match color {
        CellColor::Default => return None,
        CellColor::Indexed(index) => AnsiColor::indexed(index),
        CellColor::Rgb(r, g, b) => AnsiColor { r, g, b },
    };
    Some(rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32).into())
}

impl Render for TerminalPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.tabs.is_empty() {
            return div().into_any_element();
        }
        let border = cx.theme().border;
        div()
            .id("terminal-panel")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(border)
            .map(|panel| if self.maximized { panel.flex_1().min_h_0() } else { panel.flex_none().h(px(DEFAULT_HEIGHT)) })
            .child(self.render_tabs(cx))
            .child(self.render_screen(window, cx))
            .test_support()
            .into_any_element()
    }
}
