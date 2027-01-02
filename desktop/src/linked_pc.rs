//! «Conectar esta PC»: keeps in the keychain the access this machine's Claude
//! sessions listen with, and shows the QR a phone signs in with
//! (command-and-control-738).

use std::time::Duration;

use cac_core::task::Question;
use cac_core::{LinkedPc, PcLinkState, PcLinkTicket, PcPhone};
use cac_mcp::pc::{LoadError, PcCredential, Stored};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::*;

use crate::backend::Backend;
use crate::connect::McpSetup;
use crate::lang::{error_text, locale, tr};
use crate::theme::Leading as _;

const POLL: Duration = Duration::from_secs(2);
/// What a QR lives (`PCLinkTTL` on the server): counted here too, so it leaves
/// the screen even with no network to ask.
const QR_LIFE: Duration = Duration::from_secs(120);

pub struct LinkedPcClosed;

/// What the dialog is asking before doing it.
#[derive(Clone, Copy)]
enum Asked {
    Disconnect,
    Forget,
}

/// Says what stays in cac: deleting the access here unlinks nothing.
fn forget_question(locale: cac_core::Locale) -> Question {
    let text = |key| cac_core::text_with(locale, key, &[]);
    let devices = text("nav:devices.title");
    Question {
        title: text("common:pc.forget"),
        body: cac_core::text_with(locale, "common:pc.forgetAsk", &[("devices", &devices)]),
        warning: None,
        confirm: text("common:pc.forgetConfirm"),
        cancel: text("common:action.cancel"),
    }
}

/// Why it could not be known whether this computer is connected.
enum Unchecked {
    /// Already worded for the reader.
    Server(String),
    Local(LoadError),
}

fn load_reason_key(error: &LoadError) -> &'static str {
    match error {
        LoadError::File(_) => "common:pc.fileUnreadable",
        LoadError::Keychain(_) => "common:pc.keychainUnreadable",
        LoadError::Damaged(_) => "common:pc.damaged",
    }
}

/// When a phone was linked, in the reader's time.
fn linked_when(locale: cac_core::Locale, iso: &str) -> Option<String> {
    let at = chrono::DateTime::parse_from_rfc3339(iso).ok()?;
    Some(cac_core::date_and_time(locale, at.with_timezone(&chrono::Local).naive_local()))
}

pub struct LinkedPcView {
    /// This machine's computer, once connected.
    pc: Option<LinkedPc>,
    loaded: bool,
    stored: Option<Stored>,
    ticket: Option<PcLinkTicket>,
    link: Option<PcLinkState>,
    phones: Vec<PcPhone>,
    busy: bool,
    problem: Option<String>,
    /// It could not be known whether this computer is connected, and why.
    unchecked: Option<Unchecked>,
    /// The last question about the QR got no answer.
    offline: bool,
    focus: FocusHandle,
    question_focus: FocusHandle,
    /// Disconnecting is being asked about.
    asking: Option<Asked>,
    /// An answer that arrives after closing must not start a new QR.
    open: bool,
    /// Asks about the QR while the dialog is open; dropping it stops it.
    poll: Option<Task<()>>,
}

impl EventEmitter<LinkedPcClosed> for LinkedPcView {}

impl Focusable for LinkedPcView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The keychain blocks and cannot run inside tokio: its own thread.
async fn off_runtime<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (answer, receiver) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = answer.send(work());
    });
    receiver.await.ok()
}

impl LinkedPcView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { pc: None, loaded: false, stored: None, ticket: None, link: None, phones: Vec::new(), busy: false, problem: None, unchecked: None, offline: false, focus: cx.focus_handle(), question_focus: cx.focus_handle(), asking: None, open: false, poll: None }
    }

    pub fn opened(&mut self, cx: &mut Context<Self>) {
        (self.pc, self.stored, self.ticket, self.link) = (None, None, None, None);
        (self.loaded, self.busy, self.problem) = (false, false, None);
        (self.open, self.asking) = (true, None);
        (self.unchecked, self.offline, self.poll) = (None, false, None);
        self.phones.clear();
        let answer = Backend::ask(cx, |core| async move {
            // «Not known» must not read as «not connected»: connecting again cuts
            // every session that is listening.
            let here = off_runtime(cac_mcp::pc::load).await.unwrap_or_else(|| Err(LoadError::File(String::new()))).map_err(Err)?;
            let here = here.map(|credential| credential.pc_id);
            let pcs = core.linked_pcs().await.map_err(Ok)?;
            let pc = pcs.into_iter().find(|pc| Some(&pc.id) == here.as_ref());
            let phones = match &pc {
                Some(pc) => core.pc_phones(&pc.id).await.map_err(Ok)?,
                None => Vec::new(),
            };
            Ok::<_, Result<cac_core::ApiError, LoadError>>((pc, phones))
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.loaded = true;
                match result {
                    Ok((pc, phones)) => (this.pc, this.phones) = (pc, phones),
                    Err(Ok(error)) => this.unchecked = Some(Unchecked::Server(error_text(cx, &error, "common:pc.linkFailed"))),
                    Err(Err(error)) => this.unchecked = Some(Unchecked::Local(error)),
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

    /// A damaged access never reads again: without this the only way out is
    /// finding the file by hand.
    fn forget_damaged(&mut self, cx: &mut Context<Self>) {
        let answer = Backend::ask(cx, |_| async { off_runtime(cac_mcp::pc::forget).await });
        cx.spawn(async move |this, cx| {
            if answer.await.is_err() {
                return;
            }
            this.update(cx, |this, cx| {
                this.opened(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn closed(&mut self) {
        // A QR nobody sees stops asking.
        self.open = false;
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
                // With nowhere to keep it the connection is useless: undo it.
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
        let Some(pc_id) = self.pc.as_ref().filter(|_| self.open).map(|pc| pc.id.clone()) else { return };
        (self.ticket, self.link, self.problem, self.offline) = (None, None, None, false);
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
            let born = cx.background_executor().now();
            loop {
                cx.background_executor().timer(POLL).await;
                let old = cx.background_executor().now().duration_since(born) >= QR_LIFE;
                let Ok(answer) = this.update(cx, |this, cx| {
                    if old {
                        this.expire(cx);
                    }
                    this.ask_link(cx)
                }) else {
                    return;
                };
                let Some(answer) = answer else { return };
                let Ok(result) = answer.await else { return };
                if this.update(cx, |this, cx| this.link_seen(result, old, cx)).is_err() {
                    return;
                }
            }
        }));
    }

    fn ids(&self) -> Option<(String, String)> {
        Some((self.pc.as_ref()?.id.clone(), self.ticket.as_ref()?.link_id.clone()))
    }

    /// A QR past its life that nobody was let in with.
    fn expire(&mut self, cx: &mut Context<Self>) {
        if matches!(self.link.as_ref().map(|link| link.status.as_str()), None | Some("waiting" | "claimed")) {
            self.link = Some(PcLinkState { status: "expired".into(), device_name: String::new(), check: String::new() });
            cx.notify();
        }
    }

    /// Asked for as long as the dialog shows: it is also how a disconnect made
    /// from the phone is noticed.
    fn ask_link(&self, cx: &App) -> Option<tokio::sync::oneshot::Receiver<Result<(PcLinkState, Vec<PcPhone>), cac_core::ApiError>>> {
        let (pc_id, link_id) = self.ids()?;
        Some(Backend::ask(cx, |core| async move {
            let state = core.pc_link_state(&pc_id, &link_id).await?;
            let phones = core.pc_phones(&pc_id).await?;
            Ok((state, phones))
        }))
    }

    fn link_seen(&mut self, result: Result<(PcLinkState, Vec<PcPhone>), cac_core::ApiError>, old: bool, cx: &mut Context<Self>) {
        match result {
            Ok((state, phones)) => {
                // An answer that was on its way must not undo what was just decided.
                let decided = self.link.as_ref().is_some_and(|link| matches!(link.status.as_str(), "confirmed" | "rejected"));
                if !(decided && matches!(state.status.as_str(), "waiting" | "claimed")) {
                    self.link = Some(state);
                }
                (self.phones, self.offline) = (phones, false);
                if old {
                    self.expire(cx);
                }
            }
            // The computer is gone: look again, which offers to connect it.
            Err(cac_core::ApiError::Server { status: 404, .. }) => self.opened(cx),
            Err(_) => self.offline = true,
        }
        cx.notify();
    }

    fn decide(&mut self, allow: bool, cx: &mut Context<Self>) {
        let Some((pc_id, link_id)) = self.ids() else { return };
        (self.busy, self.problem) = (true, None);
        let answer = Backend::ask(cx, move |core| async move { core.decide_pc_link(&pc_id, &link_id, allow).await });
        // Said at once: buttons that light up again invite a second yes, which
        // the server answers with «already used».
        self.after(answer, cx, move |this, _| {
            if let Some(link) = &mut this.link {
                link.status = if allow { "confirmed" } else { "rejected" }.into();
            }
        });
    }

    fn remove_phone(&mut self, phone_id: String, cx: &mut Context<Self>) {
        let Some(pc_id) = self.pc.as_ref().map(|pc| pc.id.clone()) else { return };
        (self.busy, self.problem) = (true, None);
        let removed = phone_id.clone();
        let answer = Backend::ask(cx, |core| async move { core.revoke_pc_phone(&pc_id, &phone_id).await });
        self.after(answer, cx, move |this, cx| {
            this.phones.retain(|phone| phone.id != removed);
            // A phone's id is the QR it came in with: that QR's «linked» is no longer true.
            if this.ticket.as_ref().is_some_and(|ticket| ticket.link_id == removed) {
                this.new_qr(cx);
            }
        });
    }

    fn ask(&mut self, what: Asked, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = Some(what);
        window.focus(&self.question_focus, cx);
        cx.notify();
    }

    fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let asked = self.asking.take();
        window.focus(&self.focus, cx);
        match asked.filter(|_| yes) {
            Some(Asked::Disconnect) => self.disconnect(cx),
            Some(Asked::Forget) => self.forget_damaged(cx),
            None => {}
        }
        cx.notify();
    }

    fn disconnect(&mut self, cx: &mut Context<Self>) {
        let Some(pc_id) = self.pc.as_ref().map(|pc| pc.id.clone()) else { return };
        (self.busy, self.problem) = (true, None);
        let answer = Backend::ask(cx, |core| async move {
            core.disconnect_pc(&pc_id).await?;
            off_runtime(cac_mcp::pc::forget).await;
            Ok::<_, cac_core::ApiError>(())
        });
        self.after(answer, cx, |this, _| {
            (this.poll, this.ticket) = (None, None);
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
        // Without a QR there is nothing to show but another try.
        let Some(ticket) = &self.ticket else { return column.children(self.problem.is_some().then_some(again)) };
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
            Some(("confirmed", _)) => column.child(line("pc-waiting", tr(cx, "common:pc.waitingPhone"))),
            Some(("done", _)) => column.child(line("pc-linked", tr(cx, "common:pc.linked"))).child(again),
            Some(("rejected", _)) => column.child(line("pc-denied", tr(cx, "common:pc.denied"))).child(again),
            Some(_) => column.child(line("pc-expired", tr(cx, "common:pc.qrExpired"))).child(again),
        }
    }
}

/// The dark runs of each row: one quad per run, not one per module.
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

/// Black on white in every theme: a camera does not read it inverted.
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let asking = self.asking.map(|asked| {
            let view = cx.entity().downgrade();
            let question = match asked {
                Asked::Forget => forget_question(locale(cx)),
                Asked::Disconnect => Question {
                    title: tr(cx, "common:pc.disconnect"),
                    body: tr(cx, "common:pc.disconnectAsk"),
                    warning: None,
                    confirm: tr(cx, "common:pc.disconnect"),
                    cancel: tr(cx, "common:action.cancel"),
                },
            };
            crate::ask::question_dialog(
                "pc-ask",
                question,
                &self.question_focus,
                move |yes, window, cx| {
                    let _ = view.update(cx, |this, cx| this.answer(yes, window, cx));
                },
                window,
                cx,
            )
        });
        let theme = cx.theme();
        let (background, popover, border, foreground, muted, danger) =
            (theme.background, theme.popover, theme.border, theme.foreground, theme.muted_foreground, theme.danger);
        let here = locale(cx);
        let body = div().w_full().flex().flex_col().gap_3();
        let small = |id: &'static str, text: String| div().id(id).test_support().w_full().leading_xs().text_color(muted).child(text);
        let body = match &self.pc {
            _ if !self.loaded => body.child(small("pc-loading", tr(cx, "common:pc.loading"))),
            _ if self.unchecked.is_some() => body
                .child(div().id("pc-unchecked").test_support().w_full().leading_sm().child(tr(cx, "common:pc.checkFailed")))
                .children(self.unchecked.as_ref().map(|unchecked| match unchecked {
                    Unchecked::Server(reason) => small("pc-reason", reason.clone()),
                    Unchecked::Local(error) => small("pc-reason", tr(cx, load_reason_key(error))),
                }))
                .child(div().flex().child(if matches!(self.unchecked, Some(Unchecked::Local(LoadError::Damaged(_)))) {
                    Button::new("pc-forget").primary().small().label(tr(cx, "common:pc.forget")).on_click(cx.listener(|this, _, window, cx| this.ask(Asked::Forget, window, cx)))
                } else {
                    Button::new("pc-retry").primary().small().label(tr(cx, "common:pc.retry")).on_click(cx.listener(|this, _, _, cx| {
                        this.opened(cx);
                        cx.notify();
                    }))
                })),
            None => body.child(small("pc-why", tr(cx, "common:pc.why"))).child(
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
                    .children(self.offline.then(|| small("pc-offline", tr(cx, "common:pc.offline"))))
                    .children(self.busy.then(|| small("pc-working", tr(cx, "common:pc.working"))))
                    .children((!self.phones.is_empty()).then(|| div().w_full().leading_sm().font_weight(FontWeight::MEDIUM).child(tr(cx, "common:pc.phones"))))
                    .children(self.phones.iter().enumerate().map(|(index, phone)| {
                        let id = phone.id.clone();
                        let when = linked_when(locale(cx), &phone.linked_at).map(|date| {
                            let text = cac_core::text_with(locale(cx), "common:pc.linkedAt", &[("date", &date)]);
                            div().id(SharedString::from(format!("pc-phone-when-{index}"))).test_support().leading_xs().text_color(cx.theme().muted_foreground).child(text)
                        });
                        let who = div().flex_1().flex().flex_col().child(div().leading_sm().truncate().child(phone.device_name.clone())).children(when);
                        div().w_full().flex().items_center().gap_2().child(who).child(
                            Button::new(SharedString::from(format!("pc-remove-phone-{index}")))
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
                            .on_click(cx.listener(|this, _, window, cx| this.ask(Asked::Disconnect, window, cx))),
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
            .children(asking)
    }
}

#[cfg(test)]
mod tests {
    use super::qr_runs;

    #[test]
    fn two_phones_with_the_same_name_are_told_apart_by_when_they_were_linked() {
        let first = super::linked_when(cac_core::Locale::Es, "2026-01-02T03:04:05Z").expect("a date");
        let second = super::linked_when(cac_core::Locale::Es, "2026-01-02T03:05:05Z").expect("a date");
        assert_ne!(first, second);
        assert_eq!(super::linked_when(cac_core::Locale::Es, ""), None, "an older server sends none");
    }

    #[test]
    fn a_reason_it_cannot_check_is_said_in_the_readers_language() {
        use cac_mcp::pc::LoadError;
        for error in [LoadError::File("os error".into()), LoadError::Keychain("locked".into()), LoadError::Damaged("x".into())] {
            for locale in [cac_core::Locale::Es, cac_core::Locale::En] {
                let key = super::load_reason_key(&error);
                let text = cac_core::text_with(locale, key, &[]);
                assert!(text != key && text != error.to_string(), "{key}: {text}");
            }
        }
    }

    /// Deleting the access must not read as unlinking: the computer and its
    /// phones stay, and the reader is told where to remove them.
    #[test]
    fn deleting_the_damaged_access_says_what_stays_in_cac() {
        for (locale, stays, devices) in [(cac_core::Locale::Es, "siguen vinculados", "«Dispositivos»"), (cac_core::Locale::En, "stay linked", "“Devices”")] {
            let body = super::forget_question(locale).body;
            assert!(body.contains(stays) && body.contains(devices), "{body}");
        }
    }

    /// A run shifted by one gives a QR no camera reads.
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
