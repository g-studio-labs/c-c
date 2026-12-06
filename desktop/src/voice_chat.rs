//! El chat de la llamada en la sala: un botón con los no leídos en los mandos
//! y un panel al lado con la lista y la caja de escribir.
//!
//! Como `CallChatPanel.tsx` y `CallChat.tsx`. Qué mensajes hay, cuáles son
//! tuyos y cuántos no se han leído lo decide el core (`cac_core::call_chat`);
//! aquí sólo se pinta y se le pasa cada gesto. Sólo la pestaña «Llamada»: el
//! chat del canal sigue en su sitio.

use cac_core::{CallMessage, VoiceState, REACTION_EMOJIS};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::backend::Backend;
use crate::lang::{locale, tr};
use crate::theme::Leading as _;
use crate::workspace::Workspace;

/// Lo que el chat de la llamada lleva entre pintados.
#[derive(Default)]
pub(crate) struct CallChatUi {
    input: Option<Entity<InputState>>,
    subscription: Option<Subscription>,
    /// El mensaje al que se le está eligiendo una reacción.
    picking: Option<String>,
    /// Lo que no salió (escribir, retirar, reaccionar).
    pub error: Option<String>,
    /// Hay un envío en camino: Enter no manda dos veces.
    sending: bool,
    /// Cuántos mensajes se habían pintado: al crecer, se baja al fondo.
    seen: usize,
    /// De qué llamada es lo escrito en la caja: la caja es una para todas.
    session: Option<String>,
    scroll: ScrollHandle,
}

#[cfg(test)]
impl CallChatUi {
    /// Lo que hay escrito en la caja.
    pub(crate) fn draft(&self, cx: &App) -> String {
        self.input.as_ref().map(|input| input.read(cx).value().to_string()).unwrap_or_default()
    }
}

fn initials(name: &str) -> String {
    cac_core::person_initials(name)
}

fn clock(created_at: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(created_at).map(|at| at.with_timezone(&chrono::Local).format("%H:%M").to_string()).unwrap_or_default()
}

/// El botón de los mandos: abre y cierra el panel, y lleva la cuenta de lo
/// que no se ha leído.
pub(crate) fn chat_button(state: &VoiceState, cx: &App) -> Option<AnyElement> {
    state.session_id.as_ref()?;
    let theme = cx.theme();
    let (danger, background) = (theme.danger, theme.background);
    let open = state.chat.open;
    let unread = state.chat.unread;
    let label = tr(cx, if open { "common:last.hideChat" } else { "chat:callChatTitle" });
    Some(div()
        .relative()
        .flex_none()
        .child(
            crate::voice::round_button("voice-chat", Lucide::MessageSquare, label, open, cx)
                .on_click(move |_, _, cx| Backend::core(cx).voice().set_chat_open(!open))
                .test_support(),
        )
        .children((unread > 0 && !open).then(|| {
            div()
                .id("voice-chat-unread")
                .absolute()
                .top(px(-2.))
                .right(px(-2.))
                .min_w(px(18.))
                .h(px(18.))
                .px_1()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(danger)
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .text_color(background)
                .aria_label(unread.to_string())
                .child(if unread > 99 { "99+".to_string() } else { unread.to_string() })
                .test_support()
        }))
        .into_any_element())
}

impl Workspace {
    fn chat_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = &self.call_chat.input {
            return input.clone();
        }
        let placeholder = tr(cx, "chat:callChatPlaceholder");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        self.call_chat.subscription = Some(cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.send_call_chat(window, cx);
            }
        }));
        self.call_chat.input = Some(input.clone());
        input
    }

    /// La caja sólo se vacía si el mensaje salió: perder lo escrito por un
    /// parpadeo de la red es peor que el fallo.
    fn send_call_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.call_chat.input.clone() else { return };
        let body = input.read(cx).value().trim().to_string();
        if body.is_empty() || self.call_chat.sending {
            return;
        }
        self.call_chat.sending = true;
        self.call_chat.error = None;
        let answer = Backend::ask(cx, move |core| async move { core.voice().send_chat(&body).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = answer.await.unwrap_or(Ok(()));
            let _ = this.update_in(cx, |this, window, cx| {
                this.call_chat.sending = false;
                match result {
                    Ok(()) => input.update(cx, |state, cx| state.set_value("", window, cx)),
                    Err(error) => this.call_chat.error = Some(cac_core::error_phrase(locale(cx), &error, Some("common:misc.errSave"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn call_chat_task<F, Fut>(&mut self, cx: &mut Context<Self>, run: F)
    where
        F: FnOnce(cac_core::Core) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<(), cac_core::ApiError>> + Send + 'static,
    {
        self.call_chat.error = None;
        let answer = Backend::ask(cx, run);
        cx.spawn(async move |this, cx| {
            if let Err(error) = answer.await.unwrap_or(Ok(())) {
                let _ = this.update(cx, |this, cx| {
                    this.call_chat.error = Some(cac_core::error_phrase(locale(cx), &error, Some("chat:reactFailed")));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn call_chat_message(&self, message: &CallMessage, me: &str, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, foreground, border, accent, primary, danger) = (theme.muted_foreground, theme.foreground, theme.border, theme.accent, theme.primary, theme.danger);
        let id = message.id.clone();
        let mine = message.is_mine(me);
        let picking = self.call_chat.picking.as_deref() == Some(message.id.as_str());
        let pills = message.reactions.iter().enumerate().map(|(index, reaction)| {
            let (message_id, emoji, on) = (message.id.clone(), reaction.emoji.clone(), !reaction.mine);
            div()
                .id(SharedString::from(format!("call-chat-reaction-{}-{index}", message.id)))
                .flex()
                .items_center()
                .gap_1()
                .rounded_full()
                .border_1()
                .px_1p5()
                .h(px(22.))
                .text_size(px(12.))
                .cursor_pointer()
                .border_color(if reaction.mine { primary } else { border })
                .bg(if reaction.mine { primary.opacity(0.12) } else { accent.opacity(0.0) })
                .aria_selected(reaction.mine)
                .aria_label(format!("{} {}", reaction.emoji, reaction.count))
                .tooltip({
                    let names = reaction.names.join(", ");
                    move |window, cx| gpui_kit::component::tooltip::Tooltip::new(names.clone()).build(window, cx)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    let (message_id, emoji) = (message_id.clone(), emoji.clone());
                    this.call_chat_task(cx, move |core| async move { core.voice().react_chat(&message_id, &emoji, on).await });
                }))
                .child(crate::assets::emoji(&reaction.emoji, px(14.)))
                .child(reaction.count.to_string())
                .test_support()
        });
        let picker = picking.then(|| {
            div().flex().flex_wrap().gap_1().children(REACTION_EMOJIS.iter().map(|emoji| {
                let (message_id, choice) = (message.id.clone(), (*emoji).to_string());
                div()
                    .id(SharedString::from(format!("call-chat-pick-{}-{index}", message.id, index = *emoji)))
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(move |style| style.bg(accent))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.call_chat.picking = None;
                        let (message_id, choice) = (message_id.clone(), choice.clone());
                        let already = this.call_chat_has_mine(&message_id, &choice, cx);
                        this.call_chat_task(cx, move |core| async move { core.voice().react_chat(&message_id, &choice, !already).await });
                        cx.notify();
                    }))
                    .child(crate::assets::emoji(emoji, px(16.)))
                    .test_support()
            }))
        });
        let (pick_id, withdraw_id) = (id.clone(), id.clone());
        let withdraw_label = tr(cx, "chat:withdraw");
        div()
            .id(SharedString::from(format!("call-chat-msg-{}", message.id)))
            .flex()
            .gap_2()
            .child(
                div()
                    .size(px(26.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(theme.muted)
                    .text_size(px(11.))
                    .font_weight(FontWeight::BOLD)
                    .child(initials(&message.author_name)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(12.))
                            .text_color(muted)
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(foreground).truncate().child(message.author_name.clone()))
                            .child(clock(&message.created_at))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id(SharedString::from(format!("call-chat-react-{}", message.id)))
                                    .cursor_pointer()
                                    .rounded(px(4.))
                                    .p(px(2.))
                                    .hover(move |style| style.bg(accent).text_color(foreground))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.call_chat.picking = if this.call_chat.picking.as_deref() == Some(pick_id.as_str()) { None } else { Some(pick_id.clone()) };
                                        cx.notify();
                                    }))
                                    .child(Icon::new(Lucide::HeartPlus).size_3p5())
                                    .test_support(),
                            )
                            .when(mine, |this| {
                                this.child(
                                    div()
                                        .id(SharedString::from(format!("call-chat-withdraw-{}", message.id)))
                                        .cursor_pointer()
                                        .rounded(px(4.))
                                        .p(px(2.))
                                        .hover(move |style| style.bg(accent).text_color(danger))
                                        .aria_label(withdraw_label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let message_id = withdraw_id.clone();
                                            this.call_chat_task(cx, move |core| async move { core.voice().withdraw_chat(&message_id).await });
                                        }))
                                        .child(Icon::new(Lucide::Trash).size_3p5())
                                        .test_support(),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("call-chat-body-{}", message.id)))
                            .text_size(px(13.))
                            .aria_label(message.body.clone())
                            .child(message.body.clone())
                            .test_support(),
                    )
                    .children(picker)
                    .when(!message.reactions.is_empty(), |this| this.child(div().flex().flex_wrap().gap_1().children(pills))),
            )
            .test_support()
            .into_any_element()
    }

    fn call_chat_has_mine(&self, message_id: &str, emoji: &str, cx: &App) -> bool {
        Backend::snapshot(cx).read(cx).voice.chat.messages.iter().find(|m| m.id == message_id).is_some_and(|m| m.reactions.iter().any(|r| r.emoji == emoji && r.mine))
    }

    /// El panel de al lado de la sala, mientras está abierto.
    pub(crate) fn render_call_chat(&mut self, voice: &VoiceState, stage_shown: bool, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !stage_shown || !voice.chat.open || voice.session_id.is_none() {
            return None;
        }
        let input = self.chat_input(window, cx);
        // Lo que se dejó escrito en otra llamada no se manda a ésta.
        if self.call_chat.session != voice.session_id {
            self.call_chat.session = voice.session_id.clone();
            self.call_chat.picking = None;
            self.call_chat.error = None;
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        let theme = cx.theme();
        let (border, card, muted, danger) = (theme.border, theme.group_box, theme.muted_foreground, theme.danger);
        let me = Backend::snapshot(cx).read(cx).session.as_ref().map(|session| session.id.clone()).unwrap_or_default();
        let messages = &voice.chat.messages;
        if messages.len() != self.call_chat.seen {
            self.call_chat.seen = messages.len();
            self.call_chat.scroll.scroll_to_bottom();
        }
        let list: AnyElement = if messages.is_empty() {
            div().id("call-chat-empty").px_3().py_6().text_center().leading_xs().text_color(muted).child(tr(cx, "chat:callChatEmpty")).test_support().into_any_element()
        } else {
            let rows: Vec<AnyElement> = messages.iter().map(|message| self.call_chat_message(message, &me, cx)).collect();
            div().flex().flex_col().gap_3().p_3().children(rows).into_any_element()
        };
        let hide = tr(cx, "common:last.hideChat");
        Some(
            div()
                .id("call-chat")
                .w(px(340.))
                .flex_none()
                .flex()
                .flex_col()
                .border_l_1()
                .border_color(border)
                .bg(card)
                .child(
                    div()
                        .h(px(44.))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .px_3()
                        .border_b_1()
                        .border_color(border)
                        .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(tr(cx, "chat:callChat")))
                        .child(div().flex_1())
                        .child(
                            div()
                                .id("call-chat-close")
                                .cursor_pointer()
                                .rounded(px(4.))
                                .p(px(3.))
                                .aria_label(hide)
                                .on_click(|_, _, cx| Backend::core(cx).voice().set_chat_open(false))
                                .child(Icon::new(Lucide::X).size_4())
                                .test_support(),
                        ),
                )
                .child(div().id("call-chat-list").min_h_0().flex_1().overflow_y_scroll().track_scroll(&self.call_chat.scroll).child(list))
                .children(self.call_chat.error.clone().map(|error| div().id("call-chat-error").px_3().py_1().leading_xs().text_color(danger).aria_label(error.clone()).child(error).test_support()))
                .child(div().flex_none().border_t_1().border_color(border).p_2().child(Input::new(&input).id("call-chat-input")))
                .test_support()
                .into_any_element(),
        )
    }
}
