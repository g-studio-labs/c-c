//! Everything a screen can ask of the calls, as one list.
//!
//! The web and the Tauri app are screens over this same core, each reached
//! through its own bridge. Written once as data, an intention crosses both as
//! it is: neither bridge has a method per action, nor an opinion on what one
//! does. What it changes comes on its own, through [`Listener`]; the answer is
//! only what there is to answer.
//!
//! [`Listener`]: crate::Listener

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::call_guest::GuestEntry;
use crate::org_meetings::MeetingDraft;
use crate::stream::ServerEvent;
use crate::voice::{IncomingRing, ScreenSource};
use crate::{ApiError, Core};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(tag = "ask", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CallAsk {
    // Being in a room. What goes wrong here is said in the state: whoever
    // pressed may not be looking at the same screen any more.
    JoinChannel { space_id: String, org_id: Option<String>, space_name: Option<String> },
    JoinMeeting { invite_id: String },
    JoinAsGuest { entry: GuestEntry },
    Leave,
    OpenStage,
    CloseStage,
    ToggleMic,
    ToggleDeaf,
    ToggleCamera,
    ToggleShare,
    PickScreen { source: ScreenSource },
    CancelPick,
    SetNoiseSuppression { on: bool },
    ClearError,
    ClearMoved,

    // Calling someone.
    Ring { user_id: String, name: String },
    CancelRing,
    AcceptRing { ring: IncomingRing },
    DeclineRing { ring: IncomingRing },

    // Who is in the voice of each channel.
    WatchOccupancy { org_id: String },
    UnwatchOccupancy,

    // A call with guests.
    AdmitGuest { invite_id: String, guest_id: String },
    RejectGuest { invite_id: String, guest_id: String },
    RemoveGuest { identity: String },
    /// Answers the address for someone from outside.
    GuestLink,
    /// Answers a `MovedInvite`: the call moves to the meeting it opens.
    InviteFromCall { title: String, ttl_hours: u32 },

    // The chat of the call.
    OpenChat { open: bool },
    SendChat { body: String },
    WithdrawChat { message_id: String },
    ReactChat { message_id: String, emoji: String, on: bool },
    /// Answers the messages of a call, also of one that is over.
    Messages { session_id: String },

    // Recording the room one is in.
    StartRecording,
    StopRecording,
    ClearRecordingNote,

    // The lists of a channel.
    LoadCanRecord { space_id: String },
    LoadRecordings { space_id: String },
    DeleteRecording { space_id: String, recording_id: String },
    LoadInvites { org_id: String, space_id: String },
    /// Answers the `CallInvite`.
    CreateInvite { org_id: String, space_id: String, title: String, ttl_hours: u32 },
    CloseInvite { invite_id: String },

    // The meetings of the organization.
    LoadMeetings { org_id: String },
    LoadAgenda { org_id: String, days: u32 },
    CreateMeeting { org_id: String, draft: MeetingDraft },
    UpdateMeeting { org_id: String, id: String, draft: MeetingDraft },
    PauseMeeting { org_id: String, id: String, paused: bool },
    DeleteMeeting { org_id: String, id: String },
    ExcludeFromMeeting { org_id: String, id: String, user_ids: Vec<String> },
    DismissMeetingStart,

    /// See `Voice::screen_opened`.
    ScreenOpened,
    /// An event of the server, where the stream is not the core's.
    Heard { event: String, data: String },
    /// The stream came back after a cut, where it is not the core's.
    CaughtUp,
}

/// Why something asked was not done: the `code` a catalogue finds its phrase
/// by, and the phrase of the server for a code nobody knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct CallFailure {
    pub code: String,
    pub status: u16,
    pub message: String,
}

impl From<ApiError> for CallFailure {
    fn from(error: ApiError) -> Self {
        let message = error.to_string();
        let (code, status) = match error {
            ApiError::Network(_) => ("network-error".into(), 0),
            ApiError::SessionExpired => ("session-expired".into(), 401),
            ApiError::Server { code, status, .. } => (code, status),
            ApiError::Storage(_) => ("storage".into(), 0),
        };
        Self { code, status, message }
    }
}

fn answer(value: impl Serialize) -> Result<Value, CallFailure> {
    serde_json::to_value(value).map_err(|error| CallFailure { code: "bad-answer".into(), status: 0, message: error.to_string() })
}

impl Core {
    pub async fn ask_call(&self, ask: CallAsk) -> Result<Value, CallFailure> {
        let me = &self.seated();
        let (voice, lists) = (me.voice(), me.call_lists());
        match ask {
            CallAsk::JoinChannel { space_id, org_id, space_name } => voice.join_channel(&space_id, org_id, space_name).await,
            CallAsk::JoinMeeting { invite_id } => voice.join_meeting(&invite_id).await,
            CallAsk::JoinAsGuest { entry } => voice.join_as_guest(entry).await,
            CallAsk::Leave => voice.leave().await,
            CallAsk::OpenStage => voice.open_stage(),
            CallAsk::CloseStage => voice.close_stage(),
            CallAsk::ToggleMic => voice.toggle_mic(),
            CallAsk::ToggleDeaf => voice.toggle_deaf(),
            CallAsk::ToggleCamera => voice.toggle_camera(),
            CallAsk::ToggleShare => voice.toggle_share(),
            CallAsk::PickScreen { source } => voice.pick_screen(source),
            CallAsk::CancelPick => voice.cancel_pick(),
            CallAsk::SetNoiseSuppression { on } => voice.set_noise_suppression(on),
            CallAsk::ClearError => voice.clear_error(),
            CallAsk::ClearMoved => voice.clear_moved(),

            CallAsk::Ring { user_id, name } => voice.ring(&user_id, &name).await,
            CallAsk::CancelRing => voice.cancel_ring().await,
            CallAsk::AcceptRing { ring } => voice.accept_ring(ring).await,
            CallAsk::DeclineRing { ring } => voice.decline_ring(ring).await,

            CallAsk::WatchOccupancy { org_id } => voice.watch_org(&org_id),
            CallAsk::UnwatchOccupancy => voice.stop_watching(),

            CallAsk::AdmitGuest { invite_id, guest_id } => voice.admit_guest(&invite_id, &guest_id).await?,
            CallAsk::RejectGuest { invite_id, guest_id } => voice.reject_guest(&invite_id, &guest_id).await?,
            CallAsk::RemoveGuest { identity } => voice.remove_guest(&identity).await?,
            CallAsk::GuestLink => return answer(voice.guest_link().await?),
            CallAsk::InviteFromCall { title, ttl_hours } => return answer(voice.invite_from_call(&title, ttl_hours).await?),

            CallAsk::OpenChat { open } => {
                voice.set_chat_open(open);
                if open {
                    voice.load_chat().await;
                }
            }
            CallAsk::SendChat { body } => voice.send_chat(&body).await?,
            CallAsk::WithdrawChat { message_id } => voice.withdraw_chat(&message_id).await?,
            CallAsk::ReactChat { message_id, emoji, on } => voice.react_chat(&message_id, &emoji, on).await?,
            CallAsk::Messages { session_id } => return answer(voice.messages_of(&session_id).await?),

            CallAsk::StartRecording => voice.start_recording().await?,
            CallAsk::StopRecording => voice.stop_recording().await?,
            CallAsk::ClearRecordingNote => voice.clear_recording_note(),

            CallAsk::LoadCanRecord { space_id } => lists.load_can_record(&space_id).await,
            CallAsk::LoadRecordings { space_id } => lists.load_recordings(&space_id).await?,
            CallAsk::DeleteRecording { space_id, recording_id } => lists.delete_recording(&space_id, &recording_id).await?,
            CallAsk::LoadInvites { org_id, space_id } => lists.load_invites(&org_id, &space_id).await?,
            CallAsk::CreateInvite { org_id, space_id, title, ttl_hours } => return answer(lists.create_invite(&org_id, &space_id, &title, ttl_hours).await?),
            CallAsk::CloseInvite { invite_id } => lists.close_invite(&invite_id).await?,

            CallAsk::LoadMeetings { org_id } => lists.load_meetings(&org_id).await?,
            CallAsk::LoadAgenda { org_id, days } => lists.load_agenda(&org_id, days).await?,
            CallAsk::CreateMeeting { org_id, draft } => lists.create_meeting(&org_id, &draft).await?,
            CallAsk::UpdateMeeting { org_id, id, draft } => lists.update_meeting(&org_id, &id, &draft).await?,
            CallAsk::PauseMeeting { org_id, id, paused } => lists.pause_meeting(&org_id, &id, paused).await?,
            CallAsk::DeleteMeeting { org_id, id } => lists.delete_meeting(&org_id, &id).await?,
            CallAsk::ExcludeFromMeeting { org_id, id, user_ids } => lists.exclude_from_meeting(&org_id, &id, &user_ids).await?,
            CallAsk::DismissMeetingStart => voice.dismiss_meeting_start(),

            CallAsk::ScreenOpened => voice.screen_opened(),
            CallAsk::Heard { event, data } => {
                let event = ServerEvent { event, data };
                voice.server_event(&event);
                lists.server_event(&event);
            }
            CallAsk::CaughtUp => {
                voice.load_lobby().await;
                voice.load_chat().await;
            }
        }
        Ok(Value::Null)
    }
}
