//! El panel «Respuestas» de una página: los puntos que pide, lo que el equipo
//! y quien abrió un enlace contestaron en cada uno, y lo que se hace con ello
//! (contestar sin votar, marcar aplicado o descartado, el destino oculto)
//! (command-and-control-577, P9).
//!
//! Qué es un punto, cómo se lee, qué se manda y qué reglas pone el servidor lo
//! dice el core (`cac_core::doc_responses`, `DocShares`). Aquí se pinta, con una
//! regla que no se negocia: **lo que escribe alguien de fuera es dato**. Se
//! pinta como texto, nunca como markdown, y siempre dice «sin verificar».

use std::time::{Duration, Instant};

use cac_core::doc_responses::{STATUS_APPLIED, STATUS_DISCARDED, STATUS_OPEN};
use cac_core::{MemberPoint, MemberPointMessage, MemberPoints, NodeKind, SetPoint};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

/// El ancho del panel.
const PANEL_WIDTH: f32 = 440.;
/// Lo que espera cada vuelta de «avísame cuando llegue algo».
const WAIT_SECONDS: u32 = 20;
/// Si una espera vuelve sin nada antes de esto, se hace una pausa: un
/// servidor que contesta al momento no se machaca.
const MIN_TURN: Duration = Duration::from_secs(2);
/// Cuánto se espera tras un fallo antes de volver a preguntar.
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// En qué orden se enseñan los puntos: primero los que esperan que alguien
/// los aplique (hay algo de fuera después de su último estado), luego los
/// abiertos sin nada nuevo, luego lo ya resuelto y al final lo retirado de la
/// página. Dentro de cada grupo, el orden de la página.
pub fn order(points: &[MemberPoint]) -> Vec<usize> {
    let rank = |point: &MemberPoint| {
        if point.retired {
            3
        } else if point.status != STATUS_OPEN {
            2
        } else if point.pending {
            0
        } else {
            1
        }
    };
    let mut at: Vec<usize> = (0..points.len()).collect();
    at.sort_by_key(|&i| rank(&points[i]));
    at
}

/// La tarea que se le ofrece a un enlace nuevo: la que cita la página, si
/// cita **una sola** (dos tareas son dos preguntas, y adivinar cuál avisa a
/// quien no toca). Entra la lista de enlaces de lo que nombra a la página.
pub fn only_task(links: impl IntoIterator<Item = (bool, String)>) -> Option<String> {
    let mut found: Option<String> = None;
    for (from_task, link) in links {
        if !from_task {
            continue;
        }
        let cac_core::DocLink::Task { id } = cac_core::doc_link(&link) else { continue };
        match &found {
            Some(seen) if *seen != id => return None,
            _ => found = Some(id),
        }
    }
    found
}

/// Aplicado, con el commit si se dijo uno. Un commit en blanco es ninguno.
pub fn applied_change(sha: &str) -> SetPoint {
    let sha = sha.trim();
    SetPoint { status: Some(STATUS_APPLIED.into()), sha: (!sha.is_empty()).then(|| sha.to_string()), ..SetPoint::default() }
}

/// Descartado, con su motivo si se dijo uno.
pub fn discarded_change(note: &str) -> SetPoint {
    let note = note.trim();
    SetPoint { status: Some(STATUS_DISCARDED.into()), note: (!note.is_empty()).then(|| note.to_string()), ..SetPoint::default() }
}

pub fn reopened_change() -> SetPoint {
    SetPoint { status: Some(STATUS_OPEN.into()), ..SetPoint::default() }
}

pub fn target_change(target: &str) -> SetPoint {
    SetPoint { target: Some(target.trim().to_string()), ..SetPoint::default() }
}

/// Qué se dice de un veredicto: en un `elegir`, rechazar es no querer ninguna.
fn verdict_key(kind: &str, verdict: &str) -> Option<&'static str> {
    match verdict {
        "approve" => Some("work:docPoints.yes"),
        "reject" if kind == "elegir" => Some("work:docPoints.noOption"),
        "reject" => Some("work:docPoints.no"),
        _ => None,
    }
}

/// Lo que votó cada quien, en una línea: «Ana: sí · Pato: no», o la opción
/// que eligió. Un desacuerdo se tiene que **ver** como desacuerdo.
fn votes_line(point: &MemberPoint, here: cac_core::Locale) -> String {
    let said = |key: &str| cac_core::text(here, key);
    point
        .consensus
        .votes
        .iter()
        .map(|vote| {
            let answer = if !vote.choice.is_empty() {
                vote.choice.clone()
            } else {
                verdict_key(&point.kind, &vote.verdict).map(said).unwrap_or_default()
            };
            if answer.is_empty() {
                vote.name.clone()
            } else {
                format!("{}: {answer}", vote.name)
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// La línea de consenso de un punto: qué dicen las respuestas, en palabras, y
/// quién dijo qué. Vacía si nadie contestó.
pub fn consensus_line(point: &MemberPoint, here: cac_core::Locale) -> String {
    if point.consensus.state == "none" || point.consensus.state.is_empty() {
        return String::new();
    }
    let state = cac_core::text(here, &format!("work:docPoints.consensus.{}", point.consensus.state));
    let votes = votes_line(point, here);
    if votes.is_empty() {
        state
    } else {
        format!("{state} — {votes}")
    }
}

/// A qué se pone el nombre de un estado para pintarlo.
fn state_key(point: &MemberPoint) -> String {
    format!("work:docPoints.state.{}", point.shown_state())
}

/// Qué punto o hilo está abierto en el panel: uno, o la página entera.
#[derive(Clone, PartialEq, Eq)]
enum Open {
    Point(String),
    General,
}

/// Los puntos de una página y lo que se contestó en cada uno.
pub struct PointsPanel {
    kind: NodeKind,
    owner_id: String,
    page_id: String,
    /// `None` mientras llegan.
    points: Option<MemberPoints>,
    problem: Option<String>,
    /// Si el panel se está enseñando. Mientras no, no se escucha.
    shown: bool,
    watching: bool,
    open: Option<Open>,
    busy: bool,
    reply: Entity<TextareaState>,
    sha: Entity<InputState>,
    note: Entity<InputState>,
    target: Entity<InputState>,
    focus: FocusHandle,
}

impl PointsPanel {
    pub fn new(kind: NodeKind, owner_id: String, page_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let reply = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder(tr(cx, "work:docPoints.replyPlaceholder")));
        let sha = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "work:docPoints.shaPlaceholder")));
        let note = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "work:docPoints.notePlaceholder")));
        let target = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx, "work:docPoints.targetNone")));
        let mut panel = Self {
            kind,
            owner_id,
            page_id,
            points: None,
            problem: None,
            shown: false,
            watching: false,
            open: None,
            busy: false,
            reply,
            sha,
            note,
            target,
            focus: cx.focus_handle(),
        };
        panel.load(cx).detach();
        panel
    }

    pub fn page_id(&self) -> &str {
        &self.page_id
    }

    #[cfg(test)]
    pub fn target_value(&self, cx: &App) -> String {
        self.target.read(cx).value().to_string()
    }

    #[cfg(test)]
    pub fn is_listening(&self) -> bool {
        self.watching
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Cuántos puntos esperan que alguien los aplique, o `None` si no hay
    /// nada que enseñar (sin puntos, o sin permiso para verlos).
    pub fn unapplied(&self) -> Option<usize> {
        self.points.as_ref().filter(|points| !points.points.is_empty()).map(MemberPoints::unapplied)
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        if shown {
            self.focus.focus(window, cx);
            self.load(cx).detach();
            self.watch(cx);
        }
        cx.notify();
    }

    /// Lee los puntos enteros. Una lectura entera y no con `since`: los puntos
    /// y sus hilos son pocos, y así un cambio de estado o un punto retirado
    /// nunca queda a medias.
    fn load(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let (kind, owner, page) = (self.kind, self.owner_id.clone(), self.page_id.clone());
        let read = Backend::ask(cx, move |core| async move { core.doc_shares().list_points(kind, &owner, &page, 0, false, None).await });
        cx.spawn(async move |this, cx| {
            let Ok(read) = read.await else { return };
            this.update(cx, |this, cx| {
                match read {
                    Ok(points) => {
                        this.points = Some(points);
                        this.problem = None;
                    }
                    Err(error) => {
                        this.points.get_or_insert_with(MemberPoints::default);
                        this.problem = Some(error_text(cx, &error, "work:docPoints.errLoad"));
                    }
                }
                cx.notify();
            })
            .ok();
        })
    }

    /// Mientras el panel está abierto, espera a que llegue algo y lo trae. El
    /// servidor retiene la petición hasta que hay algo nuevo (o hasta el
    /// corte): aquí sólo se repite.
    fn watch(&mut self, cx: &mut Context<Self>) {
        if self.watching {
            return;
        }
        self.watching = true;
        cx.spawn(async move |this, cx| loop {
            let Ok(Some((kind, owner, page, since))) =
                this.update(cx, |this, _| this.shown.then(|| (this.kind, this.owner_id.clone(), this.page_id.clone(), this.points.as_ref().map_or(0, |points| points.cursor))))
            else {
                // Cerrado: de vuelta a abrir, `watch` arranca otro lazo.
                this.update(cx, |this, _| this.watching = false).ok();
                break;
            };
            let started = Instant::now();
            let waited = this.update(cx, |_, cx| Backend::ask(cx, move |core| async move { core.doc_shares().wait_points(kind, &owner, &page, since, WAIT_SECONDS).await }));
            let Ok(waited) = waited else { break };
            let Ok(waited) = waited.await else { break };
            let pause = match &waited {
                Err(_) => Some(RETRY_AFTER),
                Ok(wait) if !wait.new && started.elapsed() < MIN_TURN => Some(MIN_TURN),
                Ok(_) => None,
            };
            // Se espera a la lectura: el cursor de la siguiente espera es el
            // de lo leído, y con el viejo volvería al momento.
            if matches!(&waited, Ok(wait) if wait.new) {
                if let Ok(read) = this.update(cx, |this, cx| this.load(cx)) {
                    read.await;
                }
            }
            if let Some(pause) = pause {
                cx.background_executor().timer(pause).await;
            }
        })
        .detach();
    }

    fn select(&mut self, which: Open, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.open.clone();
        self.open = if was.as_ref() == Some(&which) { None } else { Some(which.clone()) };
        let target = match (&self.open, self.points.as_ref()) {
            (Some(Open::Point(id)), Some(points)) => points.points.iter().find(|point| &point.id == id).and_then(|point| point.target.clone()).unwrap_or_default(),
            _ => String::new(),
        };
        self.reply.update(cx, |input, cx| input.set_value("", window, cx));
        self.sha.update(cx, |input, cx| input.set_value("", window, cx));
        self.note.update(cx, |input, cx| input.set_value("", window, cx));
        self.target.update(cx, |input, cx| input.set_value(target, window, cx));
        cx.notify();
    }

    /// Contesta en el punto abierto (o en la página entera). Sin votar: el
    /// equipo propone.
    fn send_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.clone() else { return };
        if self.busy {
            return;
        }
        let body = self.reply.read(cx).value().to_string();
        let point = match open {
            Open::Point(id) => id,
            Open::General => String::new(),
        };
        self.busy = true;
        self.problem = None;
        cx.notify();
        let (kind, owner, page) = (self.kind, self.owner_id.clone(), self.page_id.clone());
        let sent = Backend::ask(cx, move |core| async move { core.doc_shares().reply_point(kind, &owner, &page, &point, &body, None).await });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(sent) = sent.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match sent {
                    Ok(_) => {
                        this.reply.update(cx, |input, cx| input.set_value("", window, cx));
                        this.load(cx).detach();
                    }
                    Err(error) => this.problem = Some(error_text(cx, &error, "work:docPoints.errReply")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Cambia el estado o el destino de un punto, y vuelve a leer.
    fn change(&mut self, point: String, change: SetPoint, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.problem = None;
        cx.notify();
        let (kind, owner, page) = (self.kind, self.owner_id.clone(), self.page_id.clone());
        let set = Backend::ask(cx, move |core| async move { core.doc_shares().set_point(kind, &owner, &page, &point, &change).await });
        cx.spawn(async move |this, cx| {
            let Ok(set) = set.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match set {
                    Ok(_) => this.load(cx).detach(),
                    Err(error) => this.problem = Some(error_text(cx, &error, "work:docPoints.errSet")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Baja un adjunto y lo abre con lo que el sistema tenga. Lo pudo subir
    /// alguien sin cuenta: `host` sólo lo abre si es de un tipo que se abre.
    fn open_attachment(&mut self, message: &MemberPointMessage, n: usize, cx: &mut Context<Self>) {
        let Some(file) = message.files().get(n).cloned() else { return };
        let id = message.id.clone();
        let fetched = Backend::ask(cx, move |core| async move {
            crate::files::fetch_for_opening(&std::env::temp_dir(), &file.file_name, |target| async move {
                let bytes = core.doc_shares().point_message_attachment(&id, n).await?;
                std::fs::write(&target, bytes).map_err(|error| cac_core::ApiError::Network(error.to_string()))
            })
            .await
        });
        cx.spawn(async move |this, cx| {
            let Ok(fetched) = fetched.await else { return };
            this.update(cx, |this, cx| match fetched {
                Ok(path) => crate::files::open_with_system(&path, cx, |this: &mut Self, line, cx| {
                    this.problem = Some(line);
                    cx.notify();
                }),
                Err(_) => {
                    this.problem = Some(tr(cx, "work:docPoints.attachmentFailed"));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn render_message(&self, scope: &str, kind: &str, message: &MemberPointMessage, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border, chip) = (theme.muted_foreground, theme.border, theme.muted);
        let here = locale(cx);
        let when = cac_core::local_moment(&message.created_at, here, &chrono::Local);
        let name = if message.author.name.trim().is_empty() { tr(cx, "work:docs.someone") } else { message.author.name.clone() };
        let id = SharedString::from(format!("doc-point-msg-{scope}-{}", message.seq));
        if message.is_status_line() {
            let state = tr(cx, &format!("work:docPoints.state.{}", message.status.as_deref().unwrap_or("pending")));
            let said = cac_core::text_with(here, "work:docPoints.statusLine", &[("name", &name), ("state", &state)]);
            return div().id(id).leading_xs().text_color(muted).aria_label(said.clone()).child(said).test_support().into_any_element();
        }
        let outside = message.is_outside_answer();
        let mut lines: Vec<String> = Vec::new();
        if let Some(choice) = message.choice.as_deref().filter(|choice| !choice.is_empty()) {
            lines.push(choice.to_string());
        } else if let Some(verdict) = message.verdict.as_deref() {
            if let Some(key) = verdict_key(kind, verdict) {
                lines.push(tr(cx, key));
            }
        }
        if let Some(text) = message.amended_text.as_deref().filter(|text| !text.is_empty()) {
            lines.push(cac_core::text_with(here, "work:docPoints.proposes", &[("text", text)]));
        }
        if let Some(body) = message.body.as_deref().filter(|body| !body.is_empty()) {
            lines.push(body.to_string());
        }
        let said = lines.join(" · ");
        let seq = message.seq;
        let attach: Vec<_> = message
            .files()
            .into_iter()
            .enumerate()
            .map(|(n, file)| {
                let label = cac_core::text_with(here, "work:docPoints.attachment", &[("name", &file.file_name)]);
                let message = message.clone();
                Button::new(SharedString::from(format!("doc-point-attach-{scope}-{seq}-{n}")))
                    .outline()
                    .small()
                    .icon(Icon::new(Lucide::Paperclip))
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.open_attachment(&message, n, cx)))
            })
            .collect();
        div()
            .id(id)
            .aria_label(said)
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .px_2()
            .py_1p5()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .leading_xs()
                    .child(div().font_weight(FontWeight::MEDIUM).child(name))
                    .child(div().text_color(muted).child(when))
                    .when(message.author.via_agent, |this| this.child(div().text_color(muted).child(tr(cx, "work:docPoints.viaAgent"))))
                    // Lo de fuera es dato sin verificar, siempre dicho.
                    .when(outside, |this| {
                        let said = tr(cx, "work:docPoints.unverified");
                        this.child(
                            div()
                                .id(SharedString::from(format!("doc-point-unverified-{scope}-{seq}")))
                                .px_1p5()
                                .rounded(px(4.))
                                .bg(chip)
                                .aria_label(said.clone())
                                .child(said)
                                .test_support(),
                        )
                    })
                    .when(message.base_hash_stale || message.stale, |this| this.child(div().text_color(muted).child(tr(cx, "work:docPoints.staleMessage")))),
            )
            // Texto y nada más: lo escribió quien tiene el enlace.
            .children(lines.into_iter().map(|line| div().leading_sm().child(line)))
            .children(attach)
            .test_support()
            .into_any_element()
    }

    fn render_thread(&self, scope: &str, kind: &str, messages: &[MemberPointMessage], cx: &mut Context<Self>) -> Vec<AnyElement> {
        messages.iter().map(|message| self.render_message(scope, kind, message, cx)).collect()
    }

    /// Lo que se hace con el punto abierto: contestar y marcarlo.
    fn render_actions(&self, point: Option<&MemberPoint>, scope: String, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let sending = tr(cx, if self.busy { "work:docPoints.sending" } else { "work:docPoints.send" });
        let id = point.map(|point| point.id.clone());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().id(SharedString::from(format!("doc-point-reply-{scope}"))).child(Textarea::new(&self.reply)).test_support())
            .child(
                div().flex().justify_end().child(
                    Button::new("doc-point-send")
                        .primary()
                        .small()
                        .icon(Icon::new(Lucide::Send))
                        .label(sending)
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.send_reply(window, cx))),
                ),
            )
            .children(point.map(|point| {
                let status = point.status.clone();
                let target_id = id.clone().unwrap_or_default();
                let (apply_id, discard_id, reopen_id) = (target_id.clone(), target_id.clone(), target_id.clone());
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().leading_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(tr(cx, "work:docPoints.target")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(Input::new(&self.target).id("doc-point-target-input")))
                            .child(
                                Button::new("doc-point-target-save")
                                    .outline()
                                    .small()
                                    .label(tr(cx, "work:docPoints.targetSave"))
                                    .disabled(self.busy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let change = target_change(&this.target.read(cx).value());
                                        this.change(target_id.clone(), change, cx);
                                    })),
                            ),
                    )
                    .when(status == STATUS_OPEN, |this| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().min_w_0().child(Input::new(&self.sha).id("doc-point-sha-input")))
                                .child(
                                    Button::new("doc-point-apply")
                                        .primary()
                                        .small()
                                        .icon(Icon::new(Lucide::Check))
                                        .label(tr(cx, "work:docPoints.apply"))
                                        .disabled(self.busy)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let change = applied_change(&this.sha.read(cx).value());
                                            this.change(apply_id.clone(), change, cx);
                                        })),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().min_w_0().child(Input::new(&self.note).id("doc-point-note-input")))
                                .child(
                                    Button::new("doc-point-discard")
                                        .outline()
                                        .small()
                                        .icon(Icon::new(Lucide::X))
                                        .label(tr(cx, "work:docPoints.discard"))
                                        .disabled(self.busy)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let change = discarded_change(&this.note.read(cx).value());
                                            this.change(discard_id.clone(), change, cx);
                                        })),
                                ),
                        )
                    })
                    .when(status != STATUS_OPEN, |this| {
                        this.child(
                            div().flex().child(
                                Button::new("doc-point-reopen")
                                    .outline()
                                    .small()
                                    .icon(Icon::new(Lucide::RotateCcwClock))
                                    .label(tr(cx, "work:docPoints.reopen"))
                                    .disabled(self.busy)
                                    .on_click(cx.listener(move |this, _, _, cx| this.change(reopen_id.clone(), reopened_change(), cx))),
                            ),
                        )
                    })
            }))
            .into_any_element()
    }

    fn render_point(&self, point: &MemberPoint, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border, chip, foreground) = (theme.muted_foreground, theme.border, theme.muted, theme.foreground);
        let here = locale(cx);
        let opened = self.open == Some(Open::Point(point.id.clone()));
        let state = tr(cx, &state_key(point));
        let consensus = consensus_line(point, here);
        let toggle = point.id.clone();
        let (shown, text) = (point.id.clone(), point.text.clone());
        let id = SharedString::from(format!("doc-point-{}", point.id));
        div()
            .id(SharedString::from(format!("doc-point-box-{}", point.id)))
            .flex()
            .flex_col()
            .gap_2()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .p_2()
            .child(
                div()
                    .id(id)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .cursor_pointer()
                    .hover(move |style| style.bg(chip.opacity(0.4)))
                    .on_click(cx.listener(move |this, _, window, cx| this.select(Open::Point(toggle.clone()), window, cx)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .leading_xs()
                            .child(div().px_1p5().rounded(px(4.)).bg(chip).font_weight(FontWeight::MEDIUM).child(shown))
                            .child(div().id(SharedString::from(format!("doc-point-state-{}", point.id))).text_color(muted).aria_label(state.clone()).child(state).test_support())
                            .when(point.retired, |this| this.child(div().text_color(muted).child(tr(cx, "work:docPoints.retired"))))
                            .when(point.pending && point.status == STATUS_OPEN, |this| this.child(Icon::new(Lucide::Bell).size_3().text_color(foreground))),
                    )
                    .child(div().leading_sm().child(text))
                    .when(!consensus.is_empty(), |this| {
                        this.child(div().id(SharedString::from(format!("doc-point-consensus-{}", point.id))).leading_xs().text_color(muted).aria_label(consensus.clone()).child(consensus).test_support())
                    })
                    .test_support(),
            )
            .when(opened, |this| {
                let mut notes: Vec<String> = Vec::new();
                if !point.status_note.is_empty() {
                    notes.push(cac_core::text_with(here, "work:docPoints.noteIs", &[("note", &point.status_note)]));
                }
                if !point.applied_sha.is_empty() {
                    notes.push(cac_core::text_with(here, "work:docPoints.shaIs", &[("sha", &point.applied_sha)]));
                }
                let thread = self.render_thread(&point.id, &point.kind, &point.messages, cx);
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .when(point.stale, |this| this.child(div().leading_xs().text_color(muted).child(tr(cx, "work:docPoints.stale"))))
                        .children(notes.into_iter().map(|note| div().leading_xs().text_color(muted).child(note)))
                        .children(thread)
                        .child(self.render_actions(Some(point), point.id.clone(), cx)),
                )
            })
            .into_any_element()
    }
}

impl Render for PointsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground, muted, border, danger) = (theme.background, theme.foreground, theme.muted_foreground, theme.border, theme.danger);
        let points = self.points.clone();
        let count = points.as_ref().map_or(0, MemberPoints::unapplied);
        let rows: Vec<AnyElement> = match &points {
            Some(points) => order(&points.points).into_iter().map(|at| self.render_point(&points.points[at], cx)).collect(),
            None => Vec::new(),
        };
        let none = points.as_ref().is_some_and(|points| points.points.is_empty());
        let general_open = self.open == Some(Open::General);
        let general_messages = points.as_ref().map(|points| points.general.clone()).unwrap_or_default();
        let general_thread = if general_open { self.render_thread("general", "", &general_messages, cx) } else { Vec::new() };
        let counted = cac_core::text_with(locale(cx), "work:docPoints.unapplied", &[("count", &count.to_string())]);
        let general = div()
            .id("doc-point-box-general")
            .flex()
            .flex_col()
            .gap_2()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .p_2()
            .child(
                div()
                    .id("doc-point-general")
                    .cursor_pointer()
                    .leading_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .on_click(cx.listener(|this, _, window, cx| this.select(Open::General, window, cx)))
                    .child(tr(cx, "work:docPoints.general"))
                    .test_support(),
            )
            .when(general_open, |this| {
                this.when(general_messages.is_empty(), |this| this.child(div().leading_xs().text_color(muted).child(tr(cx, "work:docPoints.generalNone"))))
                    .children(general_thread)
                    .child(self.render_actions(None, "general".to_string(), cx))
            });
        div()
            .id("doc-responses-panel")
            .test_support()
            .track_focus(&self.focus)
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(PANEL_WIDTH))
            .max_w_full()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(border)
            .bg(background)
            .text_color(foreground)
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .h(px(48.))
                    .px_4()
                    .border_b_1()
                    .border_color(border)
                    .child(div().font_weight(FontWeight::MEDIUM).leading_sm().child(tr(cx, "work:docPoints.title")))
                    .child(div().id("doc-responses-count").leading_xs().text_color(muted).aria_label(counted.clone()).child(counted).test_support())
                    .child(
                        div().ml_auto().child(
                            Button::new("doc-responses-close")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(Lucide::X))
                                .tooltip(tr(cx, "work:docPoints.close"))
                                .on_click(cx.listener(|this, _, window, cx| this.show(false, window, cx))),
                        ),
                    ),
            )
            .child(
                div()
                    .id("doc-responses-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .children(self.problem.clone().map(|problem| div().id("doc-responses-problem").leading_xs().text_color(danger).aria_label(problem.clone()).child(problem).test_support()))
                    .when(points.is_none(), |this| this.child(div().leading_sm().text_color(muted).child(tr(cx, "work:docPoints.loading"))))
                    .when(none, |this| this.child(div().id("doc-responses-none").leading_sm().text_color(muted).child(tr(cx, "work:docPoints.none")).test_support()))
                    .children(rows)
                    .when(points.is_some(), |this| this.child(general)),
            )
    }
}

#[cfg(test)]
mod tests {
    // Sin `use super::*`: el glob de `gpui_kit` trae su macro `test`.
    use super::{applied_change, consensus_line, discarded_change, only_task, order, reopened_change, target_change};
    use cac_core::doc_responses::{ConsensusVote, PointConsensus};
    use cac_core::{MemberPoint, SetPoint};

    fn point(id: &str, status: &str, pending: bool, retired: bool) -> MemberPoint {
        MemberPoint { id: id.into(), kind: "aprobar".into(), status: status.into(), pending, retired, ..Default::default() }
    }

    /// Lo que espera una decisión va primero; lo retirado, al final; y dentro
    /// de cada grupo se respeta el orden de la página.
    ///
    /// Roturas que atrapa: dejar el orden de la página; poner lo retirado
    /// antes que lo resuelto; tratar un punto ya aplicado con algo nuevo de
    /// fuera como si esperara; reordenar dentro del grupo.
    #[test]
    fn what_waits_for_a_decision_goes_first_and_what_was_retired_last() {
        let points = vec![
            point("a", "open", false, false),
            point("b", "applied", true, false),
            point("c", "open", true, false),
            point("d", "open", true, true),
            point("e", "discarded", false, false),
            point("f", "open", true, false),
            point("g", "open", false, false),
        ];
        let ids: Vec<&str> = order(&points).into_iter().map(|at| points[at].id.as_str()).collect();
        assert_eq!(ids, ["c", "f", "a", "g", "b", "e", "d"]);
    }

    /// La tarea se ofrece sólo si la página cita una; las que no son de tarea
    /// no cuentan, y la misma dos veces es una.
    ///
    /// Roturas que atrapar: ofrecer la primera de dos; contar un enlace que
    /// no es de una tarea; contar dos veces la misma como si fueran dos.
    #[test]
    fn a_task_is_offered_only_when_the_page_cites_exactly_one() {
        let task = |id: &str| (true, format!("/tasks?task={id}"));
        assert_eq!(only_task([task("t1")]), Some("t1".to_string()));
        assert_eq!(only_task([task("t1"), task("t1")]), Some("t1".to_string()));
        assert_eq!(only_task([task("t1"), task("t2")]), None);
        assert_eq!(only_task([(false, "/tasks?doc=space:s1".to_string()), task("t1")]), Some("t1".to_string()));
        assert_eq!(only_task([(false, "/tasks?task=t9".to_string())]), None);
        assert_eq!(only_task(Vec::new()), None);
    }

    /// Aplicado sin commit no manda commit; con commit, el recortado; el
    /// descartado lleva su motivo; el destino va solo.
    ///
    /// Roturas que atrapa: mandar un commit de espacios; perder el motivo de
    /// un descartado; que reabrir o el destino manden otro estado; que el
    /// destino no se recorte.
    #[test]
    fn each_mark_sends_only_what_it_means() {
        assert_eq!(applied_change("  "), SetPoint { status: Some("applied".into()), ..SetPoint::default() });
        assert_eq!(applied_change(" abc123 ").sha.as_deref(), Some("abc123"));
        assert_eq!(discarded_change("ya no aplica"), SetPoint { status: Some("discarded".into()), note: Some("ya no aplica".into()), ..SetPoint::default() });
        assert_eq!(discarded_change("").note, None);
        assert_eq!(reopened_change(), SetPoint { status: Some("open".into()), ..SetPoint::default() });
        assert_eq!(target_change(" a.md "), SetPoint { target: Some("a.md".into()), ..SetPoint::default() });
    }

    /// Un desacuerdo dice quién votó qué, y nadie contestó es una línea vacía.
    ///
    /// Roturas que atrapa: mostrar sólo el estado sin los votos; escribir «sí»
    /// por una opción elegida; devolver texto cuando no hay respuestas.
    #[test]
    fn a_disagreement_says_who_said_what() {
        let here = cac_core::Locale::Es;
        let vote = |name: &str, verdict: &str, choice: &str| ConsensusVote { name: name.into(), verdict: verdict.into(), choice: choice.into() };
        let mut one = point("1", "open", true, false);
        one.consensus = PointConsensus { state: "disagreement".into(), votes: vec![vote("Ana", "approve", ""), vote("Pato", "reject", "")], ..Default::default() };
        assert_eq!(consensus_line(&one, here), "Sin acuerdo — Ana: sí · Pato: no");
        one.consensus = PointConsensus { state: "agreement".into(), votes: vec![vote("Ana", "", "B")], ..Default::default() };
        assert_eq!(consensus_line(&one, here), "De acuerdo — Ana: B");
        one.consensus = PointConsensus { state: "none".into(), ..Default::default() };
        assert_eq!(consensus_line(&one, here), "");
    }
}
