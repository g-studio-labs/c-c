//! El chat de la llamada en la que estás: lo que se escribe mientras dura, para
//! quien está dentro (`domain/call_message.go`).
//!
//! Vino de `app/src/store/call-chat.store.ts` y del `call:message` de
//! `hooks/use-report-events.ts`. El aviso en vivo no trae el texto: dice de qué
//! llamada es, y si es la tuya se vuelve a pedir el chat entero. Por eso lo que
//! se guarda es siempre la lista del servidor, sin duplicados posibles.
//! Lo que llegó mientras no estabas mirando (o durante un corte del stream) se
//! cuenta como no leído; lo cargado al entrar, no.

use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};

use crate::comms_wire::{ReactionSummary, REACTION_EMOJIS};
use crate::error::ApiError;
use crate::stream::ServerEvent;
use crate::voice::Voice;

/// Un mensaje de la llamada (`domain.CallMessage`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase", default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct CallMessage {
    pub id: String,
    pub session_id: String,
    pub author_user_id: Option<String>,
    pub author_guest_id: Option<String>,
    pub author_name: String,
    pub body: String,
    pub created_at: String,
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub reactions: Vec<ReactionSummary>,
}

/// El chat de la sala abierta.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct CallChat {
    pub messages: Vec<CallMessage>,
    /// Mensajes de otros desde la última vez que se miró el panel.
    pub unread: u32,
    /// El panel está abierto: lo que llega se ve, no se cuenta.
    pub open: bool,
    /// Ya se pidió una vez: la primera carga es el historial, no novedades.
    pub loaded: bool,
}

/// `call:message`: sólo dice de qué llamada es.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Incoming {
    session_id: String,
}

/// Las dos pestañas del panel (`CallChatPanel.tsx`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallChatTab {
    /// Lo que se queda con la llamada.
    Call,
    /// El hilo del canal.
    Channel,
}

/// El canal de la sala, si la hay en uno: el de la llamada de canal o el
/// del que salió la reunión. Una reunión suelta no tiene.
pub fn chat_space(state: &crate::voice::VoiceState) -> Option<String> {
    state.space_id.clone().or_else(|| state.meet_space_id.clone()).filter(|id| !id.is_empty())
}

/// Qué pestañas hay: «Llamada» si el servidor guardó la llamada, «Canal» si
/// hay canal. Sin llamada guardada queda sólo el canal, que es como era.
pub fn chat_tabs(has_call: bool, has_channel: bool) -> Vec<CallChatTab> {
    let mut tabs = Vec::new();
    if has_call {
        tabs.push(CallChatTab::Call);
    }
    if has_channel {
        tabs.push(CallChatTab::Channel);
    }
    tabs
}

/// La que se enseña: la pedida si existe, si no la que haya. Sin ninguna, nada.
pub fn shown_tab(wanted: CallChatTab, has_call: bool, has_channel: bool) -> Option<CallChatTab> {
    let tabs = chat_tabs(has_call, has_channel);
    if tabs.contains(&wanted) {
        Some(wanted)
    } else {
        tabs.first().copied()
    }
}

/// Si el botón del chat existe: con llamada guardada o con canal.
pub fn has_chat(state: &crate::voice::VoiceState) -> bool {
    state.session_id.is_some() || chat_space(state).is_some()
}

impl CallMessage {
    /// Si lo escribiste tú (sólo lo tuyo se retira). Un invitado es su
    /// identidad en la sala (`guest:<id>`).
    pub fn is_mine(&self, me: &str) -> bool {
        match me.strip_prefix("guest:") {
            Some(guest) => self.author_guest_id.as_deref() == Some(guest),
            None => !me.is_empty() && self.author_user_id.as_deref() == Some(me),
        }
    }
}

impl CallChat {
    /// Pone la lista que contestó el servidor y cuenta lo nuevo de otros.
    fn replace(&mut self, messages: Vec<CallMessage>, me: &str) {
        if self.loaded && !self.open {
            let fresh = messages.iter().filter(|m| !m.is_mine(me) && !self.messages.iter().any(|known| known.id == m.id)).count();
            self.unread = self.unread.saturating_add(fresh as u32);
        }
        self.messages = messages;
        self.loaded = true;
    }
}

impl Voice {
    fn my_id(&self) -> String {
        if let Some(guest) = self.guest_pass() {
            return guest.identity;
        }
        self.core.session().map(|session| session.id).unwrap_or_default()
    }

    /// Which chat is being looked at: the call kept by the server, or the one
    /// a guest reads with their pass.
    fn chat_key(&self) -> Option<String> {
        self.guest_pass().map(|guest| guest.pass).or_else(|| self.chat_session())
    }

    async fn read_chat(&self) -> Result<Vec<CallMessage>, ApiError> {
        if let Some(guest) = self.guest_pass() {
            return self.read_guest_chat(&guest).await;
        }
        let session = self.chat_session().unwrap_or_default();
        self.messages_of(&session).await
    }

    /// What was said in a call, also in one that is over (its summary in the
    /// channel).
    pub async fn messages_of(&self, session_id: &str) -> Result<Vec<CallMessage>, ApiError> {
        self.core.get_list(&format!("/api/v1/call-sessions/{session_id}/messages")).await
    }

    /// La llamada guardada de la sala, si hay sala y el servidor la abrió.
    fn chat_session(&self) -> Option<String> {
        self.state().session_id
    }

    /// Pide el chat de la llamada en la que estás. Al entrar y al volver el
    /// stream; el servidor manda sobre lo que hubiera.
    pub async fn load_chat(&self) {
        let Some(key) = self.chat_key() else { return };
        // Cada `call:message` (también una reacción o una edición) lanza su
        // carga, y pueden volver en desorden: la vieja borraría lo nuevo y,
        // al volver, se contaría otra vez como no leído.
        let turns = &self.core.own().call_chat_turn;
        let turn = turns.fetch_add(1, Ordering::SeqCst) + 1;
        let Ok(messages) = self.read_chat().await else { return };
        let me = self.my_id();
        // Se colgó (o cambió de llamada) mientras se pedía: ya no es lo que se mira.
        if self.chat_key().as_deref() != Some(key.as_str()) || turns.load(Ordering::SeqCst) != turn {
            return;
        }
        self.change(|state| state.chat.replace(messages, &me));
    }

    /// El panel del chat se abre o se cierra. Abrirlo deja todo leído.
    pub fn set_chat_open(&self, open: bool) {
        self.change(|state| {
            state.chat.open = open;
            if open {
                state.chat.unread = 0;
            }
        });
        self.poll_guest_chat();
    }

    /// Escribe a la llamada. La caja del que escribe sólo se vacía si salió.
    pub async fn send_chat(&self, body: &str) -> Result<(), ApiError> {
        let body = body.trim();
        if let Some(guest) = self.guest_pass().filter(|_| !body.is_empty()) {
            self.send_guest_chat(&guest, body).await?;
            self.load_chat().await;
            return Ok(());
        }
        let Some(session) = self.chat_session().filter(|_| !body.is_empty()) else { return Ok(()) };
        self.core.call_ok("POST", &format!("/api/v1/call-sessions/{session}/messages"), Some(serde_json::json!({ "body": body }))).await?;
        self.load_chat().await;
        Ok(())
    }

    /// Retira un mensaje tuyo.
    pub async fn withdraw_chat(&self, message_id: &str) -> Result<(), ApiError> {
        let Some(session) = self.chat_session() else { return Ok(()) };
        self.core.call_ok("DELETE", &format!("/api/v1/call-sessions/{session}/messages/{message_id}"), None).await?;
        self.load_chat().await;
        Ok(())
    }

    /// Pone o quita tu reacción: se ve al momento y vuelve atrás si el
    /// servidor dice que no.
    pub async fn react_chat(&self, message_id: &str, emoji: &str, on: bool) -> Result<(), ApiError> {
        let Some(session) = self.chat_session() else { return Ok(()) };
        if !REACTION_EMOJIS.contains(&emoji) {
            return Ok(());
        }
        let me = self.core.session().map(|session| session.name.clone().filter(|name| !name.trim().is_empty()).unwrap_or(session.username)).unwrap_or_default();
        let before = self.state().chat.messages.iter().find(|m| m.id == message_id).map(|m| m.reactions.clone());
        let Some(before) = before else { return Ok(()) };
        let put = |reactions: Vec<ReactionSummary>| {
            self.change(|state| {
                if let Some(message) = state.chat.messages.iter_mut().find(|m| m.id == message_id) {
                    message.reactions = reactions;
                }
            })
        };
        put(crate::chat::apply_reaction(&before, emoji, on, &me));
        let answer = self
            .core
            .call_ok("POST", &format!("/api/v1/call-sessions/{session}/messages/{message_id}/reactions"), Some(serde_json::json!({ "emoji": emoji, "on": on })))
            .await;
        if answer.is_err() {
            put(before);
        }
        answer
    }

    pub(crate) fn chat_event(&self, event: &ServerEvent) {
        if event.event != "call:message" {
            return;
        }
        let Ok(incoming) = serde_json::from_str::<Incoming>(&event.data) else { return };
        if incoming.session_id.is_empty() || self.chat_session().as_deref() != Some(incoming.session_id.as_str()) {
            return;
        }
        let core = self.core.clone();
        crate::rt::spawn(async move { core.voice().load_chat().await });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str, by: &str) -> CallMessage {
        CallMessage { id: id.into(), author_user_id: Some(by.into()), ..CallMessage::default() }
    }

    /// Roturas que atrapa: perder el chat del canal cuando la llamada no se
    /// guardó; ofrecer «Llamada» sin llamada; no caer a la que existe.
    #[test]
    fn the_tabs_follow_what_the_room_has() {
        use CallChatTab::{Call, Channel};
        assert_eq!(chat_tabs(true, true), [Call, Channel]);
        assert_eq!(chat_tabs(false, true), [Channel]);
        assert_eq!(chat_tabs(true, false), [Call]);
        assert_eq!(shown_tab(Call, false, true), Some(Channel));
        assert_eq!(shown_tab(Channel, true, false), Some(Call));
        assert_eq!(shown_tab(Channel, false, false), None);
        let mut state = crate::voice::VoiceState::default();
        assert!(!has_chat(&state));
        state.space_id = Some("a".into());
        assert!(has_chat(&state), "sin llamada guardada el chat del canal sigue");
        state.space_id = None;
        state.meet_space_id = Some("a".into());
        assert_eq!(chat_space(&state).as_deref(), Some("a"));
    }

    /// Qué cuenta como no leído. Roturas que atrapa: contar el historial al
    /// entrar; contar lo tuyo; contar de nuevo lo que ya se tenía; contar con
    /// el panel abierto.
    #[test]
    fn only_new_messages_from_others_while_closed_are_unread() {
        let mut chat = CallChat::default();
        chat.replace(vec![message("a", "u2")], "u1");
        assert_eq!(chat.unread, 0, "el historial no cuenta");
        chat.replace(vec![message("a", "u2"), message("b", "u1"), message("c", "u2")], "u1");
        assert_eq!(chat.unread, 1, "lo tuyo y lo ya sabido no");
        chat.open = true;
        chat.replace(vec![message("a", "u2"), message("b", "u1"), message("c", "u2"), message("d", "u2")], "u1");
        assert_eq!(chat.unread, 1, "con el panel abierto no se cuenta");
    }
}
