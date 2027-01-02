//! Private groups: a direct conversation of more than two people.
//!
//! To everything that reads and writes messages a group is a
//! [`Conversation::Direct`], on the same routes. Here is only what a pair does
//! not have: who is in it, the lines cac leaves, and no longer being in it.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::asked::Asked;
use crate::comms::{people_matching, Comms, Conversation};
use crate::comms_wire::{DmReadEvent, DmSummary, Person};
use crate::error::ApiError;
use crate::stream::ServerEvent;
use crate::task::Question;
use crate::texts::{text, text_count, text_with, Locale};
use crate::voice::join_names;

/// `DmSummary::kind` of a group. Empty in a pair.
pub const GROUP_KIND: &str = "group";

/// The `max` of `domain.CreateDMGroupRequest`.
pub const GROUP_NAME_MAX_CHARS: u32 = 80;
pub const GROUP_PEOPLE_MAX: u32 = 100;

/// A conversation nobody has. Its members route answers `not-found` in a
/// server that knows the groups, and a 404 without a code in one before them.
const PROBE_PATH: &str = "/api/v1/dm/00000000-0000-0000-0000-000000000000/members";

// ── What the server sends ───────────────────────────────────────────────

/// Somebody named in a [`GroupEvent`], as they were called then.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct GroupPerson {
    pub id: String,
    pub name: String,
}

/// What a system line of a group says. Mirrors `domain.DMGroupEvent`; who did
/// it is the author of the line. `action` stays a string: a newer server may
/// send one this version does not know.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct GroupEvent {
    pub action: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub people: Vec<GroupPerson>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub previous_name: String,
}

/// Mirrors `domain.DMGroupMember`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct GroupMember {
    pub user_id: String,
    pub username: String,
    pub name: String,
    pub added_by_id: String,
    pub joined_at: String,
    pub owner: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_read_at: Option<String>,
}

/// Mirrors `domain.DMGroupInfo`. The members, the oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase", default)]
pub struct GroupInfo {
    pub conversation_id: String,
    pub org_id: String,
    pub kind: String,
    pub name: String,
    pub created_at: String,
    #[serde(deserialize_with = "crate::omitted::or_empty")]
    pub members: Vec<GroupMember>,
}

// ── What is painted ─────────────────────────────────────────────────────

/// The group that was in front until whoever looks stopped being in it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct ClosedGroup {
    pub org_id: String,
    pub conversation_id: String,
    pub name: String,
    /// They left from here: nothing to tell them.
    pub left: bool,
}

impl ClosedGroup {
    pub fn phrase(&self, locale: Locale) -> Option<String> {
        (!self.left).then(|| text(locale, "chat:groupClosed"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct GroupMemberRow {
    pub user_id: String,
    pub username: String,
    /// «Tú» for whoever looks.
    pub name: String,
    pub me: bool,
    pub owner: bool,
    /// Whoever looks may take them out.
    pub can_remove: bool,
}

/// The people of a group, ready to paint.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct GroupSheet {
    pub conversation_id: String,
    pub name: String,
    /// «3 miembros».
    pub count_label: String,
    /// Whoever looks owns it.
    pub owned: bool,
    pub members: Vec<GroupMemberRow>,
}

fn shown<'a>(name: &'a str, username: &'a str) -> &'a str {
    if name.trim().is_empty() { username } else { name }
}

pub fn group_sheet(group: &GroupInfo, me: Option<&str>, locale: Locale) -> GroupSheet {
    let owned = group.members.iter().any(|member| member.owner && Some(member.user_id.as_str()) == me);
    let row = |member: &GroupMember| {
        let mine = Some(member.user_id.as_str()) == me;
        GroupMemberRow {
            user_id: member.user_id.clone(),
            username: member.username.clone(),
            name: if mine { text(locale, "chat:you") } else { shown(&member.name, &member.username).to_string() },
            me: mine,
            owner: member.owner,
            can_remove: owned && !mine,
        }
    };
    GroupSheet {
        conversation_id: group.conversation_id.clone(),
        name: group.name.clone(),
        count_label: text_count(locale, "common:count.members", group.members.len() as i64),
        owned,
        members: group.members.iter().map(row).collect(),
    }
}

/// What a system line of a group says to `me`. Something this version does not
/// know is told as a change, without saying which.
pub fn group_event_text(event: &GroupEvent, author_id: &str, author_name: &str, me: Option<&str>, locale: Locale) -> String {
    let mine = me == Some(author_id);
    let unknown = text(locale, "chat:unknownAuthor");
    let named = |name: &str| if name.trim().is_empty() { unknown.clone() } else { name.to_string() };
    let who = named(author_name);
    let to_me = event.people.iter().any(|person| me == Some(person.id.as_str()));
    let people = {
        let mut names: Vec<String> = event.people.iter().filter(|person| me != Some(person.id.as_str())).map(|person| named(&person.name)).collect();
        if to_me {
            names.push(text(locale, "chat:groupAndYou"));
        }
        join_names(&names, locale)
    };
    let only_me = to_me && event.people.len() == 1;
    let key = match event.action.as_str() {
        "created" if !event.name.is_empty() => "groupCreated",
        "renamed" if !event.name.is_empty() => "groupRenamed",
        "left" => "groupLeft",
        "added" if only_me => "groupAddedYou",
        "added" if !people.is_empty() => "groupAdded",
        "removed" if only_me => "groupRemovedYou",
        "removed" if !people.is_empty() => "groupRemoved",
        _ => "groupChanged",
    };
    let by = if mine && !key.ends_with("You") { "ByYou" } else { "" };
    text_with(locale, &format!("chat:{key}{by}"), &[("who", &who), ("people", &people), ("name", &event.name)])
}

// ── What is kept ────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GroupEventPlace {
    conversation_id: String,
}

#[derive(Default)]
pub(crate) struct GroupData {
    /// The server knows the groups.
    pub(crate) known: bool,
    pub(crate) details: HashMap<String, GroupInfo>,
    pub(crate) closed: Option<ClosedGroup>,
    /// Being left right now: finding out that one is out is then no surprise.
    leaving: HashSet<String>,
}

fn refusal(code: &str, message: &str) -> ApiError {
    ApiError::Server { status: 0, code: code.into(), message: message.into() }
}

fn code_of(error: &ApiError) -> &str {
    match error {
        ApiError::Server { code, .. } => code,
        _ => "",
    }
}

/// The server's way of saying «you are not in it». By its code: a 404 of
/// something in between has none.
pub(crate) fn is_not_there(error: &ApiError) -> bool {
    matches!(error, ApiError::Server { status: 404, .. }) && code_of(error) == "not-found"
}

/// The server answers `not-colleagues` with the phrase of a pair.
fn about_a_group(error: ApiError) -> ApiError {
    match error {
        ApiError::Server { status, code, message } if code == "not-colleagues" => ApiError::Server { status, code: "group-not-colleagues".into(), message },
        other => other,
    }
}

fn group_name(written: &str) -> Result<String, ApiError> {
    let name = written.trim();
    if name.is_empty() {
        return Err(refusal("group-needs-a-name", "A group needs a name"));
    }
    if name.chars().count() > GROUP_NAME_MAX_CHARS as usize {
        return Err(refusal("group-name-too-long", "The name is longer than the server accepts"));
    }
    Ok(name.to_string())
}

fn some_people(user_ids: &[String]) -> Result<(), ApiError> {
    if user_ids.is_empty() {
        return Err(refusal("group-needs-people", "A group needs at least one other person"));
    }
    if user_ids.len() > GROUP_PEOPLE_MAX as usize {
        return Err(refusal("group-too-many-people", "Too many people at once"));
    }
    Ok(())
}

fn group_path(conversation_id: &str) -> String {
    format!("/api/v1/dm/{conversation_id}")
}

impl Comms {
    /// Asks once whether the server knows the groups; again on the next load
    /// while it does not, in case it was updated.
    pub(crate) async fn learn_groups(&self) {
        if self.data().groups.known {
            return;
        }
        let answer = self.core.get::<serde::de::IgnoredAny>(PROBE_PATH).await;
        if answer.as_ref().is_err_and(is_not_there) {
            self.data().groups.known = true;
            self.publish();
        }
    }

    /// Whether that conversation is a group of whoever looks.
    pub(crate) fn is_group(&self, conversation_id: &str) -> bool {
        self.core.counters().groups().iter().any(|group| group.conversation_id == conversation_id)
    }

    /// A group that answered «not found» to what was asked at `asked`. `false`
    /// if it is not one of whoever looks, or it spoke of another stay.
    pub(crate) fn close_group(&self, conversation_id: &str, asked: Asked) -> bool {
        let theirs = self.is_group(conversation_id) && self.core.counters().same_stay(conversation_id, asked);
        if theirs {
            self.let_go_of_group(conversation_id);
        }
        theirs
    }

    /// Whoever looks is not in that group any more: nothing of it stays here.
    /// If it was in front, nothing is until they choose.
    ///
    /// The only way out of a group. Whatever starts to keep something of a
    /// conversation drops it from here.
    fn let_go_of_group(&self, conversation_id: &str) {
        let here = Conversation::Direct { conversation_id: conversation_id.to_string() };
        let name = self.group_name_of(conversation_id);
        let places = {
            let mut data = self.data();
            // First of all it is noted as gone: the rest refuses what comes
            // late. And its people go before the screen hears of it, which
            // looks at them to know whether one is still in.
            self.core.counters().note_left(conversation_id);
            data.groups.details.remove(conversation_id);
            let org_id = data.places.iter().find(|(_, place)| **place == here).map(|(org_id, _)| org_id.clone());
            org_id.and_then(|org_id| {
                data.places.remove(&org_id);
                let left = data.groups.leaving.contains(conversation_id);
                data.groups.closed = Some(ClosedGroup { name, org_id, conversation_id: conversation_id.to_string(), left });
                serde_json::to_string(&data.places).ok()
            })
        };
        self.store_places(places);
        self.core.counters().let_go_of_group(conversation_id);
        self.core.chat().let_go_of_group(&here);
        self.core.notices().let_go_of_group(&here);
        self.core.inbox().let_go_of_group(conversation_id);
    }

    /// Added again with the phrase on screen: the group is in front again. Not
    /// if they left from here, which was choosing not to have it there.
    pub(crate) fn back_in_closed_group(&self) {
        let closed = self.data().groups.closed.clone().filter(|closed| !closed.left);
        if let Some(closed) = closed.filter(|closed| self.is_group(&closed.conversation_id)) {
            self.remember(&closed.org_id, Conversation::Direct { conversation_id: closed.conversation_id });
        }
    }

    /// A list without a group one was in: either one was taken out, and it is
    /// closed, or the list was asked for before the group existed, and its row
    /// stays.
    pub(crate) async fn with_missing_groups(&self, mut rows: Vec<DmSummary>) -> Vec<DmSummary> {
        for held in self.core.counters().groups().into_iter().rev() {
            let id = held.conversation_id.clone();
            if !rows.iter().any(|direct| direct.conversation_id == id) && self.still_in_group(&id).await {
                rows.insert(0, held);
            }
        }
        // What was being written in a group one was taken out of with the app
        // closed comes back from the disk, and no list ever had the group.
        for conversation in self.core.chat().drafted() {
            let Conversation::Direct { conversation_id } = conversation else { continue };
            if !rows.iter().any(|direct| direct.conversation_id == conversation_id) {
                let _ = self.load_group(&conversation_id).await;
            }
        }
        rows
    }

    /// Asks the server whether whoever looks is still in that group, and closes
    /// it if not. Without an answer, they are.
    pub(crate) async fn still_in_group(&self, conversation_id: &str) -> bool {
        let _ = self.load_group(conversation_id).await;
        self.is_group(conversation_id)
    }

    /// Keeps who is in a group, as answered to what was asked at `asked`.
    /// `false` if one left it since.
    fn group_arrived(&self, group: GroupInfo, asked: Asked) -> bool {
        {
            let mut data = self.data();
            // With the lock held: what lets go of it then comes after.
            if !self.core.counters().holds(&group.conversation_id, asked) {
                return false;
            }
            data.groups.details.insert(group.conversation_id.clone(), group);
        }
        self.publish();
        true
    }

    /// On the routes of a group, and only there, «not found» is the group.
    fn group_refused(&self, conversation_id: &str, error: ApiError, asked: Asked) -> ApiError {
        if !is_not_there(&error) {
            return about_a_group(error);
        }
        if self.core.counters().same_stay(conversation_id, asked) {
            self.let_go_of_group(conversation_id);
        }
        // Back in since: it is not true of now.
        if self.is_group(conversation_id) { error } else { not_in_group() }
    }

    /// What changed a group answers with it. The list has its name and how many
    /// they are, and the thread the line that says so.
    async fn group_changed(&self, conversation_id: &str, answer: Result<GroupInfo, ApiError>, asked: Asked) -> Result<(), ApiError> {
        match answer {
            Ok(group) => {
                if !self.group_arrived(group, asked) && !self.is_group(conversation_id) {
                    return Err(not_in_group());
                }
                self.core.counters().reload_directs().await;
                self.core.chat().reread(&Conversation::Direct { conversation_id: conversation_id.to_string() }).await;
                Ok(())
            }
            Err(error) => {
                let error = self.group_refused(conversation_id, error, asked);
                // What was on screen is not what there is.
                if matches!(code_of(&error), "member-not-found" | "not-the-group-owner") {
                    let _ = self.load_group(conversation_id).await;
                }
                Err(error)
            }
        }
    }

    /// Creates a group in the current organization and puts it in front.
    pub async fn create_group(&self, name: &str, user_ids: Vec<String>) -> Result<String, ApiError> {
        let Some(org_id) = self.core.orgs().state().current_org_id else {
            return Err(ApiError::Server { status: 400, code: "no-organization".into(), message: "No organization is open".into() });
        };
        let id = self.created_group(&org_id, name, user_ids).await?;
        self.remember(&org_id, Conversation::Direct { conversation_id: id.clone() });
        Ok(id)
    }

    /// The same in the organization the people were picked from, leaving in
    /// front what there was: for whoever may have gone on to something else
    /// meanwhile.
    pub async fn make_group(&self, org_id: &str, name: &str, user_ids: Vec<String>) -> Result<String, ApiError> {
        self.created_group(org_id, name, user_ids).await
    }

    async fn created_group(&self, org_id: &str, name: &str, user_ids: Vec<String>) -> Result<String, ApiError> {
        let name = group_name(name)?;
        some_people(&user_ids)?;
        let body = serde_json::json!({ "orgId": org_id, "name": name, "userIds": user_ids });
        let asked = self.core.asked();
        let group: GroupInfo = self.core.call("POST", "/api/v1/dm/groups", Some(body)).await.map_err(about_a_group)?;
        let id = group.conversation_id.clone();
        if !self.group_arrived(group, asked) {
            return Err(not_in_group());
        }
        // The list first: without its row there is nothing to mark.
        self.core.counters().reload_directs().await;
        self.core.counters().vouch(&Conversation::Direct { conversation_id: id.clone() }, asked)?;
        Ok(id)
    }

    /// Reads who is in a group, for [`Self::group_sheet`].
    pub async fn load_group(&self, conversation_id: &str) -> Result<(), ApiError> {
        loop {
            let asked = self.core.asked();
            let answer = self.core.get::<GroupInfo>(&format!("{}/members", group_path(conversation_id))).await;
            let counters = self.core.counters();
            let speaks_of_now = match &answer {
                Ok(_) => counters.holds(conversation_id, asked),
                Err(error) => !is_not_there(error) || counters.same_stay(conversation_id, asked),
            };
            // One is back in since: this is about another stay. Asked again, the
            // stamp is of this one, so it ends.
            if !speaks_of_now && self.is_group(conversation_id) && !counters.is_out(conversation_id) {
                continue;
            }
            return match answer {
                Ok(group) => self.group_arrived(group, asked).then_some(()).ok_or_else(not_in_group),
                Err(error) => Err(self.group_refused(conversation_id, error, asked)),
            };
        }
    }

    /// The people of a group, from the last time they were read.
    pub fn group_sheet(&self, conversation_id: &str, locale: Locale) -> Option<GroupSheet> {
        let me = self.core.session().map(|session| session.id);
        self.data().groups.details.get(conversation_id).map(|group| group_sheet(group, me.as_deref(), locale))
    }

    /// Who can be added to a group: the people already brought
    /// (`load_people`) who are not in it.
    pub fn group_candidates(&self, conversation_id: &str, query: &str) -> Vec<Person> {
        let inside: HashSet<String> = self.data().groups.details.get(conversation_id).into_iter().flat_map(|group| &group.members).map(|member| member.user_id.clone()).collect();
        let outside: Vec<Person> = self.people("").into_iter().filter(|person| !inside.contains(&person.id)).collect();
        people_matching(&outside, None, query)
    }

    /// Any member may.
    pub async fn rename_group(&self, conversation_id: &str, name: &str) -> Result<(), ApiError> {
        let name = group_name(name)?;
        let asked = self.core.asked();
        let answer = self.core.call("PATCH", &group_path(conversation_id), Some(serde_json::json!({ "name": name }))).await;
        self.group_changed(conversation_id, answer, asked).await
    }

    /// Any member may. They read nothing written before they came in.
    pub async fn add_to_group(&self, conversation_id: &str, user_ids: Vec<String>) -> Result<(), ApiError> {
        some_people(&user_ids)?;
        let asked = self.core.asked();
        let answer = self.core.call("POST", &format!("{}/members", group_path(conversation_id)), Some(serde_json::json!({ "userIds": user_ids }))).await;
        self.group_changed(conversation_id, answer, asked).await
    }

    /// Only the owner may (`GroupMemberRow::can_remove`). Ask first:
    /// [`Self::remove_from_group_question`].
    pub async fn remove_from_group(&self, conversation_id: &str, user_id: &str) -> Result<(), ApiError> {
        // The server takes one's own id as leaving, and answers without a group.
        if self.core.session().is_some_and(|session| session.id == user_id) {
            return self.leave_group(conversation_id).await;
        }
        let asked = self.core.asked();
        let answer = self.core.call("DELETE", &format!("{}/members/{user_id}", group_path(conversation_id)), None).await;
        self.group_changed(conversation_id, answer, asked).await
    }

    /// Ask first: [`Self::leave_group_question`].
    pub async fn leave_group(&self, conversation_id: &str) -> Result<(), ApiError> {
        let asked = self.core.asked();
        self.data().groups.leaving.insert(conversation_id.to_string());
        let answer = self.core.call_ok("POST", &format!("{}/leave", group_path(conversation_id)), Some(serde_json::json!({}))).await;
        let result = match answer {
            // Already out is what was asked for.
            Err(error) if !is_not_there(&error) => Err(about_a_group(error)),
            _ if self.core.counters().same_stay(conversation_id, asked) => {
                self.let_go_of_group(conversation_id);
                Ok(())
            }
            _ => {
                // Back in since: only the server knows which stay it ended.
                if self.is_group(conversation_id) {
                    let _ = self.load_group(conversation_id).await;
                }
                Ok(())
            }
        };
        self.data().groups.leaving.remove(conversation_id);
        result
    }

    pub fn leave_group_question(&self, conversation_id: &str, locale: Locale) -> Question {
        let sheet = self.group_sheet(conversation_id, locale);
        let name = self.group_name_of(conversation_id);
        let hands_over = sheet.is_some_and(|sheet| sheet.owned && sheet.members.len() > 1);
        Question {
            title: text_with(locale, "chat:groupLeaveTitle", &[("name", &name)]),
            body: text(locale, "chat:groupLeaveBody"),
            warning: hands_over.then(|| text(locale, "chat:groupLeaveOwner")),
            confirm: text(locale, "chat:groupLeave"),
            cancel: text(locale, "chat:cancel"),
        }
    }

    pub fn remove_from_group_question(&self, conversation_id: &str, user_id: &str, locale: Locale) -> Question {
        let member = self.group_sheet(conversation_id, locale).and_then(|sheet| sheet.members.into_iter().find(|member| member.user_id == user_id));
        let who = member.map_or_else(|| text(locale, "chat:unknownAuthor"), |member| member.name);
        Question {
            title: text_with(locale, "chat:groupRemoveTitle", &[("who", &who), ("name", &self.group_name_of(conversation_id))]),
            body: text(locale, "chat:groupRemoveBody"),
            warning: None,
            confirm: text(locale, "chat:groupRemove"),
            cancel: text(locale, "chat:cancel"),
        }
    }

    fn group_name_of(&self, conversation_id: &str) -> String {
        self.core.counters().groups().iter().find(|group| group.conversation_id == conversation_id).map(|group| group.shown_name().to_string()).unwrap_or_default()
    }

    /// The list is `counters`' and the messages `chat`'s: here, who is in.
    pub(crate) fn group_event(&self, event: &ServerEvent) {
        match event.event.as_str() {
            "dm-group:read" => {
                let Ok(said) = serde_json::from_str::<DmReadEvent>(&event.data) else { return };
                if let Some(member) = self.data().groups.details.get_mut(&said.conversation_id).and_then(|group| group.members.iter_mut().find(|member| member.user_id == said.user_id)) {
                    member.last_read_at = Some(said.at);
                }
                self.publish();
            }
            "dm-group:removed" => {
                let Ok(said) = serde_json::from_str::<GroupEventPlace>(&event.data) else { return };
                self.let_go_of_group(&said.conversation_id);
            }
            "dm-group:changed" => {
                let Ok(said) = serde_json::from_str::<GroupEventPlace>(&event.data) else { return };
                if self.data().groups.details.contains_key(&said.conversation_id) {
                    let comms = self.core.comms();
                    crate::rt::spawn(async move { comms.load_group(&said.conversation_id).await });
                }
            }
            _ => {}
        }
    }
}

/// What was uploaded before one joined answers 404, the same as what is gone.
pub(crate) fn file_refused(comms: &Comms, path: &str, error: ApiError) -> ApiError {
    let group = path.strip_prefix("/api/v1/dm/").and_then(|rest| rest.split('/').next()).is_some_and(|id| comms.is_group(id) || comms.core.counters().is_out(id));
    if group && matches!(error, ApiError::Server { status: 404, .. }) {
        return ApiError::Server { status: 404, code: "attachment-unavailable".into(), message: "That file is not available".into() };
    }
    error
}

pub(crate) fn not_in_group() -> ApiError {
    refusal("not-in-group", "You are not in this group any more")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(action: &str, people: &[(&str, &str)], name: &str) -> GroupEvent {
        let people = people.iter().map(|(id, name)| GroupPerson { id: id.to_string(), name: name.to_string() }).collect();
        GroupEvent { action: action.into(), people, name: name.into(), previous_name: String::new() }
    }

    /// Breakages it catches: «you» told in the third person, as author or as
    /// one of the people; a list without its «and»; an action of a newer
    /// server painted raw or as nothing.
    #[test]
    fn a_system_line_is_told_to_whoever_reads_it() {
        let say = |event: &GroupEvent, author: &str, locale| {
            let name = if author == "u1" { "Ana" } else { "Luis" };
            group_event_text(event, author, name, Some("u1"), locale)
        };
        let es = |event: &GroupEvent, author: &str| say(event, author, Locale::Es);
        let en = |event: &GroupEvent, author: &str| say(event, author, Locale::En);

        let created = event("created", &[("u1", "Ana")], "Plan");
        assert_eq!((es(&created, "u1"), es(&created, "u2")), ("Tú creaste el grupo «Plan»".into(), "Luis creó el grupo «Plan»".into()));
        assert_eq!((en(&created, "u1"), en(&created, "u2")), ("You created the group “Plan”".into(), "Luis created the group “Plan”".into()));

        let two = event("added", &[("u3", "Bea"), ("u4", "Eva")], "");
        assert_eq!((es(&two, "u1"), en(&two, "u2")), ("Tú agregaste a Bea y Eva".into(), "Luis added Bea and Eva".into()));
        let with_me = event("added", &[("u1", "Ana"), ("u3", "Bea")], "");
        assert_eq!((es(&with_me, "u2"), en(&with_me, "u2")), ("Luis agregó a Bea y a ti".into(), "Luis added Bea and you".into()));
        let me = event("added", &[("u1", "Ana")], "");
        assert_eq!((es(&me, "u2"), en(&me, "u2")), ("Luis te agregó".into(), "Luis added you".into()));

        let out = event("removed", &[("u3", "Bea")], "");
        assert_eq!((es(&out, "u1"), es(&out, "u2"), en(&out, "u2")), ("Tú quitaste a Bea".into(), "Luis quitó a Bea".into(), "Luis removed Bea".into()));
        assert_eq!(es(&event("removed", &[("u1", "Ana")], ""), "u2"), "Luis te quitó");
        let left = event("left", &[], "");
        assert_eq!((es(&left, "u1"), es(&left, "u2"), en(&left, "u2")), ("Tú saliste del grupo".into(), "Luis salió del grupo".into(), "Luis left the group".into()));
        let renamed = event("renamed", &[], "Viaje");
        assert_eq!((es(&renamed, "u1"), es(&renamed, "u2")), ("Tú le pusiste «Viaje» al grupo".into(), "Luis le puso «Viaje» al grupo".into()));
        assert_eq!(en(&renamed, "u1"), "You renamed the group to “Viaje”");

        let unknown = event("archived", &[], "");
        assert_eq!((es(&unknown, "u1"), es(&unknown, "u2")), ("Tú cambiaste algo del grupo".into(), "Luis cambió algo del grupo".into()));
        assert_eq!(es(&GroupEvent::default(), "u2"), "Luis cambió algo del grupo");
        assert_eq!(group_event_text(&left, "u9", "", Some("u1"), Locale::Es), "desconocido salió del grupo");
    }

    /// Breakages it catches: offering to remove to somebody who does not own
    /// the group, or to remove oneself.
    #[test]
    fn only_the_owner_is_offered_to_remove_the_others() {
        let member = |id: &str, name: &str, owner| GroupMember { user_id: id.into(), username: format!("{id}-user"), name: name.into(), owner, ..GroupMember::default() };
        let group = GroupInfo { conversation_id: "g1".into(), name: "Plan".into(), members: vec![member("u1", "Ana", true), member("u2", "Luis", false), member("u3", "", false)], ..GroupInfo::default() };
        let seen = |me: &str| {
            let sheet = group_sheet(&group, Some(me), Locale::Es);
            (sheet.owned, sheet.members.into_iter().map(|row| (row.name, row.can_remove)).collect::<Vec<_>>())
        };
        assert_eq!(seen("u1"), (true, vec![("Tú".into(), false), ("Luis".into(), true), ("u3-user".into(), true)]));
        assert_eq!(seen("u2"), (false, vec![("Ana".into(), false), ("Tú".into(), false), ("u3-user".into(), false)]));
        assert_eq!(group_sheet(&group, None, Locale::Es).count_label, "3 miembros");
    }

    /// Breakages it catches: a limit that is not the server's, which answers
    /// with the text of its validator; one counted in bytes.
    #[test]
    fn what_the_server_would_refuse_is_said_before_asking() {
        let code = |result: Result<String, ApiError>| result.map_err(|error| code_of(&error).to_string());
        assert_eq!(code(group_name("  Plan ")), Ok("Plan".into()));
        assert_eq!(code(group_name("   ")), Err("group-needs-a-name".into()));
        assert_eq!(code(group_name(&"ñ".repeat(80))), Ok("ñ".repeat(80)));
        assert_eq!(code(group_name(&"ñ".repeat(81))), Err("group-name-too-long".into()));
        let people = |count: usize| some_people(&vec!["u".to_string(); count]).map_err(|error| code_of(&error).to_string());
        assert_eq!((people(0), people(1), people(100), people(101)), (Err("group-needs-people".into()), Ok(()), Ok(()), Err("group-too-many-people".into())));
    }

    /// Every refusal of a group has its own phrase in both languages.
    #[test]
    fn every_refusal_has_a_phrase() {
        for code in [
            "not-a-group", "group-needs-people", "group-needs-a-name", "group-name-too-long", "group-too-many-people", "group-not-colleagues",
            "not-the-group-owner", "member-not-found", "group-in-person", "not-in-group", "attachment-unavailable", "not-a-user-message", "reply-elsewhere", "not-found",
        ] {
            let phrase = |locale| crate::texts::error_phrase(locale, &refusal(code, "raw"), None);
            // A phrase missing in Spanish comes out in English.
            assert!(phrase(Locale::Es) != phrase(Locale::En), "{code}: {}", phrase(Locale::Es));
        }
    }
}
