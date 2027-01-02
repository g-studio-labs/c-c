//! Coming in to a meeting with a link and no account.
//!
//! The door (looking at the invitation, asking to come in, waiting) is the
//! page's: nobody is in a call yet. From the moment the server gives a pass,
//! the call is this one, with the same rules as anyone's. What a guest has not
//! got is a session: nothing of theirs carries a token, and the chat of the
//! call goes through the public door with the link and the pass.

use serde::Deserialize;

use crate::call_chat::CallMessage;
use crate::error::ApiError;
use crate::session::{unwrap_data, unwrap_list};
use crate::voice::{Voice, VoicePhase, VoiceState};

/// What the public door gives to whoever was let in
/// (`domain.GuestEntryResponse`), and what they chose before coming in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct GuestEntry {
    pub url: String,
    pub token: String,
    pub identity: String,
    pub pass: String,
    pub title: String,
    /// The signed link of the invitation.
    pub invite_token: String,
    /// Whether they come in with the microphone open, and the camera on.
    pub mic: bool,
    pub camera: bool,
}

/// How a guest proves who they are. Never in the state: it would be painted.
#[derive(Clone)]
pub(crate) struct GuestPass {
    pub(crate) identity: String,
    pub(crate) pass: String,
    token: String,
}

impl Voice {
    /// Comes in to a meeting as someone from outside.
    pub async fn join_as_guest(&self, entry: GuestEntry) {
        if self.state().phase != VoicePhase::Out {
            self.leave_room(VoiceState::outside).await;
        }
        if self.engine().is_none() {
            self.say_no_engine(None);
            return;
        }
        let turn = self.next_turn();
        let (can_chat, mic, camera) = (!entry.invite_token.is_empty(), entry.mic, entry.camera);
        self.data().guest = can_chat.then(|| GuestPass { identity: entry.identity, pass: entry.pass, token: entry.invite_token });
        self.change(|state| {
            *state = VoiceState { visitor: true, guest_chat: can_chat, title: Some(entry.title), self_muted: !mic, mic, ..state.entering() };
        });
        self.connect(entry.url, entry.token, turn, None).await;
        if !self.is_turn(turn) || self.state().phase != VoicePhase::In {
            return;
        }
        if camera {
            self.toggle_camera();
        }
        self.load_chat().await;
    }

    /// The pass of the guest in this call, if it is one's own call.
    pub(crate) fn guest_pass(&self) -> Option<GuestPass> {
        let data = self.data();
        data.guest.clone().filter(|_| data.state.guest_chat && data.state.phase != VoicePhase::Out)
    }

    pub(crate) async fn read_guest_chat(&self, guest: &GuestPass) -> Result<Vec<CallMessage>, ApiError> {
        let body = serde_json::json!({ "token": guest.token, "pass": guest.pass });
        unwrap_list(&self.core.request("POST", "/api/v1/public/calls/chat", Some(body.to_string()), false).await?)
    }

    pub(crate) async fn send_guest_chat(&self, guest: &GuestPass, text: &str) -> Result<(), ApiError> {
        let body = serde_json::json!({ "token": guest.token, "pass": guest.pass, "body": text });
        let reply = self.core.request("POST", "/api/v1/public/calls/chat/send", Some(body.to_string()), false).await?;
        if reply.status < 400 {
            return Ok(());
        }
        unwrap_data::<serde_json::Value>(&reply).map(|_| ())
    }

    /// A guest has no events: with the panel open, the chat is asked for every
    /// so often, and it stops on closing it or leaving.
    pub(crate) fn poll_guest_chat(&self) {
        let round = {
            let mut data = self.data();
            data.guest_round += 1;
            data.guest_round
        };
        let looking = move |voice: &Voice| voice.guest_pass().is_some() && voice.state().chat.open && voice.data().guest_round == round;
        if !looking(self) {
            return;
        }
        let voice = self.core.voice();
        let every = self.core.inner.config.guest_chat_every;
        crate::rt::spawn(async move {
            while looking(&voice) {
                voice.load_chat().await;
                crate::rt::sleep(every).await;
            }
        });
    }
}
