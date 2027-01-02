//! Organizations and the account of the screen: one command that hands each
//! intention to the core (`OrgAsk`) as it comes, and the events its state goes
//! out by. Nothing is decided here.

use cac_core::org_asks::AskError;
use cac_core::{InvitationsState, OrgAsk, OrgSkillsState, OrgsView, UsersState};
use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::core_bridge::CoreSlot;

pub const ORGS_EVENT: &str = "core://orgs";
pub const USERS_EVENT: &str = "core://users";
pub const INVITATIONS_EVENT: &str = "core://invitations";
pub const ORG_SKILLS_EVENT: &str = "core://org-skills";

/// The error goes out whole and not as its text: the screen looks its phrase
/// up by the code.
#[tauri::command]
pub async fn org_ask(slot: State<'_, CoreSlot>, ask: OrgAsk) -> Result<Value, AskError> {
    let core = slot.get().map_err(|message| AskError { code: message.clone(), status: 0, message })?.clone();
    core.ask_org(ask).await
}

/// What there is now of each piece, for whoever starts listening late.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgState {
    orgs: OrgsView,
    users: UsersState,
    invitations: InvitationsState,
    org_skills: OrgSkillsState,
}

#[tauri::command]
pub fn org_state(slot: State<'_, CoreSlot>) -> Result<OrgState, String> {
    let core = slot.get()?;
    Ok(OrgState { orgs: core.orgs_view(), users: core.users().state(), invitations: core.orgs().invitations(), org_skills: core.org_skills().state() })
}
