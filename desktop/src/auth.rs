//! La pantalla de entrada: entrar, pedir el enlace de «olvidé mi contraseña»
//! y poner una contraseña propia cuando la que hay la puso otro.
//!
//! Aquí no se decide nada: cuándo se puede mandar un formulario, qué se le
//! pide al servidor y cómo se dice un fallo son del core. La pantalla recoge
//! lo escrito, pregunta, y pinta la respuesta.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use cac_core::{check_new_password, check_sign_in, ApiError, BrowserDevice, FormCheck};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{ActiveTheme, Disableable, Icon};
use gpui_kit::*;

use crate::backend::Backend;
use crate::theme::Leading as _;
use crate::lang::{error_text, locale, tr};
use crate::onepassword::{Account, LoginItem, OnePassword, OpError};
use crate::system::{device_name, Os};

/// El ancho de la tarjeta, el de la app de siempre (`max-w-sm`).
const CARD_WIDTH: f32 = 384.;

fn card(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.background)
        .text_color(theme.foreground)
}

/// La tarjeta de entrar: la `Card` de la app de siempre (`gap-4 rounded-xl
/// bg-card py-4 text-sm` con su aro `ring-1 ring-foreground/10`; `rounded-xl`
/// son 14 px con el `--radius` de `index.css`). El margen de los lados lo
/// pone cada parte (`px-4`), como `CardHeader` y `CardContent`.
fn card_body(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .w(px(CARD_WIDTH))
        .flex()
        .flex_col()
        .gap_4()
        .py_4()
        .rounded(px(14.))
        .border_1()
        .border_color(theme.foreground.opacity(0.1))
        .bg(theme.group_box)
        .leading_sm()
}

/// Un campo con su rótulo encima (`Label`: `text-sm font-medium`), a
/// `space-y-2`.
fn field(label: String, input: impl IntoElement) -> Div {
    // `leading-none`: el rótulo mide lo que su letra, no un renglón.
    div().flex().flex_col().gap_2().child(div().leading_sm().line_height(px(14.)).font_weight(FontWeight::MEDIUM).child(label)).child(input)
}

/// Un fallo, en su caja (`rounded-md bg-destructive/10 px-3 py-2 text-sm`).
/// Con identificador para que una prueba lo encuentre.
fn failure(id: &'static str, message: String, cx: &App) -> impl IntoElement {
    let danger = cx.theme().danger;
    div()
        .id(id)
        .test_support()
        .px_3()
        .py_2()
        .rounded(px(8.))
        .bg(danger.opacity(0.1))
        .leading_sm()
        .text_color(danger)
        .child(message)
}

/// One account or login to pick: its name, and who it is under it.
fn op_choice(id: String, title: String, detail: String, muted: Hsla) -> Button {
    let line = |text: String| div().w_full().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text);
    Button::new(SharedString::from(id)).outline().w_full().h_auto().py_2().rounded(px(10.)).child(
        div().w_full().min_w_0().flex().flex_col().items_start().child(line(title).font_weight(FontWeight::MEDIUM)).child(line(detail).leading_xs().text_color(muted)),
    )
}

fn op_choices(choices: Vec<Button>) -> Stateful<Div> {
    div().id("sign-in-op-choices").max_h(px(192.)).overflow_y_scroll().flex().flex_col().gap_2().children(choices)
}

/// Por dónde va quien pidió el enlace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forgot {
    Asking,
    /// Ya se pidió. No dice que haya cuenta: el servidor contesta lo mismo
    /// exista o no, y lo que se enseña tampoco lo distingue.
    Sent,
}

/// Entrar con el navegador, mientras se espera la vuelta.
struct BrowserWait {
    /// Qué intento es: lo que llega de uno cancelado no toca al siguiente.
    turn: u64,
    /// La página de aprobar; `None` mientras el servidor contesta el pedido.
    url: Option<String>,
    /// Soltarlo cancela la espera, y con ella se cierra el puerto local.
    _cancel: tokio::sync::oneshot::Sender<()>,
}

/// Where «Use 1Password» is.
enum OpStep {
    Idle,
    /// Dropping it kills the `op` being waited for, and the task waiting for
    /// its answer with it: a late one has nobody to wake.
    Waiting { _kill: CancelOnDrop, _answer: Task<()> },
    Accounts(Vec<Account>),
    Logins(Account, Vec<LoginItem>),
}

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Entrar, y «olvidé mi contraseña» en la misma tarjeta.
pub struct SignIn {
    username: Entity<InputState>,
    password: Entity<InputState>,
    forgot_login: Entity<InputState>,
    /// `None` es el formulario de entrar.
    forgot: Option<Forgot>,
    busy: bool,
    error: Option<String>,
    /// `Some` mientras se entra con el navegador: el formulario se aparta.
    browser: Option<BrowserWait>,
    browser_turn: u64,
    op: OpStep,
    /// Why 1Password filled nothing.
    op_problem: Option<String>,
    /// The password field holds what 1Password put there, untouched.
    op_filled: bool,
    _subscriptions: Vec<Subscription>,
}

impl SignIn {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // El ejemplo del campo es el de `Login.tsx`: no se traduce, es un usuario.
        let username = cx.new(|cx| InputState::new(window, cx).placeholder("admin"));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let forgot_login = cx.new(|cx| InputState::new(window, cx));

        let on_enter = |this: &mut Self, _: &Entity<InputState>, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                match this.forgot {
                    None => this.submit(window, cx),
                    Some(Forgot::Asking) => this.ask_for_link(window, cx),
                    Some(Forgot::Sent) => {}
                }
            }
        };
        let subscriptions = vec![
            cx.subscribe_in(&username, window, on_enter),
            cx.subscribe_in(&password, window, on_enter),
            // Only the person's typing gets here (`set_value` says nothing):
            // from then on the password is theirs, not 1Password's.
            cx.subscribe_in(&password, window, |this: &mut Self, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) && this.op_filled {
                    this.op_filled = false;
                    cx.notify();
                }
            }),
            cx.subscribe_in(&forgot_login, window, on_enter),
        ];
        username.update(cx, |state, cx| state.focus(window, cx));

        Self { username, password, forgot_login, forgot: None, busy: false, error: None, browser: None, browser_turn: 0, op: OpStep::Idle, op_problem: None, op_filled: false, _subscriptions: subscriptions }
    }

    /// Lo escrito para entrar: usuario y contraseña.
    #[cfg(test)]
    pub fn typed(&self, cx: &App) -> (String, String) {
        (self.username.read(cx).value().to_string(), self.password.read(cx).value().to_string())
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let username = self.username.read(cx).value().to_string();
        let password = self.password.read(cx).value().to_string();
        match check_sign_in(&username, &password) {
            FormCheck::Incomplete => return,
            FormCheck::Problem { key } => {
                self.error = Some(tr(cx, &key));
                cx.notify();
                return;
            }
            FormCheck::Ready => {}
        }
        self.busy = true;
        self.error = None;
        self.leave_one_password();
        cx.notify();

        let answer = Backend::ask(cx, move |core| async move { core.login(&username, &password).await.map(|_| ()) });
        self.when_answered(answer, "common:misc.authFailed", |_| {}, window, cx);
    }

    /// Abre la entrada de la web, donde el gestor de contraseñas rellena, y
    /// espera a que el navegador vuelva con el código (`browser_sign_in` en
    /// el core). La sesión llega como con `login`: la pantalla cambia sola.
    fn sign_in_with_browser(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.browser.is_some() {
            return;
        }
        self.browser_turn += 1;
        let turn = self.browser_turn;
        let (cancel, cancelled) = tokio::sync::oneshot::channel::<()>();
        let (opened, url) = tokio::sync::oneshot::channel::<String>();
        self.browser = Some(BrowserWait { turn, url: None, _cancel: cancel });
        self.error = None;
        self.leave_one_password();
        cx.notify();

        let device = BrowserDevice {
            name: device_name(),
            os: Os::current().wire_name().into(),
            app_version: env!("CARGO_PKG_VERSION").into(),
            locale: locale(cx),
        };
        let answer = Backend::ask(cx, move |core| async move {
            let attempt = async {
                let attempt = core.begin_browser_sign_in(device).await?;
                let _ = opened.send(attempt.authorize_url.clone());
                core.finish_browser_sign_in(attempt).await
            };
            // Cancelar suelta el emisor, y eso también despierta esta rama.
            tokio::select! {
                result = attempt => Some(result),
                _ = cancelled => None,
            }
        });

        cx.spawn(async move |this, cx| {
            let Ok(url) = url.await else { return };
            this.update(cx, |this, cx| {
                let Some(wait) = this.browser.as_mut().filter(|wait| wait.turn == turn) else { return };
                wait.url = Some(url.clone());
                cx.open_url(&url);
                cx.notify();
            })
            .ok();
        })
        .detach();

        cx.spawn(async move |this, cx| {
            let Ok(Some(result)) = answer.await else { return };
            this.update(cx, |this, cx| {
                if this.browser.as_ref().is_none_or(|wait| wait.turn != turn) {
                    return;
                }
                this.browser = None;
                match result {
                    // Quien aprobó está en el navegador: la app vuelve al frente.
                    Ok(_) => cx.activate(true),
                    Err(error) => this.error = Some(error_text(cx, &error, "errors:code-invalid")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn reopen_browser(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = self.browser.as_ref().and_then(|wait| wait.url.clone()) {
            cx.open_url(&url);
        }
    }

    fn cancel_browser(&mut self, cx: &mut Context<Self>) {
        self.browser = None;
        cx.notify();
    }

    /// Mientras se entra con el navegador: qué hacer y cómo salir.
    fn render_browser_wait(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let ready = self.browser.as_ref().is_some_and(|wait| wait.url.is_some());
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().id("sign-in-browser-waiting").test_support().leading_sm().text_color(muted).child(tr(cx, "common:account.browserWaiting")))
            .child(
                Button::new("sign-in-browser-reopen")
                    .outline()
                    .w_full()
                    .rounded(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .loading(!ready)
                    .disabled(!ready)
                    .label(tr(cx, "common:account.browserReopen"))
                    .on_click(cx.listener(|this, _, _, cx| this.reopen_browser(cx))),
            )
            .child(
                Button::new("sign-in-browser-cancel")
                    .ghost()
                    .w_full()
                    .rounded(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .label(tr(cx, "common:misc.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_browser(cx))),
            )
    }

    /// Takes back the password 1Password put, so it does not sit in the field
    /// after it failed or was given up on. One typed by hand stays.
    fn forget_filled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.op_filled) {
            self.password.update(cx, |state, cx| state.set_value("", window, cx));
        }
    }

    fn leave_one_password(&mut self) {
        self.op = OpStep::Idle;
        self.op_problem = None;
    }

    /// Runs one `op` question off the interface thread and hands the answer to
    /// `then`, unless the screen stopped waiting for it.
    fn ask_one_password<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        question: impl FnOnce(&OnePassword, &AtomicBool) -> Result<T, OpError> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(one_password) = cx.try_global::<OnePassword>().cloned() else { return };
        let cancelled = Arc::new(AtomicBool::new(false));
        let (send, answer) = tokio::sync::oneshot::channel();
        let kill = CancelOnDrop(cancelled.clone());
        // A thread of its own: quitting the app must not wait for a prompt.
        std::thread::spawn(move || {
            let _ = send.send(question(&one_password, &cancelled));
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.op = OpStep::Idle;
                match result {
                    Ok(value) => then(this, value, window, cx),
                    Err(error) => {
                        let key = match error {
                            OpError::Refused => "common:account.onePasswordRefused",
                            OpError::Unavailable => "common:account.onePasswordOff",
                            OpError::Locked => "common:account.onePasswordLocked",
                            OpError::Offline => "common:account.onePasswordOffline",
                            OpError::TimedOut => "common:account.onePasswordTimeout",
                            OpError::Failed => "common:account.onePasswordFailed",
                        };
                        this.op_problem = Some(tr(cx, key));
                    }
                }
                cx.notify();
            })
            .ok();
        });
        self.op = OpStep::Waiting { _kill: kill, _answer: task };
        self.op_problem = None;
        cx.notify();
    }

    fn use_one_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || matches!(self.op, OpStep::Waiting { .. }) {
            return;
        }
        // A second go starts clean: cancelling or refusing it leaves nothing.
        self.forget_filled(window, cx);
        self.ask_one_password(window, cx, |op, cancelled| op.accounts(cancelled), |this, mut accounts, window, cx| {
            if accounts.len() == 1 {
                this.search_account(accounts.remove(0), window, cx);
            } else {
                this.op = OpStep::Accounts(accounts);
            }
        });
    }

    fn search_account(&mut self, account: Account, window: &mut Window, cx: &mut Context<Self>) {
        let asked = account.clone();
        self.ask_one_password(window, cx, move |op, cancelled| op.logins(&asked, cancelled), |this, mut logins, window, cx| match logins.len() {
            0 => {
                let host = cx.global::<OnePassword>().server().to_string();
                this.op_problem = Some(cac_core::text_with(locale(cx), "common:account.onePasswordNone", &[("host", &host)]));
            }
            1 => this.take_login(account, logins.remove(0), window, cx),
            _ => this.op = OpStep::Logins(account, logins),
        });
    }

    /// Puts the two values in their fields. Signing in stays with the person.
    fn take_login(&mut self, account: Account, item: LoginItem, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_one_password(window, cx, move |op, cancelled| op.credentials(&account, &item, cancelled), |this, got, window, cx| {
            if got.username.is_empty() || got.password.is_empty() {
                this.op_problem = Some(tr(cx, "common:account.onePasswordEmpty"));
                return;
            }
            this.username.update(cx, |state, cx| state.set_value(got.username, window, cx));
            this.password.update(cx, |state, cx| {
                state.set_value(got.password, window, cx);
                state.focus(window, cx);
            });
            this.error = None;
            this.op_filled = true;
        });
    }

    /// The button and, under it, whatever its current step needs.
    fn render_one_password(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let waiting = matches!(self.op, OpStep::Waiting { .. });
        let button = Button::new("sign-in-op")
            .w_full()
            .rounded(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .icon(Icon::new(Lucide::KeyRound))
            .loading(waiting)
            .disabled(waiting || self.busy)
            .label(tr(cx, if waiting { "common:account.onePasswordWaiting" } else { "common:account.onePasswordUse" }))
            .on_click(cx.listener(|this, _, window, cx| this.use_one_password(window, cx)));
        // Once filled, the next thing to press is «Sign in».
        let button = if self.op_filled { button.outline() } else { button.primary() };
        let note = |id: &'static str, key: &str, cx: &App| div().id(id).test_support().leading_xs().text_color(muted).child(tr(cx, key));
        let block = div().flex().flex_col().gap_2().child(button);
        let block = match &self.op {
            OpStep::Idle if self.op_filled => block.child(note("sign-in-op-filled", "common:account.onePasswordFilled", cx)),
            OpStep::Idle => block.child(note("sign-in-op-hint", "common:account.onePasswordHint", cx)),
            OpStep::Waiting { .. } => block.child(
                Button::new("sign-in-op-cancel")
                    .ghost()
                    .w_full()
                    .rounded(px(10.))
                    .label(tr(cx, "common:misc.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.leave_one_password();
                        cx.notify();
                    })),
            ),
            OpStep::Accounts(accounts) => {
                let choices = accounts.iter().enumerate().map(|(n, account)| {
                    let chosen = account.clone();
                    op_choice(format!("sign-in-op-account-{n}"), account.email.clone(), account.address.clone(), muted)
                        .on_click(cx.listener(move |this, _, window, cx| this.search_account(chosen.clone(), window, cx)))
                });
                block.child(note("sign-in-op-accounts", "common:account.onePasswordAccounts", cx)).child(op_choices(choices.collect()))
            }
            OpStep::Logins(account, logins) => {
                let choices = logins.iter().enumerate().map(|(n, item)| {
                    let (account, chosen) = (account.clone(), item.clone());
                    op_choice(format!("sign-in-op-login-{n}"), item.title.clone(), item.username.clone(), muted)
                        .on_click(cx.listener(move |this, _, window, cx| this.take_login(account.clone(), chosen.clone(), window, cx)))
                });
                block.child(note("sign-in-op-logins", "common:account.onePasswordLogins", cx)).child(op_choices(choices.collect()))
            }
        };
        block.children(self.op_problem.clone().map(|message| failure("sign-in-op-error", message, cx)))
    }

    fn open_forgot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Lo que ya escribió para entrar es, casi siempre, por quien pregunta.
        let typed = self.username.read(cx).value();
        self.forgot_login.update(cx, |state, cx| {
            state.set_value(typed, window, cx);
            state.focus(window, cx);
        });
        self.forgot = Some(Forgot::Asking);
        self.error = None;
        self.leave_one_password();
        cx.notify();
    }

    fn back_to_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forgot = None;
        self.error = None;
        self.username.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    fn ask_for_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let login = self.forgot_login.read(cx).value().to_string();
        if self.busy || login.trim().is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();

        let language = locale(cx);
        let answer = Backend::ask(cx, move |core| async move { core.forgot_password(&login, language).await });
        self.when_answered(answer, "errors:account-failed", |this| this.forgot = Some(Forgot::Sent), window, cx);
    }

    /// Espera lo que diga el core y lo deja en pantalla.
    fn when_answered(
        &mut self,
        answer: tokio::sync::oneshot::Receiver<Result<(), ApiError>>,
        fallback_key: &'static str,
        on_ok: impl FnOnce(&mut Self) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(()) => on_ok(this),
                    Err(error) => {
                        this.forget_filled(window, cx);
                        this.error = Some(error_text(cx, &error, fallback_key));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// With `op` installed, 1Password goes first: it stays in the app and fills
    /// the fields right under it; the passkey, which leaves for the browser,
    /// goes last. Without it, the browser stays first (there the password
    /// manager fills in). The sizes are those of `Login.tsx` (`space-y-4`).
    fn render_sign_in(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let (muted, foreground, border) = (theme.muted_foreground, theme.foreground, theme.border);
        let rule = move || div().h(px(1.)).flex_1().bg(border);
        let one_password = cx.has_global::<OnePassword>().then(|| self.render_one_password(cx));
        let browser = Button::new("sign-in-browser")
            .w_full()
            .rounded(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .disabled(self.busy)
            .label(tr(cx, "common:account.browserSignIn"))
            .on_click(cx.listener(|this, _, _, cx| this.sign_in_with_browser(cx)));
        let separator = div()
            .my_4()
            .flex()
            .items_center()
            .gap_2()
            .child(rule())
            .child(div().leading_xs().text_color(muted).child(tr(cx, "common:misc.orElse")))
            .child(rule());
        let submit = Button::new("sign-in-submit")
            .w_full()
            .rounded(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .loading(self.busy)
            .disabled(self.busy)
            .label(tr(cx, if self.busy { "common:misc.signingIn" } else { "common:misc.signIn" }))
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        let submit = if self.op_filled { submit.primary() } else { submit.outline() };
        let form = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(field(tr(cx, "common:misc.username"), Input::new(&self.username).id("sign-in-username")))
            .child(
                field(
                    tr(cx, "common:misc.password"),
                    Input::new(&self.password).id("sign-in-password").mask_toggle(),
                )
                .child(
                    div().flex().child(
                        div()
                            .id("sign-in-forgot")
                            .test_support()
                            .leading_xs()
                            .text_color(muted)
                            .cursor_pointer()
                            .hover(move |style| style.underline().text_color(foreground))
                            .on_click(cx.listener(|this, _, window, cx| this.open_forgot(window, cx)))
                            .child(tr(cx, "common:account.forgot")),
                    ),
                ),
            )
            .children(self.error.clone().map(|message| failure("sign-in-error", message, cx)))
            .child(submit);
        let column = div().flex().flex_col();
        match one_password {
            Some(block) => column.child(block.mb_4()).child(form).child(separator).child(browser.outline()),
            None => column.child(browser.primary()).child(separator).child(form),
        }
    }

    fn render_forgot(&self, step: Forgot, cx: &mut Context<Self>) -> Div {
        let (muted, sent_bg) = (cx.theme().muted_foreground, cx.theme().muted);
        let empty = self.forgot_login.read(cx).value().trim().is_empty();
        let mut form = div().flex().flex_col().gap_4().child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().font_weight(FontWeight::MEDIUM).child(tr(cx, "common:account.forgotTitle")))
                .child(div().leading_sm().text_color(muted).child(tr(cx, "common:account.forgotLead"))),
        );
        form = match step {
            Forgot::Sent => form.child(
                div()
                    .id("forgot-sent")
                    .test_support()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(sent_bg)
                    .leading_sm()
                    .child(tr(cx, "common:account.forgotSent")),
            ),
            Forgot::Asking => form.child(field(
                tr(cx, "common:account.forgotLogin"),
                Input::new(&self.forgot_login).id("forgot-login"),
            )),
        };
        form = form.children(self.error.clone().map(|message| failure("forgot-error", message, cx)));
        if step == Forgot::Asking {
            form = form.child(
                Button::new("forgot-send")
                    .primary()
                    .w_full()
                    .rounded(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .loading(self.busy)
                    .disabled(self.busy || empty)
                    .label(tr(cx, "common:account.forgotSend"))
                    .on_click(cx.listener(|this, _, window, cx| this.ask_for_link(window, cx))),
            );
        }
        form.child(
            Button::new("forgot-back")
                .ghost()
                .w_full()
                .rounded(px(10.))
                .font_weight(FontWeight::MEDIUM)
                .label(tr(cx, "common:account.backToSignIn"))
                .on_click(cx.listener(|this, _, window, cx| this.back_to_sign_in(window, cx))),
        )
    }
}

impl Render for SignIn {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let form = match (self.forgot, &self.browser) {
            (_, Some(_)) => self.render_browser_wait(cx),
            (None, None) => self.render_sign_in(cx),
            (Some(step), None) => self.render_forgot(step, cx),
        };
        card(cx).child(
            card_body(cx)
                // `CardHeader` (`px-4`, lo suyo a `space-y-1`): la marca y
                // para qué se entra.
                .child(
                    div()
                        .px_4()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(crate::brand::brand(cx.theme().group_box, cx))
                        .child(div().leading_sm().text_color(muted).child(tr(cx, "common:misc.signInLead"))),
                )
                .child(div().px_4().child(form)),
        )
    }
}

/// Poner una contraseña propia. Sin salida: quien llega aquí no pasa a la app
/// hasta cambiarla.
pub struct NewPassword {
    current: Entity<InputState>,
    next: Entity<InputState>,
    confirm: Entity<InputState>,
    busy: bool,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl NewPassword {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let masked = |window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).masked(true));
        let (current, confirm) = (masked(window, cx), masked(window, cx));
        // La nueva dice en el propio campo cuánto tiene que medir.
        let hint = tr(cx, "common:admin.min8chars");
        let next = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(hint));

        // Lo que se reprocha depende de lo escrito, y no hace falta pedir que
        // se repinte: un campo que cambia ya invalida la ventana que lo pinta.
        let on_event = |this: &mut Self, _: &Entity<InputState>, event: &InputEvent, _: &mut Window, cx: &mut Context<Self>| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit(cx);
            }
        };
        let subscriptions = vec![
            cx.subscribe_in(&current, window, on_event),
            cx.subscribe_in(&next, window, on_event),
            cx.subscribe_in(&confirm, window, on_event),
        ];
        current.update(cx, |state, cx| state.focus(window, cx));

        Self { current, next, confirm, busy: false, error: None, _subscriptions: subscriptions }
    }

    fn check(&self, cx: &App) -> FormCheck {
        check_new_password(
            &self.current.read(cx).value(),
            &self.next.read(cx).value(),
            &self.confirm.read(cx).value(),
        )
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.check(cx) != FormCheck::Ready {
            return;
        }
        let current = self.current.read(cx).value().to_string();
        let next = self.next.read(cx).value().to_string();
        self.busy = true;
        self.error = None;
        cx.notify();

        let answer =
            Backend::ask(cx, move |core| async move { core.change_password(&current, &next).await.map(|_| ()) });
        cx.spawn(async move |this, cx| {
            let Ok(result) = answer.await else { return };
            this.update(cx, |this, cx| {
                this.busy = false;
                if let Err(error) = result {
                    this.error = Some(error_text(cx, &error, "common:admin.changeFailed"));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for NewPassword {
    /// La de `ForcedChangePassword` en `ChangePassword.tsx`: una caja con
    /// borde y sin fondo (`max-w-sm space-y-4 rounded-xl border p-6`), la
    /// llave junto al título, y el formulario a `space-y-3` con cada campo a
    /// `space-y-1.5`. Lo que no vale de lo escrito se dice bajo el último
    /// campo, en pequeño; lo que contestó el servidor, sobre el botón.
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, danger) = (theme.muted_foreground, theme.border, theme.danger);
        let check = self.check(cx);
        let complaint = match &check {
            FormCheck::Problem { key } => Some(tr(cx, key)),
            _ => None,
        };
        let refused = if complaint.is_none() { self.error.clone() } else { None };
        let field = |label: String, input: Input| div().flex().flex_col().gap_1p5().child(div().leading_sm().font_weight(FontWeight::MEDIUM).child(label)).child(input);
        card(cx).child(
            div()
                .w(px(CARD_WIDTH))
                .flex()
                .flex_col()
                .gap_4()
                .p_6()
                .rounded(px(14.))
                .border_1()
                .border_color(border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(Lucide::KeyRound).size_5().flex_none().text_color(muted))
                        .child(div().leading_lg().font_weight(FontWeight::SEMIBOLD).child(tr(cx, "common:admin.setNewPassword"))),
                )
                .child(div().leading_sm().text_color(muted).child(tr(cx, "common:admin.setByAdmin")))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(field(tr(cx, "common:admin.currentPassword"), Input::new(&self.current).id("new-password-current").mask_toggle()))
                        .child(field(tr(cx, "common:admin.newPassword"), Input::new(&self.next).id("new-password-next").mask_toggle()))
                        .child(
                            field(tr(cx, "common:admin.confirmNewPassword"), Input::new(&self.confirm).id("new-password-confirm").mask_toggle())
                                .children(complaint.map(|message| div().id("new-password-error").test_support().leading_xs().text_color(danger).child(message))),
                        )
                        .children(refused.map(|message| div().id("new-password-refused").test_support().leading_sm().text_color(danger).child(message)))
                        .child(
                            Button::new("new-password-submit")
                                .primary()
                                .w_full()
                                .rounded(px(10.))
                                .font_weight(FontWeight::MEDIUM)
                                .loading(self.busy)
                                .disabled(self.busy || check != FormCheck::Ready)
                                .label(tr(cx, if self.busy { "common:admin.saving" } else { "common:admin.changePassword" }))
                                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    // Sin `use super::*`: ver la nota en `shell.rs`.
    use super::{Forgot, NewPassword, SignIn};
    use crate::testing::{wait_until, FakeServer};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        px, size, AnyWindowHandle, AppContext, Bounds, Context, Entity, Point, Render, TestAppContext, Window,
        WindowBounds, WindowOptions,
    };
    use serde_json::json;
    use wiremock::matchers::{body_json, header, method, path};
    use wiremock::{Mock, ResponseTemplate};

    fn open<V: Render + 'static>(
        cx: &mut TestAppContext,
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    ) -> (AnyWindowHandle, Entity<V>) {
        cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(1100.), px(760.)),
                })),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| build(window, cx))).expect("open test window")
        })
    }

    fn fill(window: AnyWindowHandle, cx: &mut TestAppContext, fields: &[(&'static str, &str)]) {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            for (id, text) in fields {
                window.click(*id, cx);
                window.input(text, cx);
            }
        })
        .unwrap();
    }

    fn click(window: AnyWindowHandle, cx: &mut TestAppContext, id: &'static str) {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
    }

    fn press(window: AnyWindowHandle, cx: &mut TestAppContext, key: &str) {
        cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
    }

    fn refusal(status: u16, code: &str) -> ResponseTemplate {
        ResponseTemplate::new(status)
            .set_body_json(json!({ "success": false, "message": "From the server", "error": code }))
    }

    /// Una contraseña no se pinta tal como se escribe, en ninguno de los
    /// formularios.
    ///
    /// Rotura que atrapa: un campo de contraseña a la vista de quien mire la
    /// pantalla (una llamada compartida, alguien detrás).
    #[gpui_kit::test]
    fn a_password_is_never_shown_as_typed(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.install(cx);
        let (_, sign_in) = open(cx, SignIn::new);
        let (_, new_password) = open(cx, NewPassword::new);

        cx.update(|cx| {
            let sign_in = sign_in.read(cx);
            assert!(sign_in.password.read(cx).presentation().is_masked());
            assert!(!sign_in.username.read(cx).presentation().is_masked(), "el usuario sí se lee");
            let new_password = new_password.read(cx);
            for field in [&new_password.current, &new_password.next, &new_password.confirm] {
                assert!(field.read(cx).presentation().is_masked());
            }
        });
    }

    /// La pantalla de entrada lleva la marca.
    ///
    /// Rotura que atrapa: una pantalla de entrada sin nada que diga de qué
    /// app es.
    #[gpui_kit::test]
    fn the_sign_in_screen_carries_the_brand(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.install(cx);
        let (window, _) = open(cx, SignIn::new);

        let shown = cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("brand").is_some()
        });
        assert!(shown.unwrap());
    }

    /// Un login que el servidor rechaza dice por qué, en el idioma de quien
    /// lo lee, y deja volver a intentarlo.
    ///
    /// Roturas que atrapa: tragarse el rechazo (la pantalla se queda igual y
    /// nadie sabe qué pasó); enseñar la etiqueta cruda o la frase en inglés
    /// del servidor; dejar el botón girando para siempre.
    #[gpui_kit::test]
    fn a_refused_sign_in_says_why(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.mount(
            Mock::given(method("POST")).and(path("/api/v1/auth/login")).respond_with(refusal(401, "invalid-credentials")),
        );
        server.install(cx);
        let (window, view) = open(cx, SignIn::new);

        fill(window, cx, &[("sign-in-username", "ana"), ("sign-in-password", "no-es-esta")]);
        // Con Intro, como lo manda casi todo el mundo.
        press(window, cx, "enter");

        wait_until(cx, "el rechazo llega a la pantalla", |cx| cx.update(|cx| view.read(cx).error.is_some()));
        let (error, busy) = cx.update(|cx| (view.read(cx).error.clone(), view.read(cx).busy));
        assert_eq!(error.as_deref(), Some("Falló la autenticación"));
        assert!(!busy, "el botón se quedó esperando");
        let shown = cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("sign-in-error").is_some()
        });
        assert!(shown.unwrap(), "el fallo no está en pantalla");
    }

    /// Lo que el servidor va a rechazar no se manda, y se dice.
    ///
    /// Roturas que atrapa: gastar un intento de login (hay un tope por cuenta
    /// y por IP) con una contraseña que no puede ser; mandar un formulario
    /// vacío.
    #[gpui_kit::test]
    fn what_the_server_would_refuse_is_not_sent(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.install(cx);
        let (window, view) = open(cx, SignIn::new);

        click(window, cx, "sign-in-submit");
        assert_eq!(cx.update(|cx| view.read(cx).error.clone()), None);

        fill(window, cx, &[("sign-in-username", "ana"), ("sign-in-password", "corta")]);
        click(window, cx, "sign-in-submit");
        cx.run_until_parked();

        assert_eq!(
            cx.update(|cx| view.read(cx).error.clone()).as_deref(),
            Some("La contraseña tiene que tener al menos 8 caracteres")
        );
        assert!(!cx.update(|cx| view.read(cx).busy));
        assert_eq!(server.requests().len(), 0, "se mandó algo al servidor");
    }

    /// «¿Olvidaste tu contraseña?» pide el enlace para quien ya se escribió,
    /// y dice lo mismo exista o no la cuenta.
    ///
    /// Roturas que atrapa: hacer escribir el usuario dos veces; que el botón
    /// no pida nada; pedir el correo en un idioma que no es el de la pantalla;
    /// no decir que se pidió; no poder volver a entrar.
    #[gpui_kit::test]
    fn forgetting_the_password_asks_for_the_link(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.mount(
            Mock::given(method("POST"))
                .and(path("/api/v1/public/account/forgot"))
                .and(body_json(json!({ "login": "ana" })))
                .and(header("Accept-Language", "es"))
                .respond_with(ResponseTemplate::new(202).set_body_json(json!({ "success": true }))),
        );
        server.install(cx);
        let (window, view) = open(cx, SignIn::new);
        fill(window, cx, &[("sign-in-username", "ana")]);

        click(window, cx, "sign-in-forgot");
        assert_eq!(cx.update(|cx| view.read(cx).forgot), Some(Forgot::Asking));
        assert_eq!(cx.update(|cx| view.read(cx).forgot_login.read(cx).value().to_string()), "ana");

        click(window, cx, "forgot-send");
        wait_until(cx, "dice que el enlace se pidió", |cx| {
            cx.update(|cx| view.read(cx).forgot == Some(Forgot::Sent))
        });
        assert_eq!(server.hits("/api/v1/public/account/forgot"), 1);
        let (sent, send_again) = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                (window.try_find("forgot-sent").is_some(), window.try_find("forgot-send").is_some())
            })
            .unwrap();
        assert!(sent, "no dice que se pidió");
        assert!(!send_again, "deja pedirlo otra vez sin más");

        click(window, cx, "forgot-back");
        assert_eq!(cx.update(|cx| view.read(cx).forgot), None);
    }

    /// Un «demasiados intentos» al pedir el enlace se dice, y no se da por
    /// pedido.
    ///
    /// Rotura que atrapa: decir «te llegó un enlace» cuando el servidor no
    /// mandó ninguno.
    #[gpui_kit::test]
    fn a_refused_link_request_is_not_reported_as_sent(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.mount(
            Mock::given(method("POST"))
                .and(path("/api/v1/public/account/forgot"))
                .respond_with(refusal(429, "rate-limited")),
        );
        server.install(cx);
        let (window, view) = open(cx, SignIn::new);
        fill(window, cx, &[("sign-in-username", "ana")]);
        click(window, cx, "sign-in-forgot");
        click(window, cx, "forgot-send");

        wait_until(cx, "el rechazo llega", |cx| cx.update(|cx| view.read(cx).error.is_some()));
        assert_eq!(cx.update(|cx| view.read(cx).forgot), Some(Forgot::Asking));
        assert_eq!(
            cx.update(|cx| view.read(cx).error.clone()),
            Some(cac_core::text(cac_core::Locale::Es, "errors:rate-limited"))
        );
    }

    /// El cambio de contraseña reprocha lo que no vale y no lo manda.
    ///
    /// Roturas que atrapa: mandar una repetición que no coincide; no decir
    /// por qué el botón no hace nada; que un rechazo del servidor (la actual
    /// no es ésa) no llegue a la pantalla.
    #[gpui_kit::test]
    fn a_new_password_that_does_not_hold_is_not_sent(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.mount(
            Mock::given(method("POST"))
                .and(path("/api/v1/auth/change-password"))
                .respond_with(refusal(400, "invalid-credentials")),
        );
        server.install(cx);
        cx.update(|cx| {
            let ana = serde_json::from_value(json!({ "id": "u1", "username": "ana", "mustChangePassword": true }));
            crate::backend::Backend::core(cx).sign_in(ana.unwrap(), "access".into(), "refresh".into()).unwrap();
        });
        let (window, view) = open(cx, NewPassword::new);

        fill(
            window,
            cx,
            &[
                ("new-password-current", "la-de-antes"),
                ("new-password-next", "la-mia-propia"),
                ("new-password-confirm", "la-mia-propio"),
            ],
        );
        let complaint = cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("new-password-error").is_some()
        });
        assert!(complaint.unwrap(), "no reprocha la repetición");
        press(window, cx, "enter");
        click(window, cx, "new-password-submit");
        cx.run_until_parked();
        assert_eq!(server.requests().len(), 0, "se mandó una repetición que no coincide");

        // Corregida la repetición, se manda; y lo que conteste el servidor
        // llega a la pantalla.
        press(window, cx, "backspace");
        cx.update_window(window, |_, window, cx| window.input("a", cx)).unwrap();
        click(window, cx, "new-password-submit");
        wait_until(cx, "el rechazo del servidor llega", |cx| cx.update(|cx| view.read(cx).error.is_some()));
        assert_eq!(server.hits("/api/v1/auth/change-password"), 1);
        assert_eq!(cx.update(|cx| view.read(cx).error.clone()).as_deref(), Some("Falló el cambio"));
        let (refused, complaint) = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                (window.try_find("new-password-refused").is_some(), window.try_find("new-password-error").is_some())
            })
            .unwrap();
        assert!(refused, "el rechazo del servidor no está en pantalla");
        assert!(!complaint, "reprocha lo escrito cuando lo que falló fue el servidor");
    }

    /// El botón de invitado no está: prometía algo que la nativa no hace
    /// (command-and-control-680).
    ///
    /// Roturas que atrapa: volver a pintar un botón sin función en el
    /// formulario de entrar, o en el de «olvidé mi contraseña».
    #[gpui_kit::test]
    fn there_is_no_guest_button_on_any_sign_in_step(cx: &mut TestAppContext) {
        let server = FakeServer::start();
        server.install(cx);
        let (window, _) = open(cx, SignIn::new);
        let shown = |cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find("sign-in-guest").is_some()
            })
            .unwrap()
        };
        assert!(!shown(cx), "sigue el botón de invitado");
        click(window, cx, "sign-in-forgot");
        assert!(!shown(cx), "sigue el botón de invitado al pedir el enlace");
    }

    fn browser_server(token: ResponseTemplate) -> FakeServer {
        let server = FakeServer::start();
        server.mount(Mock::given(method("POST")).and(path("/api/v1/auth/desktop/requests")).respond_with(
            ResponseTemplate::new(201).set_body_json(json!({
                "success": true,
                "data": { "requestId": "r1", "authorizeUrl": AUTHORIZE_URL, "expiresAt": "2026-12-04T10:10:00Z" },
            })),
        ));
        server.mount(Mock::given(method("POST")).and(path("/api/v1/auth/desktop/token")).respond_with(token));
        server
    }

    const AUTHORIZE_URL: &str = "https://cac.example/app/desktop-authorize#r1";

    /// El puerto y el `state` que la app mandó al empezar.
    fn started(server: &FakeServer) -> (u16, String) {
        let request = server.requests().into_iter().find(|r| r.url.path() == "/api/v1/auth/desktop/requests").expect("no se pidió");
        let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
        (body["port"].as_u64().unwrap() as u16, body["state"].as_str().unwrap().to_string())
    }

    /// Hace de navegador que vuelve: un GET al loopback, contestado.
    fn come_back(port: u16, state: &str) -> String {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(stream, "GET /callback?code=the-code&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    fn shown(window: AnyWindowHandle, cx: &mut TestAppContext, id: &'static str) -> bool {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    /// «Entrar con el navegador» abre la página de aprobar que dio el
    /// servidor y espera, con «Abrir otra vez» y «Cancelar» en lugar del
    /// formulario.
    ///
    /// Roturas que atrapa: no abrir nada (o abrir otra cosa que la del
    /// servidor); dejar el formulario a la vista mientras se espera; no
    /// ofrecer cómo volver a abrirla ni cómo salir; mandar al servidor un
    /// equipo sin nombre o un sistema que no conoce.
    #[gpui_kit::test]
    fn signing_in_with_the_browser_opens_the_authorize_page_and_waits(cx: &mut TestAppContext) {
        let server = browser_server(ResponseTemplate::new(500));
        server.install(cx);
        let (window, view) = open(cx, SignIn::new);
        assert!(shown(window, cx, "sign-in-browser"));

        click(window, cx, "sign-in-browser");
        wait_until(cx, "se abre la página de aprobar", |cx| cx.opened_url().is_some());
        assert_eq!(cx.opened_url().as_deref(), Some(AUTHORIZE_URL));
        assert!(shown(window, cx, "sign-in-browser-waiting"));
        assert!(shown(window, cx, "sign-in-browser-reopen"));
        assert!(shown(window, cx, "sign-in-browser-cancel"));
        assert!(!shown(window, cx, "sign-in-username"), "el formulario sigue a la vista");

        let request = server.requests().into_iter().find(|r| r.url.path() == "/api/v1/auth/desktop/requests").unwrap();
        let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
        assert!(!body["deviceName"].as_str().unwrap().is_empty());
        assert!(["linux", "macos", "windows"].contains(&body["deviceOs"].as_str().unwrap()));
        assert_eq!(body["appVersion"], env!("CARGO_PKG_VERSION"));

        click(window, cx, "sign-in-browser-reopen");
        assert_eq!(cx.opened_url().as_deref(), Some(AUTHORIZE_URL));
        assert!(cx.update(|cx| view.read(cx).browser.is_some()), "abrir otra vez cortó la espera");
    }

    /// Volver del navegador con el `state` bueno deja la sesión iniciada.
    ///
    /// Roturas que atrapa: no canjear el código; canjearlo sin guardar la
    /// sesión; dejar la pantalla esperando tras entrar.
    #[gpui_kit::test]
    fn coming_back_from_the_browser_signs_in(cx: &mut TestAppContext) {
        let server = browser_server(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": { "accessToken": "a", "refreshToken": "r", "session": { "id": "u1", "username": "ana" } },
        })));
        server.install(cx);
        let (window, view) = open(cx, SignIn::new);
        click(window, cx, "sign-in-browser");
        wait_until(cx, "se abre la página de aprobar", |cx| cx.opened_url().is_some());

        let (port, state) = started(&server);
        let answer = come_back(port, &state);
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");

        let snapshot = cx.update(|cx| crate::backend::Backend::snapshot(cx));
        wait_until(cx, "la sesión llega", |cx| cx.update(|cx| snapshot.read(cx).session.is_some()));
        assert_eq!(cx.update(|cx| snapshot.read(cx).session.as_ref().map(|s| s.username.clone())).as_deref(), Some("ana"));
        wait_until(cx, "deja de esperar", |cx| cx.update(|cx| view.read(cx).browser.is_none()));
        assert_eq!(cx.update(|cx| view.read(cx).error.clone()), None);
    }

    /// «Cancelar» vuelve al formulario y cierra el puerto local.
    ///
    /// Roturas que atrapa: dejar escuchando el puerto tras cancelar (una
    /// aprobación tardía entraría sin que nadie lo pidiera); no devolver el
    /// formulario.
    #[gpui_kit::test]
    fn cancelling_closes_the_port(cx: &mut TestAppContext) {
        let server = browser_server(ResponseTemplate::new(500));
        server.install(cx);
        let (window, view) = open(cx, SignIn::new);
        click(window, cx, "sign-in-browser");
        wait_until(cx, "se abre la página de aprobar", |cx| cx.opened_url().is_some());
        let (port, _) = started(&server);
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok(), "no escuchaba");

        click(window, cx, "sign-in-browser-cancel");
        assert!(cx.update(|cx| view.read(cx).browser.is_none()));
        assert!(shown(window, cx, "sign-in-username"), "no vuelve el formulario");
        wait_until(cx, "el puerto se cierra", |_| std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
        assert_eq!(server.hits("/api/v1/auth/desktop/token"), 0);
    }

    /// Si el pedido caduca sin vuelta, se dice y vuelve el formulario.
    ///
    /// Roturas que atrapa: esperar para siempre; caducar en silencio (la
    /// pantalla vuelve sin decir por qué).
    #[gpui_kit::test]
    fn an_expired_request_says_so(cx: &mut TestAppContext) {
        let server = browser_server(ResponseTemplate::new(500));
        server.install_with(cx, |config| config.browser_sign_in_for = std::time::Duration::from_millis(300));
        let (window, view) = open(cx, SignIn::new);
        click(window, cx, "sign-in-browser");

        wait_until(cx, "dice que caducó", |cx| cx.update(|cx| view.read(cx).error.is_some()));
        assert_eq!(
            cx.update(|cx| view.read(cx).error.clone()),
            Some(cac_core::text(cac_core::Locale::Es, "errors:request-expired"))
        );
        assert!(cx.update(|cx| view.read(cx).browser.is_none()));
        assert!(shown(window, cx, "sign-in-error"));
        assert!(shown(window, cx, "sign-in-username"));
    }

    #[cfg(unix)]
    mod one_password {
        use super::{click, fill, open, press, refusal, shown, wait_until, FakeServer, SignIn};
        use wiremock::matchers::{method, path};
        use wiremock::Mock;
        use crate::onepassword::fake::FakeOp;
        use crate::onepassword::OnePassword;
        use crate::system::Os;
        use gpui_kit::test::TestWindowExt;
        use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
        use std::time::Duration;

        /// The address a login for that fake server is saved with.
        fn saved(server: &FakeServer) -> String {
            format!("http://127.0.0.1:{}/app/login", server.port())
        }

        /// The screen with that `op` installed, against the fake server (whose
        /// host is 127.0.0.1).
        fn screen(cx: &mut TestAppContext, fake: &FakeOp, timeout: Option<Duration>) -> (FakeServer, AnyWindowHandle, Entity<SignIn>) {
            let server = FakeServer::start();
            server.install(cx);
            let found = OnePassword::find(Os::Linux, Some(fake.folder.clone().into_os_string()), &format!("http://127.0.0.1:{}", server.port()))
                .expect("the fake op is found");
            let found = match timeout {
                Some(timeout) => found.with_timeout(timeout),
                None => found,
            };
            cx.update(|cx| cx.set_global(found));
            let (window, view) = open(cx, SignIn::new);
            (server, window, view)
        }

        fn typed(cx: &mut TestAppContext, view: &Entity<SignIn>) -> (String, String) {
            cx.update(|cx| view.read(cx).typed(cx))
        }

        fn filled(cx: &mut TestAppContext, view: &Entity<SignIn>) {
            wait_until(cx, "the fields are filled", |cx| !typed(cx, view).1.is_empty());
        }

        fn problem(cx: &mut TestAppContext, view: &Entity<SignIn>) -> String {
            wait_until(cx, "the screen says why", |cx| cx.update(|cx| view.read(cx).op_problem.is_some()));
            cx.update(|cx| view.read(cx).op_problem.clone().unwrap())
        }

        fn text(key: &str) -> String {
            cac_core::text(cac_core::Locale::Es, key)
        }

        /// Catches: offering a button that cannot work.
        #[gpui_kit::test]
        fn without_op_there_is_no_button(cx: &mut TestAppContext) {
            let server = FakeServer::start();
            server.install(cx);
            let (window, _) = open(cx, SignIn::new);
            assert!(!shown(window, cx, "sign-in-op"));
            assert!(shown(window, cx, "sign-in-browser"));
        }

        /// Catches: not filling, filling and signing in on its own, or leaving
        /// the form unable to be sent afterwards.
        #[gpui_kit::test]
        fn one_login_fills_both_fields_and_does_not_sign_in(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            fake.accounts(&["ana@example.com"]).secret("i1", "ana", "s3cret-of-ana");
            let (server, window, view) = screen(cx, &fake, None);
            fake.items(&[("i1", "ana", &saved(&server))]);

            click(window, cx, "sign-in-op");
            filled(cx, &view);
            cx.run_until_parked();

            assert_eq!(typed(cx, &view), ("ana".into(), "s3cret-of-ana".into()));
            assert!(shown(window, cx, "sign-in-op-filled"));
            assert_eq!(server.requests().len(), 0, "it signed in on its own");
            assert!(cx.update(|cx| view.read(cx).password.read(cx).presentation().is_masked()));
            // The password has the focus: Enter sends it.
            press(window, cx, "enter");
            wait_until(cx, "the person's Enter sends it", |_| server.hits("/api/v1/auth/login") == 1);
        }

        /// Catches: filling the first of several without asking.
        #[gpui_kit::test]
        fn several_logins_wait_for_a_choice(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            fake.accounts(&["ana@example.com"]).secret("i2", "admin", "s3cret-of-admin");
            let (server, window, view) = screen(cx, &fake, None);
            fake.items(&[("i1", "ana", &saved(&server)), ("i2", "admin", &saved(&server))]);

            click(window, cx, "sign-in-op");
            wait_until(cx, "the logins are listed", |cx| shown(window, cx, "sign-in-op-login-1"));
            assert!(shown(window, cx, "sign-in-op-login-0"));
            assert_eq!(typed(cx, &view), (String::new(), String::new()));

            click(window, cx, "sign-in-op-login-1");
            filled(cx, &view);
            assert_eq!(typed(cx, &view), ("admin".into(), "s3cret-of-admin".into()));
            assert!(!fake.calls().iter().any(|call| call.starts_with("item get i1")), "it read one nobody chose");
        }

        /// Catches: searching the default account when there are several.
        #[gpui_kit::test]
        fn several_accounts_wait_for_a_choice(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            fake.accounts(&["ana@example.com", "ana@work.example.com"]).secret("i1", "ana", "s3cret-of-ana");
            let (server, window, view) = screen(cx, &fake, None);
            fake.items(&[("i1", "ana", &saved(&server))]);

            click(window, cx, "sign-in-op");
            wait_until(cx, "the accounts are listed", |cx| shown(window, cx, "sign-in-op-account-1"));
            assert_eq!(fake.calls().len(), 1, "it searched before being told where");

            click(window, cx, "sign-in-op-account-1");
            filled(cx, &view);
            let calls = fake.calls();
            assert!(calls[1..].iter().all(|call| call.ends_with("--account U-ana@work.example.com")), "{calls:?}");
        }

        /// Catches: saying nothing when there is no login for this server, or
        /// filling a look-alike's.
        #[gpui_kit::test]
        fn no_login_for_this_host_says_what_to_do(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            fake.accounts(&["ana@example.com"]).items(&[("i1", "ana", "https://127.0.0.1.evil.com/login")]);
            let (server, window, view) = screen(cx, &fake, None);

            click(window, cx, "sign-in-op");
            let said = problem(cx, &view);
            let host = format!("127.0.0.1:{}", server.port());
            assert_eq!(said, cac_core::text_with(cac_core::Locale::Es, "common:account.onePasswordNone", &[("host", &host)]));
            assert!(shown(window, cx, "sign-in-op-error"));
            assert_eq!(typed(cx, &view), (String::new(), String::new()));
            assert!(!fake.calls().iter().any(|call| call.starts_with("item get")));
        }

        /// Catches: one vague message for three different things, or showing
        /// what `op` wrote.
        #[gpui_kit::test]
        fn a_failed_approval_and_a_closed_integration_say_so(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            fake.accounts(&["ana@example.com"]).file("list.err", "[ERROR] authorization prompt dismissed, please try again");
            let (_server, window, view) = screen(cx, &fake, None);

            click(window, cx, "sign-in-op");
            assert_eq!(problem(cx, &view), text("common:account.onePasswordRefused"));

            fake.accounts(&[]);
            click(window, cx, "sign-in-op");
            wait_until(cx, "the second answer", |cx| cx.update(|cx| view.read(cx).op_problem.as_deref() == Some(&text("common:account.onePasswordOff"))));

            fake.accounts(&["ana@example.com"]).file("list.err", "[ERROR] something with s3cret in it");
            click(window, cx, "sign-in-op");
            wait_until(cx, "the third answer", |cx| cx.update(|cx| view.read(cx).op_problem.as_deref() == Some(&text("common:account.onePasswordFailed"))));
        }

        /// Catches: an item with no password filling half the form.
        #[gpui_kit::test]
        fn an_item_without_a_password_fills_nothing(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            fake.accounts(&["ana@example.com"]).secret("i1", "ana", "");
            let (server, window, view) = screen(cx, &fake, None);
            fake.items(&[("i1", "ana", &saved(&server))]);

            click(window, cx, "sign-in-op");
            assert_eq!(problem(cx, &view), text("common:account.onePasswordEmpty"));
            assert_eq!(typed(cx, &view), (String::new(), String::new()));
        }

        /// Catches: a button that spins for ever.
        #[gpui_kit::test]
        fn a_silent_op_ends_in_a_message(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            fake.accounts(&["ana@example.com"]).file("accounts.sleep", "600");
            let (_server, window, view) = screen(cx, &fake, Some(Duration::from_millis(300)));

            click(window, cx, "sign-in-op");
            assert!(shown(window, cx, "sign-in-op-cancel"));
            assert_eq!(problem(cx, &view), text("common:account.onePasswordTimeout"));
            assert!(!shown(window, cx, "sign-in-op-cancel"));
        }

        /// Catches: an answer that arrives after giving up and overwrites what
        /// the person typed by hand.
        #[gpui_kit::test]
        fn cancelling_leaves_what_was_typed(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            fake.accounts(&["ana@example.com"]).file("accounts.sleep", "600");
            let (_server, window, view) = screen(cx, &fake, None);

            fill(window, cx, &[("sign-in-username", "by-hand"), ("sign-in-password", "typed-by-hand")]);
            click(window, cx, "sign-in-op");
            click(window, cx, "sign-in-op-cancel");
            cx.run_until_parked();

            assert!(!shown(window, cx, "sign-in-op-cancel"));
            assert!(shown(window, cx, "sign-in-op-hint"));
            assert_eq!(typed(cx, &view), ("by-hand".into(), "typed-by-hand".into()));
            assert_eq!(cx.update(|cx| view.read(cx).op_problem.clone()), None);
        }

        /// The answer is already on its way when the person gives up.
        ///
        /// Catches: a late answer of `op` searching, filling the fields or
        /// writing on the screen after «Cancel».
        #[gpui_kit::test]
        fn an_answer_that_arrives_after_cancelling_does_nothing(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            fake.accounts(&["ana@example.com"]).secret("i1", "ana", "s3cret-of-ana");
            let (server, window, view) = screen(cx, &fake, None);
            fake.items(&[("i1", "ana", &saved(&server))]);
            cx.executor().allow_parking();

            // Nothing runs the interface's tasks until `run_until_parked`, so
            // the answer waits there while the person cancels.
            click(window, cx, "sign-in-op");
            while !fake.folder.join("answered").exists() {
                std::thread::yield_now();
            }
            // Only for the thread to hand it over: too short a pause can hide
            // the breakage, never make this fail.
            std::thread::sleep(Duration::from_millis(300));
            click(window, cx, "sign-in-op-cancel");
            cx.run_until_parked();

            assert_eq!(fake.calls().len(), 1, "it went on searching");
            assert!(shown(window, cx, "sign-in-op-hint"));
            assert_eq!(typed(cx, &view), (String::new(), String::new()));
            assert_eq!(cx.update(|cx| view.read(cx).op_problem.clone()), None);
        }

        /// The screen with both fields filled by 1Password.
        fn filled_screen(cx: &mut TestAppContext, fake: &FakeOp) -> (FakeServer, AnyWindowHandle, Entity<SignIn>) {
            fake.accounts(&["ana@example.com"]).secret("i1", "ana", "s3cret-of-ana");
            let (server, window, view) = screen(cx, fake, None);
            fake.items(&[("i1", "ana", &saved(&server))]);
            click(window, cx, "sign-in-op");
            filled(cx, &view);
            (server, window, view)
        }

        /// The password is gone, the user stays and nothing says it is ready.
        fn assert_taken_back(window: AnyWindowHandle, cx: &mut TestAppContext, view: &Entity<SignIn>) {
            assert_eq!(typed(cx, view), ("ana".into(), String::new()), "the password stayed in the field");
            assert!(!shown(window, cx, "sign-in-op-filled"), "it still says it is ready");
        }

        /// Catches: leaving a password the server refused behind the eye button.
        #[gpui_kit::test]
        fn a_refused_sign_in_takes_the_filled_password_back(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            let (server, window, view) = filled_screen(cx, &fake);
            server.mount(Mock::given(method("POST")).and(path("/api/v1/auth/login")).respond_with(refusal(401, "invalid-credentials")));

            press(window, cx, "enter");
            wait_until(cx, "the refusal shows", |cx| cx.update(|cx| view.read(cx).error.is_some()));

            assert_taken_back(window, cx, &view);
        }

        /// Catches: the password of the first go surviving a second one that
        /// the person cancels.
        #[gpui_kit::test]
        fn cancelling_a_second_go_takes_the_filled_password_back(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            let (_server, window, view) = filled_screen(cx, &fake);
            fake.file("accounts.sleep", "600");

            click(window, cx, "sign-in-op");
            click(window, cx, "sign-in-op-cancel");
            cx.run_until_parked();

            assert_taken_back(window, cx, &view);
        }

        /// Catches: the same, when the second go is not approved.
        #[gpui_kit::test]
        fn a_refused_second_go_takes_the_filled_password_back(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            let (_server, window, view) = filled_screen(cx, &fake);
            fake.file("list.err", "[ERROR] authorization prompt dismissed, please try again");

            click(window, cx, "sign-in-op");
            assert_eq!(problem(cx, &view), text("common:account.onePasswordRefused"));

            assert_taken_back(window, cx, &view);
        }

        /// Catches: wiping a password the person corrected by hand.
        #[gpui_kit::test]
        fn a_password_edited_by_hand_is_not_taken_back(cx: &mut TestAppContext) {
            let fake = FakeOp::new();
            let (_server, window, view) = filled_screen(cx, &fake);
            // The focus is on the password.
            cx.update_window(window, |_, window, cx| window.input("!", cx)).unwrap();
            cx.run_until_parked();
            let edited = typed(cx, &view).1;
            assert!(!shown(window, cx, "sign-in-op-filled"));
            fake.file("accounts.sleep", "600");

            click(window, cx, "sign-in-op");
            click(window, cx, "sign-in-op-cancel");
            cx.run_until_parked();

            assert_eq!(typed(cx, &view).1, edited);
            assert!(edited.contains('!'));
        }

        /// Waits for 1Password to be asked, does `leave`, and waits for `op`
        /// to be gone.
        #[cfg(target_os = "linux")]
        fn assert_leaving_ends_op(cx: &mut TestAppContext, leave: &'static str) {
            let fake = FakeOp::new();
            fake.accounts(&["ana@example.com"]).file("accounts.sleep", "600");
            let (_server, window, _view) = screen(cx, &fake, None);
            fill(window, cx, &[("sign-in-username", "ana"), ("sign-in-password", "typed-by-hand")]);
            click(window, cx, "sign-in-op");
            wait_until(cx, "op is running", |_| fake.sleeping().is_some());
            let process = std::path::PathBuf::from(format!("/proc/{}", fake.sleeping().unwrap()));
            assert!(process.exists());

            click(window, cx, leave);
            wait_until(cx, "op is ended", |_| !process.exists());
        }

        /// Catches: «Cancel» that only hides the wait.
        #[cfg(target_os = "linux")]
        #[gpui_kit::test]
        fn cancel_ends_op(cx: &mut TestAppContext) {
            assert_leaving_ends_op(cx, "sign-in-op-cancel");
        }

        /// Catches: signing in by hand with 1Password still asking behind.
        #[cfg(target_os = "linux")]
        #[gpui_kit::test]
        fn signing_in_by_hand_ends_op(cx: &mut TestAppContext) {
            assert_leaving_ends_op(cx, "sign-in-submit");
        }

        /// Catches: going to the browser with 1Password still asking behind.
        #[cfg(target_os = "linux")]
        #[gpui_kit::test]
        fn going_to_the_browser_ends_op(cx: &mut TestAppContext) {
            assert_leaving_ends_op(cx, "sign-in-browser");
        }
    }
}
