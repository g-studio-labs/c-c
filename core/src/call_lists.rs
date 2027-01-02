//! The lists around the calls: what was recorded in a channel, the calls with
//! guests opened from it, and the meetings of the organization.
//!
//! Came from `recordings.store.ts`, `calls.store.ts` and `meetings.store.ts`.
//! The requests are the ones the native app already makes (`ChannelTabs`,
//! `Orgs`); what is here is keeping what they answered, for a screen that only
//! reads. What is not being looked at is not kept: an event touches a list only
//! if it had been asked for.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::channel_tabs::{CallInvite, Recording};
use crate::error::ApiError;
use crate::org_meetings::{Meeting, MeetingDraft, MeetingOccurrence};
use crate::stream::ServerEvent;
use crate::Core;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct CallListsState {
    /// By channel: whether it has Recordings. Missing is not known yet.
    pub can_record: HashMap<String, bool>,
    /// By channel: what was recorded.
    pub recordings: HashMap<String, Vec<Recording>>,
    /// The channels whose recordings are on their way.
    pub loading_recordings: Vec<String>,
    /// By channel: its open calls with guests.
    pub invites: HashMap<String, Vec<CallInvite>>,
    /// The organization the meetings and the agenda are of.
    pub meetings_org: Option<String>,
    pub meetings: Vec<Meeting>,
    pub loading_meetings: bool,
    pub agenda: Vec<MeetingOccurrence>,
}

/// `call:status` (`domain.CallStatus`), with the recording as it came: what it
/// does not say stays as it was.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Status {
    space_id: String,
    recording: Option<serde_json::Map<String, Value>>,
}

/// A recording with what the event says on top.
fn with_news(known: Option<&Recording>, news: &serde_json::Map<String, Value>) -> Option<Recording> {
    let mut whole = match known.map(serde_json::to_value) {
        Some(Ok(Value::Object(known))) => known,
        _ => serde_json::Map::new(),
    };
    whole.extend(news.clone());
    serde_json::from_value(Value::Object(whole)).ok()
}

pub struct CallLists {
    core: Core,
}

impl Core {
    pub fn call_lists(&self) -> CallLists {
        CallLists { core: self.seated() }
    }
}

impl CallLists {
    pub fn state(&self) -> CallListsState {
        self.core.own().call_lists.lock().expect("call lists lock").clone()
    }

    fn change(&self, edit: impl FnOnce(&mut CallListsState)) {
        edit(&mut self.core.own().call_lists.lock().expect("call lists lock"));
        self.core.tell(|to| to.call_lists_changed(self.state()));
    }

    /// A reading of a list. Two can come back the other way round: only the
    /// last one asked for is kept.
    fn next_turn(&self, list: &str) -> u64 {
        let mut turns = self.core.own().call_list_turns.lock().expect("call list turns lock");
        let turn = turns.entry(list.to_string()).or_default();
        *turn += 1;
        *turn
    }

    fn is_turn(&self, list: &str, turn: u64) -> bool {
        self.core.own().call_list_turns.lock().expect("call list turns lock").get(list) == Some(&turn)
    }

    /// Whether this channel has Recordings. A failure hides them, like the
    /// server saying no: nobody asked for anything.
    pub async fn load_can_record(&self, space_id: &str) {
        let can = self.core.channel_tabs().recordings_enabled(space_id).await;
        self.change(|state| {
            state.can_record.insert(space_id.into(), can);
        });
    }

    pub async fn load_recordings(&self, space_id: &str) -> Result<(), ApiError> {
        let list = format!("recordings:{space_id}");
        let turn = self.next_turn(&list);
        self.change(|state| {
            if !state.loading_recordings.iter().any(|id| id == space_id) {
                state.loading_recordings.push(space_id.into());
            }
        });
        let found = self.core.channel_tabs().recordings(space_id).await;
        if !self.is_turn(&list, turn) {
            return found.map(|_| ());
        }
        self.change(|state| state.loading_recordings.retain(|id| id != space_id));
        let found = found?;
        self.change(|state| {
            state.recordings.insert(space_id.into(), found);
        });
        Ok(())
    }

    /// The row goes when the server says so, not before: it does not delete a
    /// recording whose files it could not remove, and hiding it would say it
    /// is gone.
    pub async fn delete_recording(&self, space_id: &str, recording_id: &str) -> Result<(), ApiError> {
        self.core.channel_tabs().delete_recording(recording_id).await?;
        self.change(|state| {
            if let Some(list) = state.recordings.get_mut(space_id) {
                list.retain(|recording| recording.id != recording_id);
            }
        });
        Ok(())
    }

    pub async fn load_invites(&self, org_id: &str, space_id: &str) -> Result<(), ApiError> {
        let list = format!("invites:{space_id}");
        let turn = self.next_turn(&list);
        let found = self.core.channel_tabs().call_invites(org_id, space_id).await?;
        if self.is_turn(&list, turn) {
            self.change(|state| {
                state.invites.insert(space_id.into(), found);
            });
        }
        Ok(())
    }

    pub async fn create_invite(&self, org_id: &str, space_id: &str, title: &str, ttl_hours: u32) -> Result<CallInvite, ApiError> {
        let invite = self.core.channel_tabs().create_call_invite(org_id, space_id, title, ttl_hours).await?;
        self.opened(space_id, &invite);
        Ok(invite)
    }

    /// A call with guests that was just opened goes first in its channel.
    pub(crate) fn opened(&self, space_id: &str, invite: &CallInvite) {
        self.change(|state| {
            let list = state.invites.entry(space_id.into()).or_default();
            list.retain(|open| open.id != invite.id);
            list.insert(0, invite.clone());
        });
    }

    pub async fn close_invite(&self, invite_id: &str) -> Result<(), ApiError> {
        self.core.channel_tabs().close_call_invite(invite_id).await?;
        self.change(|state| {
            for list in state.invites.values_mut() {
                list.retain(|invite| invite.id != invite_id);
            }
        });
        Ok(())
    }

    /// Looking at the meetings of another organization lets go of the ones of
    /// the one before.
    fn look_at(&self, org_id: &str) {
        if self.state().meetings_org.as_deref() == Some(org_id) {
            return;
        }
        self.change(|state| {
            state.meetings_org = Some(org_id.into());
            state.meetings = Vec::new();
            state.agenda = Vec::new();
        });
    }

    pub async fn load_meetings(&self, org_id: &str) -> Result<(), ApiError> {
        self.look_at(org_id);
        let turn = self.next_turn("meetings");
        self.change(|state| state.loading_meetings = true);
        let found = self.core.orgs().meetings(org_id).await;
        if !self.is_turn("meetings", turn) {
            return found.map(|_| ());
        }
        self.change(|state| state.loading_meetings = false);
        let found = found?;
        self.change(|state| state.meetings = found);
        Ok(())
    }

    pub async fn load_agenda(&self, org_id: &str, days: u32) -> Result<(), ApiError> {
        self.look_at(org_id);
        let turn = self.next_turn("agenda");
        let found = self.core.orgs().meeting_agenda(org_id, days).await?;
        if self.is_turn("agenda", turn) {
            self.change(|state| state.agenda = found);
        }
        Ok(())
    }

    // Every change of a meeting reads the list again: the next time it rings is
    // worked out by the server.

    pub async fn create_meeting(&self, org_id: &str, draft: &MeetingDraft) -> Result<(), ApiError> {
        self.core.orgs().create_meeting(org_id, draft).await?;
        self.load_meetings(org_id).await
    }

    pub async fn update_meeting(&self, org_id: &str, id: &str, draft: &MeetingDraft) -> Result<(), ApiError> {
        self.core.orgs().update_meeting(id, draft).await?;
        self.load_meetings(org_id).await
    }

    pub async fn pause_meeting(&self, org_id: &str, id: &str, paused: bool) -> Result<(), ApiError> {
        self.core.orgs().set_meeting_paused(id, paused).await?;
        self.load_meetings(org_id).await
    }

    pub async fn delete_meeting(&self, org_id: &str, id: &str) -> Result<(), ApiError> {
        self.core.orgs().delete_meeting(id).await?;
        self.load_meetings(org_id).await
    }

    pub async fn exclude_from_meeting(&self, org_id: &str, id: &str, user_ids: &[String]) -> Result<(), ApiError> {
        self.core.orgs().set_meeting_excluded(id, user_ids).await?;
        self.load_meetings(org_id).await
    }

    /// `call:status`: «processing…» turns into something to play on its own, in
    /// the channel it is listed in, which for a meeting is not its room.
    pub(crate) fn server_event(&self, event: &ServerEvent) {
        if event.event != "call:status" {
            return;
        }
        let Ok(Status { space_id, recording: Some(news) }) = serde_json::from_str::<Status>(&event.data) else { return };
        let Some(id) = news.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) else { return };
        if !self.state().recordings.contains_key(&space_id) {
            return;
        }
        self.change(|state| {
            let Some(list) = state.recordings.get_mut(&space_id) else { return };
            let at = list.iter().position(|recording| recording.id == id);
            match (at, with_news(at.map(|at| &list[at]), &news)) {
                (Some(at), Some(whole)) => list[at] = whole,
                (None, Some(whole)) => list.insert(0, whole),
                _ => {}
            }
        });
    }
}
