//! «Conectar esta PC»: deja en el llavero el acceso con el que las sesiones de
//! Claude de esta máquina escuchan, y enseña el QR con el que entra el
//! teléfono (command-and-control-738).

use std::time::Duration;

use cac_core::{LinkedPc, PcLinkState, PcLinkTicket, PcPhone};
use cac_mcp::pc::{PcCredential, Stored};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::*;

use crate::backend::Backend;
use crate::connect::McpSetup;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

const POLL: Duration = Duration::from_secs(2);

pub struct LinkedPcClosed;

pub struct LinkedPcView {
    /// La computadora de esta máquina, si ya está conectada.
    pc: Option<LinkedPc>,
    loaded: bool,
    stored: Option<Stored>,
    ticket: Option<PcLinkTicket>,
    link: Option<PcLinkState>,
    phones: Vec<PcPhone>,
    busy: bool,
    problem: Option<String>,
    focus: FocusHandle,
    /// Pregunta por el QR mientras la ventana está abierta; soltarla la para.
    poll: Option<Task<()>>,
}

impl EventEmitter<LinkedPcClosed> for LinkedPcView {}

impl Focusable for LinkedPcView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// El llavero bloquea y no admite correr dentro de tokio: en su propio hilo.
async fn off_runtime<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (answer, receiver) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = answer.send(work());
    });
    receiver.await.ok()
}

impl LinkedPcView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { pc: None, loaded: false, stored: None, ticket: None, link: None, phones: Vec::new(), busy: false, problem: None, focus: cx.focus_handle(), poll: None }
    }

    pub fn opened(&mut self, cx: &mut Context<Self>) {
        (self.pc, self.stored, self.ticket, self.link) = (None, None, None, None);
        (self.loaded, self.busy, self.problem) = (false, false, None);
        self.phones.clear();
        let answer = Backend::ask(cx, |core| async move {
            let here = off_runtime(cac_mcp::pc::load).await.flatten().map(|credential| credential.pc_id);
            let pcs = core.linked_pcs().await?;
            let pc = pcs.into_iter().find(|pc| Some(&pc.id) == here.as_ref());
            let phones = match &pc {
                Some(pc) => core.pc_phones(&pc.id).await?,
                None => Vec::new(),
            };
            Ok::<_, cac_core::ApiError>((pc, phones))
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.loaded = true;
                match result {
                    Ok((pc, phones)) => (this.pc, this.phones) = (pc, phones),
                    Err(error) => this.problem = Some(error_text(cx, &error, "common:pc.linkFailed")),
                }
                if this.pc.is_some() {
                    this.new_qr(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn closed(&mut self) {
        // Un QR que ya no se ve no sigue preguntando.
        self.poll = None;
        self.ticket = None;
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        let Some(url) = cx.try_global::<McpSetup>().map(|setup| setup.server_url.clone()) else { return };
        self.busy = true;
        self.problem = None;
        let name = crate::system::device_name();
        let failed = tr(cx, "common:pc.linkFailed");
        let answer = Backend::ask(cx, |core| async move {
            let access = core.connect_pc(&name, std::env::consts::OS).await.map_err(Ok)?;
            let credential = PcCredential { url, token: access.token, pc_id: access.pc.id.clone(), name: access.pc.name.clone() };
            let stored = off_runtime(move || cac_mcp::pc::store(&credential)).await;
            match stored {
                Some(Ok(stored)) => Ok((access.pc, stored)),
                // Sin dónde guardarlo, la conexión no sirve: se deshace.
                other => {
                    let _ = core.disconnect_pc(&access.pc.id).await;
                    Err(Err::<cac_core::ApiError, String>(other.and_then(Result::err).unwrap_or_default()))
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok((pc, stored)) => {
                        (this.pc, this.stored) = (Some(pc), Some(stored));
                        this.new_qr(cx);
                    }
                    Err(Ok(error)) => this.problem = Some(error_text(cx, &error, "common:pc.linkFailed")),
                    Err(Err(reason)) => this.problem = Some(format!("{failed} {reason}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn new_qr(&mut self, cx: &mut Context<Self>) {
        let Some(pc_id) = self.pc.as_ref().map(|pc| pc.id.clone()) else { return };
        (self.ticket, self.link, self.problem) = (None, None, None);
        let answer = Backend::ask(cx, |core| async move { core.create_pc_link(&pc_id).await });
        self.poll = Some(cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            let go = this.update(cx, |this, cx| {
                match result {
                    Ok(ticket) => this.ticket = Some(ticket),
                    Err(error) => this.problem = Some(error_text(cx, &error, "common:pc.linkFailed")),
                }
                cx.notify();
                this.ticket.is_some()
            });
            if !matches!(go, Ok(true)) {
                return;
            }
            loop {
                cx.background_executor().timer(POLL).await;
                let Ok(answer) = this.update(cx, |this, cx| this.ask_link(cx)) else { return };
                let Some(answer) = answer else { return };
                let Ok(result) = answer.await else { return };
                if this.update(cx, |this, cx| this.link_seen(result, cx)).is_err() {
                    return;
                }
            }
        }));
    }

    fn ids(&self) -> Option<(String, String)> {
        Some((self.pc.as_ref()?.id.clone(), self.ticket.as_ref()?.link_id.clone()))
    }

    /// `None` cuando el QR ya terminó y no queda nada que preguntar.
    fn ask_link(&self, cx: &App) -> Option<tokio::sync::oneshot::Receiver<Result<(PcLinkState, Vec<PcPhone>), cac_core::ApiError>>> {
        if matches!(self.link.as_ref().map(|link| link.status.as_str()), Some("done" | "rejected" | "expired")) {
            return None;
        }
        let (pc_id, link_id) = self.ids()?;
        Some(Backend::ask(cx, |core| async move {
            let state = core.pc_link_state(&pc_id, &link_id).await?;
            let phones = core.pc_phones(&pc_id).await?;
            Ok((state, phones))
        }))
    }

    fn link_seen(&mut self, result: Result<(PcLinkState, Vec<PcPhone>), cac_core::ApiError>, cx: &mut Context<Self>) {
        // Un fallo de red se vuelve a intentar en la vuelta siguiente.
        if let Ok((state, phones)) = result {
            (self.link, self.phones) = (Some(state), phones);
            cx.notify();
        }
    }

    fn decide(&mut self, allow: bool, cx: &mut Context<Self>) {
        let Some((pc_id, link_id)) = self.ids() else { return };
        self.busy = true;
        let answer = Backend::ask(cx, move |core| async move { core.decide_pc_link(&pc_id, &link_id, allow).await });
        self.after(answer, cx, |_, _| {});
    }

    fn remove_phone(&mut self, phone_id: String, cx: &mut Context<Self>) {
        let Some(pc_id) = self.pc.as_ref().map(|pc| pc.id.clone()) else { return };
        self.busy = true;
        let removed = phone_id.clone();
        let answer = Backend::ask(cx, |core| async move { core.revoke_pc_phone(&pc_id, &phone_id).await });
        self.after(answer, cx, move |this, _| this.phones.retain(|phone| phone.id != removed));
    }

    fn disconnect(&mut self, cx: &mut Context<Self>) {
        let Some(pc_id) = self.pc.as_ref().map(|pc| pc.id.clone()) else { return };
        self.busy = true;
        let answer = Backend::ask(cx, |core| async move {
            core.disconnect_pc(&pc_id).await?;
            off_runtime(cac_mcp::pc::forget).await;
            Ok::<_, cac_core::ApiError>(())
        });
        self.after(answer, cx, |this, _| {
            this.closed();
            (this.pc, this.stored, this.link) = (None, None, None);
            this.phones.clear();
        });
    }

    fn after(
        &mut self,
        answer: tokio::sync::oneshot::Receiver<Result<(), cac_core::ApiError>>,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => done(this, cx),
                    Err(error) => this.problem = Some(error_text(cx, &error, "common:pc.linkFailed")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn render_link(&self, cx: &mut Context<Self>) -> Div {
        let here = locale(cx);
        let muted = cx.theme().muted_foreground;
        let column = div().w_full().flex().flex_col().items_center().gap_2();
        let again = Button::new("pc-new-qr").outline().small().label(tr(cx, "common:pc.newQr")).on_click(cx.listener(|this, _, _, cx| this.new_qr(cx)));
        let line = |id: &'static str, text: String| div().id(id).test_support().w_full().leading_sm().child(text);
        let Some(ticket) = &self.ticket else { return column };
        match self.link.as_ref().map(|link| (link.status.as_str(), link)) {
            None | Some(("waiting", _)) => column
                .child(qr_code(&ticket.qr))
                .child(div().w_full().leading_xs().text_color(muted).child(tr(cx, "common:pc.qrHint"))),
            Some(("claimed", link)) => column
                .child(line("pc-wants", cac_core::text_with(here, "common:pc.wants", &[("phone", &link.device_name), ("check", &link.check)])))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(Button::new("pc-allow").primary().small().label(tr(cx, "common:pc.allow")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.decide(true, cx))))
                        .child(Button::new("pc-deny").outline().small().label(tr(cx, "common:pc.deny")).disabled(self.busy).on_click(cx.listener(|this, _, _, cx| this.decide(false, cx)))),
                ),
            Some(("confirmed" | "done", _)) => column.child(line("pc-linked", tr(cx, "common:pc.linked"))).child(again),
            Some(("rejected", _)) => column.child(line("pc-denied", tr(cx, "common:pc.denied"))).child(again),
            Some(_) => column.child(line("pc-expired", tr(cx, "common:pc.qrExpired"))).child(again),
        }
    }
}

/// Los tramos oscuros de cada fila, ya con su margen blanco: uno por tramo y no
/// un cuadro por módulo.
fn qr_runs(text: &str) -> Option<(usize, Vec<(usize, usize, usize)>)> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let width = code.width();
    let cells = code.to_colors();
    let mut runs = Vec::new();
    for (row, line) in cells.chunks(width).enumerate() {
        let mut column = 0;
        while column < width {
            let start = column;
            while column < width && line[column] == qrcode::Color::Dark {
                column += 1;
            }
            if column > start {
                runs.push((row, start, column - start));
            }
            column += 1;
        }
    }
    Some((width, runs))
}

/// Negro sobre blanco con cualquier tema: una cámara no lee lo invertido.
fn qr_code(text: &str) -> AnyElement {
    const MODULE: f32 = 6.;
    const QUIET: f32 = 4.;
    let Some((width, runs)) = qr_runs(text) else { return div().into_any_element() };
    let side = (width as f32 + QUIET * 2.) * MODULE;
    div()
        .id("pc-qr")
        .test_support()
        .flex_none()
        .relative()
        .size(px(side))
        .bg(white())
        .children(runs.into_iter().map(|(row, column, length)| {
            div()
                .absolute()
                .top(px((row as f32 + QUIET) * MODULE))
                .left(px((column as f32 + QUIET) * MODULE))
                .w(px(length as f32 * MODULE))
                .h(px(MODULE))
                .bg(black())
        }))
        .into_any_element()
}

impl Render for LinkedPcView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, popover, border, foreground, muted, danger) =
            (theme.background, theme.popover, theme.border, theme.foreground, theme.muted_foreground, theme.danger);
        let here = locale(cx);
        let body = div().w_full().flex().flex_col().gap_3();
        let body = match &self.pc {
            _ if !self.loaded => body,
            None => body.child(
                Button::new("pc-connect")
                    .primary()
                    .small()
                    .label(tr(cx, if self.busy { "common:pc.connecting" } else { "common:pc.connect" }))
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.connect(cx))),
            ),
            Some(pc) => {
                let connected = cac_core::text_with(here, "common:pc.connected", &[("pc", &pc.name)]);
                let kept = self.stored.as_ref().map(|stored| tr(cx, if matches!(stored, Stored::Keychain) { "common:pc.inKeychain" } else { "common:pc.inFile" }));
                body.child(div().id("pc-connected").test_support().w_full().leading_sm().child(connected))
                    .children(kept.map(|kept| div().w_full().leading_xs().text_color(muted).child(kept)))
                    .child(div().w_full().leading_xs().text_color(muted).child(tr(cx, "common:pc.howTo")))
                    .child(self.render_link(cx))
                    .children((!self.phones.is_empty()).then(|| div().w_full().leading_sm().font_weight(FontWeight::MEDIUM).child(tr(cx, "common:pc.phones"))))
                    .children(self.phones.iter().enumerate().map(|(index, phone)| {
                        let id = phone.id.clone();
                        div().w_full().flex().items_center().gap_2().child(div().flex_1().leading_sm().truncate().child(phone.device_name.clone())).child(
                            Button::new(("pc-remove-phone", index))
                                .ghost()
                                .small()
                                .label(tr(cx, "common:pc.removePhone"))
                                .disabled(self.busy)
                                .on_click(cx.listener(move |this, _, _, cx| this.remove_phone(id.clone(), cx))),
                        )
                    }))
                    .child(div().flex().child(
                        Button::new("pc-disconnect")
                            .outline()
                            .small()
                            .label(tr(cx, "common:pc.disconnect"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.disconnect(cx))),
                    ))
            }
        };
        let dialog = div()
            .id("pc-dialog")
            .test_support()
            .w(px(420.))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(popover)
            .text_color(foreground)
            .shadow_lg()
            .child(div().w_full().leading_lg().font_weight(FontWeight::SEMIBOLD).child(tr(cx, "common:pc.connect")))
            .child(body)
            .children(self.problem.clone().map(|problem| div().id("pc-problem").test_support().w_full().leading_xs().text_color(danger).child(problem)))
            .child(div().flex().justify_end().child(
                Button::new("pc-close").outline().small().label(tr(cx, "common:action.close")).on_click(cx.listener(|_, _, _, cx| cx.emit(LinkedPcClosed))),
            ));
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .track_focus(&self.focus)
            .occlude()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(LinkedPcClosed);
                    cx.stop_propagation();
                }
            }))
            .p_4()
            .bg(background.opacity(0.7))
            .child(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::qr_runs;

    /// Los tramos pintan exactamente los módulos oscuros: un tramo corrido por
    /// uno da un QR que ninguna cámara lee.
    #[test]
    fn the_runs_paint_exactly_the_dark_modules() {
        let text = "cac-link:0b6f0b9e-1111-2222-3333-444455556666:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG";
        let (width, runs) = qr_runs(text).unwrap();
        let mut painted = vec![qrcode::Color::Light; width * width];
        for (row, column, length) in runs {
            for cell in &mut painted[row * width + column..row * width + column + length] {
                *cell = qrcode::Color::Dark;
            }
        }
        assert_eq!(painted, qrcode::QrCode::new(text.as_bytes()).unwrap().to_colors());
    }
}
