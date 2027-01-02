//! Calls: the core's voice room, driven by an engine the phone implements.
//!
//! The core decides which room, what a button does and what gets painted
//! (`core/src/voice.rs`). Audio and video are the platform's: it implements
//! `CallEngine` with LiveKit's own SDK and reports what happens in the room
//! through `call_engine_event`.

use std::sync::Arc;

use cac_core::{
    room_metadata_event, voice_error_phrase, voice_layout, voice_room_name, voice_status, CallInvite, Channel, IncomingRing, Locale, MeetingLobby, VoiceEngine, VoiceEvent, VoiceFuture, VoicePeer,
    VideoSource, VoiceLayout, VoiceState,
};

use crate::{CacCore, CacError, HostError};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum CallEngineError {
    /// `code` is a catalog tag (`voice-connect`), never a sentence.
    #[error("{code}")]
    Failed { code: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for CallEngineError {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        CallEngineError::Failed { code: "voice-failed".into() }
    }
}

/// The media of a call. One per app.
#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait CallEngine: Send + Sync {
    /// Connects **with the microphone closed** and returns your identity in
    /// the room. The core opens it with `set_mic` right after, unless the
    /// person muted while it was connecting: never open it here. Without a
    /// microphone it joins all the same and reports
    /// `VoiceEvent::MicUnavailable`.
    async fn join(&self, url: String, token: String) -> Result<String, CallEngineError>;
    /// Leaves the room and lets go of the microphone and the camera. Leaving
    /// none is fine.
    async fn leave(&self) -> Result<(), CallEngineError>;
    fn set_mic(&self, on: bool) -> Result<(), HostError>;
    fn set_deaf(&self, on: bool) -> Result<(), HostError>;
    /// The result comes back as `VoiceEvent::Video` or `VideoFailed`.
    fn set_camera(&self, on: bool) -> Result<(), HostError>;
}

/// The phone's engine as the core's. A callback that throws loses that call.
struct Engine(Arc<dyn CallEngine>);

impl VoiceEngine for Engine {
    fn join(&self, url: String, token: String, _noise_suppression: bool) -> VoiceFuture<Result<String, String>> {
        // Noise suppression is the SDK's default and the phone has no switch for it.
        let engine = self.0.clone();
        Box::pin(async move { engine.join(url, token).await.map_err(|CallEngineError::Failed { code }| code) })
    }
    fn leave(&self) -> VoiceFuture<()> {
        let engine = self.0.clone();
        Box::pin(async move {
            let _ = engine.leave().await;
        })
    }
    fn set_mic(&self, on: bool) {
        let _ = self.0.set_mic(on);
    }
    fn set_deaf(&self, on: bool) {
        let _ = self.0.set_deaf(on);
    }
    fn set_noise_suppression(&self, _on: bool) {}
    fn set_camera(&self, on: bool) {
        let _ = self.0.set_camera(on);
    }
}

/// Everything a call screen paints, read at once.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Call {
    pub state: VoiceState,
    pub layout: VoiceLayout,
    pub room_name: String,
    /// «connecting…», «3 in the call».
    pub status: String,
    /// What went wrong, already said.
    pub error: Option<String>,
    /// Why you are only listening, already said.
    pub listen_only: Option<String>,
    pub has_chat: bool,
    /// Who waits to be let into the meetings that are yours.
    pub lobbies: Vec<MeetingLobby>,
}

/// A channel's voice room.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CallRoom {
    pub channel: Channel,
    pub inside: Vec<VoicePeer>,
}

#[derive(uniffi::Record)]
pub struct Callee {
    pub id: String,
    pub name: String,
}

#[uniffi::export]
impl CacCore {
    /// Before any call. Without it, joining says this app has no calls.
    pub fn set_call_engine(&self, engine: Arc<dyn CallEngine>) {
        self.within(|core| core.set_voice_engine(Arc::new(Engine(engine))))
    }

    pub fn call(&self, locale: Locale) -> Call {
        self.within(|core| {
            let state = core.voice().state();
            let me = core.session().map(|session| session.id).unwrap_or_default();
            let phrase = |code: &str| voice_error_phrase(&cac_core::VoiceError { code: code.into(), message: String::new(), space_id: None }, locale);
            let mut layout = voice_layout(&state, locale);
            // The tile is named «You»; its initials come from the name of whoever is in.
            if let Some(session) = core.session() {
                let name = session.name.filter(|name| !name.is_empty()).unwrap_or(session.username);
                let (VoiceLayout::Grid { tiles } | VoiceLayout::Stage { strip: tiles, .. }) = &mut layout;
                for tile in tiles.iter_mut().filter(|tile| tile.me) {
                    tile.initials = cac_core::person_initials(&name);
                }
            }
            Call {
                layout,
                room_name: voice_room_name(&state, locale),
                status: voice_status(&state, locale),
                error: state.error.as_ref().map(|error| voice_error_phrase(error, locale)),
                listen_only: state.listen_only.as_deref().map(phrase),
                has_chat: cac_core::has_chat(&state),
                lobbies: cac_core::lobbies_for(&state, &me),
                state,
            }
        })
    }

    /// The voice rooms of the current organization and who is in each.
    pub fn call_rooms(&self) -> Vec<CallRoom> {
        self.within(|core| {
            let occupancy = core.voice().state().occupancy;
            core.comms()
                .state()
                .channels
                .into_iter()
                .map(|channel| CallRoom { inside: occupancy.get(&channel.space_id).cloned().unwrap_or_default(), channel })
                .collect()
        })
    }

    /// The meetings with guests that are still open in the current organization.
    pub async fn open_meetings(&self) -> Result<Vec<CallInvite>, CacError> {
        self.run(|core| async move {
            let org = core.orgs().state().current_org_id.unwrap_or_default();
            // Without a channel: the server takes the empty filter as «all».
            Ok(core.channel_tabs().call_invites(&org, "").await?)
        })
        .await
    }

    /// While the list of rooms is on screen.
    pub fn watch_call_rooms(&self, on: bool) {
        self.within(|core| if on { core.voice().start_watching() } else { core.voice().stop_watching() })
    }

    pub async fn join_channel_call(&self, space_id: String) {
        self.run(move |core| async move { core.voice().join_channel(&space_id, None, None).await }).await
    }

    pub async fn join_meeting_call(&self, invite_id: String) {
        self.run(move |core| async move { core.voice().join_meeting(&invite_id).await }).await
    }

    /// Who can be called into the room one is in: the organization, minus who is already there.
    pub async fn callees(&self) -> Vec<Callee> {
        self.run(|core| async move {
            core.comms().load_people().await;
            core.voice().invitable().into_iter().map(|person| Callee { name: person.name.filter(|name| !name.is_empty()).unwrap_or(person.username), id: person.id }).collect()
        })
        .await
    }

    /// Rings someone into the room; `Call.state.outgoing` says how it goes.
    pub async fn ring_colleague(&self, user_id: String, name: String) {
        self.run(move |core| async move { core.voice().ring(&user_id, &name).await }).await
    }

    pub async fn cancel_outgoing_ring(&self) {
        self.run(|core| async move { core.voice().cancel_ring().await }).await
    }

    pub async fn leave_call(&self) {
        self.run(|core| async move { core.voice().leave().await }).await
    }

    pub fn toggle_call_mic(&self) {
        self.within(|core| core.voice().toggle_mic())
    }

    pub fn toggle_call_deaf(&self) {
        self.within(|core| core.voice().toggle_deaf())
    }

    pub fn toggle_call_camera(&self) {
        self.within(|core| core.voice().toggle_camera())
    }

    /// The app is out of sight (another app, a locked phone): the camera turns
    /// off and `Call.state.camera_paused` says so. It stays off on the way back
    /// until the person turns it on.
    pub fn pause_call_camera(&self) {
        self.within(|core| core.voice().pause_camera())
    }

    /// The call screen is up (`true`) or put away. Putting it away does not hang up.
    pub fn show_call(&self, on: bool) {
        self.within(|core| if on { core.voice().open_stage() } else { core.voice().close_stage() })
    }

    pub fn focus_call_video(&self, identity: String, source: VideoSource) {
        self.within(|core| core.voice().toggle_focus(&identity, source))
    }

    pub fn clear_call_error(&self) {
        self.within(|core| core.voice().clear_error())
    }

    /// What the engine sees in the room.
    pub fn call_engine_event(&self, event: VoiceEvent) {
        self.within(|core| core.voice().engine_event(event))
    }

    /// The room's metadata, as LiveKit hands it over: it says if it is being recorded.
    pub fn call_room_metadata(&self, metadata: String) {
        self.within(|core| core.voice().engine_event(room_metadata_event(&metadata)))
    }

    /// Joins the room of `ring`, the one the button was painted for: another
    /// may have come in since.
    pub async fn accept_call_ring(&self, ring: IncomingRing) {
        self.run(move |core| async move { core.voice().accept_ring(ring).await }).await
    }

    pub async fn decline_call_ring(&self, ring: IncomingRing) {
        self.run(move |core| async move { core.voice().decline_ring(ring).await }).await
    }

    pub async fn admit_call_guest(&self, invite_id: String, guest_id: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.voice().admit_guest(&invite_id, &guest_id).await?) }).await
    }

    pub async fn reject_call_guest(&self, invite_id: String, guest_id: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.voice().reject_guest(&invite_id, &guest_id).await?) }).await
    }

    /// The chat panel is open (what arrives is seen) or closed (it is counted).
    pub fn show_call_chat(&self, on: bool) {
        self.within(|core| core.voice().set_chat_open(on))
    }

    pub async fn send_call_chat(&self, body: String) -> Result<(), CacError> {
        self.run(move |core| async move { Ok(core.voice().send_chat(&body).await?) }).await
    }
}
