//! Everything a screen can ask about the organizations and the account of
//! whoever is in, as one list.
//!
//! The web and the Tauri app are screens over this same core, each reached
//! through its own bridge. Written once as data, an intention crosses both as
//! it is. What it changes in the state comes on its own, through
//! [`Listener`]; the answer is only what there is to answer.
//!
//! [`Listener`]: crate::Listener

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::org_admin::{can_manage_org, org_tabs, space_cards, ReportProject};
use crate::org_github::{GitHubRepo, RepoChange};
use crate::org_skills::{can_write_org_skills, slugify_skill_name, validate_skill_input, OrgSkillInput};
use crate::search::search_sections;
use crate::tree::SpaceTree;
use crate::users::{EditUserForm, NewUserForm, UserEditError};
use crate::{AddOutcome, ApiError, Core, Locale, OrgPatch, OrgsState, PasswordChanged};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(tag = "ask", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OrgAsk {
    // The organizations of whoever is in.
    LoadOrgs,
    /// Only which one is being looked at.
    LookAtOrg { org_id: String },
    /// The one looked at before the core kept it. It gives way to one the
    /// core already knows.
    RememberedOrg { org_id: String },
    /// They came into one, left one, or their role changed.
    ReloadMembership,
    /// Answers the one it created, which is the one being looked at from then.
    CreateOrg { name: String },
    SaveOrg { org_id: String, patch: OrgPatch },
    DeleteOrg { org_id: String },

    // Its people.
    Members { org_id: String },
    /// The members, and what was sent if they may see it.
    Roster { org_id: String },
    /// Answers whether they were added or invited.
    AddOrInvite { org_id: String, user_id: String, role: String },
    SetMemberRole { org_id: String, user_id: String, role: String },
    RemoveMember { org_id: String, user_id: String },
    SentInvitations { org_id: String },
    Invite { org_id: String, user_id: String, role: String },
    ResendInvitation { org_id: String, invitation_id: String },
    RevokeInvitation { org_id: String, invitation_id: String },
    CreateAccount { org_id: String, name: String, email: String, role: String },
    ResendAccountLink { org_id: String, user_id: String },

    // The invitations waiting for whoever is in.
    LoadInvitations,
    /// Answers whether the session could be renewed: without that the
    /// organization is theirs and still looks empty.
    AcceptInvitation { id: String },
    DeclineInvitation { id: String },

    // The people of the platform.
    LoadUsers,
    CreateUser { form: NewUserForm },
    EditUser { id: String, form: EditUserForm },
    DeleteUser { id: String },
    /// With an organization, its people, whoever asks included; without one,
    /// everybody else.
    SearchPeople { query: String, #[serde(default)] org_id: Option<String> },

    // The skills of an organization.
    /// Answers the one that stays selected, and at which version, for it to be
    /// read next: another person may have written it meanwhile. Who comes in
    /// (`entering`) starts from the latest version, with nothing open.
    LoadSkills { org_id: String, #[serde(default)] entering: bool },
    LoadSkill { org_id: String, slug: String, #[serde(default)] version: Option<i64> },
    CreateSkill { org_id: String, input: OrgSkillInput },
    UpdateSkill { org_id: String, id: String, input: OrgSkillInput },
    EnableSkill { org_id: String, id: String, on: bool },
    DeleteSkill { org_id: String, id: String },
    SkillSlug { name: String },
    SearchDecisions { org_id: String, query: String },

    // Its repositories.
    GitHub { org_id: String },
    GitHubLink { org_id: String },
    UpdateRepo { org_id: String, repo: GitHubRepo, change: RepoChange },
    AdoptInstallation { org_id: String, installation_id: i64 },
    SyncRepoDocs { org_id: String, repo_id: String },

    /// How big each space is, who carries it and who can see it.
    SpaceCards {
        #[cfg_attr(feature = "ts", tsify(type = "unknown[]"))]
        spaces: Vec<SpaceTree>,
        #[cfg_attr(feature = "ts", tsify(type = "unknown[]"))]
        projects: Vec<ReportProject>,
    },

    // The account.
    UpdateProfile { name: String, email: String },
    /// Answers whether the new session could be stored.
    ChangePassword { current: String, next: String },
    SetLanguage { tag: String },
    ForgotPassword { login: String, locale: String },
    Devices { locale: String },
    CloseDevice { id: String },
    CloseOtherDevices,
    Tokens,
    /// The only answer that carries the value of a token.
    CreateToken { name: String, scopes: Vec<String> },
    SetTokenScopes { id: String, scopes: Vec<String> },
    RevokeToken { id: String },

    // Passkeys. The ceremony is of the browser: here it goes through as it is.
    Passkeys,
    PasskeyProofOptions,
    PasskeyAddOptions { #[cfg_attr(feature = "ts", tsify(type = "unknown"))] proof: Value },
    AddPasskey { #[cfg_attr(feature = "ts", tsify(type = "unknown"))] answer: Value, name: String },
    RenamePasskey { id: String, name: String },
    RemovePasskey { id: String, #[cfg_attr(feature = "ts", tsify(type = "unknown"))] proof: Value },

    // The pushes of this browser.
    PushKey,
    SavePush { #[cfg_attr(feature = "ts", tsify(type = "unknown"))] subscription: Value },
    DropPush { endpoint: String },

    /// `groups` is for a screen that can open a group conversation.
    Search { query: String, locale: String, #[serde(default)] groups: bool },

    NodeIncidents { node: String },
    ServerIncidents { server_id: String },
    Incident { id: String },
}

/// Why something asked was not done: the `code` a catalogue finds its phrase
/// by, and the phrase of the server for a code nobody knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskError {
    pub code: String,
    pub status: u16,
    pub message: String,
}

impl AskError {
    fn refused(code: &str) -> Self {
        Self { code: code.into(), status: 0, message: code.into() }
    }
}

impl From<ApiError> for AskError {
    fn from(error: ApiError) -> Self {
        Self { code: error.code().to_string(), status: error.status(), message: error.to_string() }
    }
}

impl From<UserEditError> for AskError {
    fn from(error: UserEditError) -> Self {
        match error {
            UserEditError::Api(error) => error.into(),
            refused => Self::refused(refused.code()),
        }
    }
}

/// What whoever is in may do in one organization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgRights {
    pub manage: bool,
    pub write_skills: bool,
    pub delete: bool,
    /// The parts of its screen that are for them.
    pub tabs: Vec<String>,
}

/// The organizations as a screen needs them, with what may be done in each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgsView {
    #[serde(flatten)]
    pub state: OrgsState,
    pub rights: BTreeMap<String, OrgRights>,
}

impl OrgsView {
    pub fn of(state: OrgsState, superadmin: bool) -> Self {
        let rights = state
            .orgs
            .iter()
            .map(|org| {
                let manage = can_manage_org(org, superadmin);
                let rights = OrgRights {
                    manage,
                    write_skills: can_write_org_skills(org, superadmin),
                    delete: superadmin,
                    tabs: org_tabs(manage).into_iter().map(|tab| tab.as_str().to_string()).collect(),
                };
                (org.id.clone(), rights)
            })
            .collect();
        Self { state, rights }
    }
}

fn answer(value: impl Serialize) -> Result<Value, AskError> {
    serde_json::to_value(value).map_err(|error| AskError { code: "bad-answer".into(), status: 0, message: error.to_string() })
}

fn spoken(tag: &str) -> Locale {
    Locale::from_tag(tag).unwrap_or(Locale::En)
}

impl Core {
    pub fn orgs_view(&self) -> OrgsView {
        let me = self.seated();
        OrgsView::of(me.orgs().state(), me.session().is_some_and(|session| session.superadmin))
    }

    fn may_manage(&self, org_id: &str) -> bool {
        self.orgs_view().rights.get(org_id).is_some_and(|rights| rights.manage)
    }

    pub async fn ask_org(&self, ask: OrgAsk) -> Result<Value, AskError> {
        let me = &self.seated();
        let (orgs, users, skills) = (me.orgs(), me.users(), me.org_skills());
        match ask {
            OrgAsk::LoadOrgs => orgs.try_load().await?,
            OrgAsk::LookAtOrg { org_id } => return answer(orgs.set_current(&org_id)),
            OrgAsk::RememberedOrg { org_id } => orgs.take_remembered(&org_id),
            OrgAsk::ReloadMembership => orgs.reload_membership().await,
            OrgAsk::CreateOrg { name } => return answer(orgs.create_organization(&name).await?),
            OrgAsk::SaveOrg { org_id, patch } => orgs.save(&org_id, &patch).await?,
            OrgAsk::DeleteOrg { org_id } => orgs.delete(&org_id).await?,

            OrgAsk::Members { org_id } => return answer(orgs.members(&org_id).await?),
            OrgAsk::Roster { org_id } => {
                let members = orgs.members(&org_id).await?;
                let invitations = if me.may_manage(&org_id) { orgs.sent_invitations(&org_id).await? } else { Vec::new() };
                return answer(json!({ "members": members, "invitations": invitations }));
            }
            OrgAsk::AddOrInvite { org_id, user_id, role } => {
                let outcome = orgs.add_or_invite(&org_id, &user_id, &role).await?;
                return answer(if outcome == AddOutcome::Added { "added" } else { "invited" });
            }
            OrgAsk::SetMemberRole { org_id, user_id, role } => orgs.set_member_role(&org_id, &user_id, &role).await?,
            OrgAsk::RemoveMember { org_id, user_id } => {
                orgs.remove_member(&org_id, &user_id).await?;
                if me.session().is_some_and(|session| session.id == user_id) {
                    orgs.left(&org_id).await;
                }
            }
            OrgAsk::SentInvitations { org_id } => return answer(orgs.sent_invitations(&org_id).await?),
            OrgAsk::Invite { org_id, user_id, role } => orgs.invite(&org_id, &user_id, &role).await?,
            OrgAsk::ResendInvitation { org_id, invitation_id } => orgs.resend_invitation(&org_id, &invitation_id).await?,
            OrgAsk::RevokeInvitation { org_id, invitation_id } => orgs.revoke_invitation(&org_id, &invitation_id).await?,
            OrgAsk::CreateAccount { org_id, name, email, role } => return answer(orgs.create_account(&org_id, &name, &email, &role).await?),
            OrgAsk::ResendAccountLink { org_id, user_id } => return answer(orgs.resend_account_link(&org_id, &user_id).await?),

            OrgAsk::LoadInvitations => {
                orgs.my_invitations().await?;
            }
            OrgAsk::AcceptInvitation { id } => return answer(orgs.accept_invitation(&id).await?),
            OrgAsk::DeclineInvitation { id } => orgs.decline_invitation(&id).await?,

            OrgAsk::LoadUsers => users.load().await?,
            OrgAsk::CreateUser { form } => return answer(users.create(&form).await?),
            OrgAsk::EditUser { id, form } => users.edit(&id, &form).await?,
            OrgAsk::DeleteUser { id } => users.delete(&id).await?,
            OrgAsk::SearchPeople { query, org_id } => return answer(orgs.search_people_in(&query, org_id.as_deref()).await?),

            OrgAsk::LoadSkills { org_id, entering } => {
                if entering {
                    skills.close();
                }
                skills.list(&org_id).await?;
                skills.close_if_changed(&org_id);
                let state = skills.state();
                let selected = state.selected_slug.filter(|_| state.org_id.as_deref() == Some(&org_id));
                return answer(selected.map(|slug| json!({ "slug": slug, "version": state.selected_version })));
            }
            OrgAsk::LoadSkill { org_id, slug, version } => {
                if orgs.state().current_org_id.is_some_and(|current| current != org_id) {
                    return Ok(Value::Null);
                }
                skills.load_detail(&org_id, &slug, version).await?;
            }
            OrgAsk::CreateSkill { org_id, input } => {
                validate_skill_input(&input, true).map_err(AskError::refused)?;
                let created = skills.create(&org_id, &input).await?;
                skills.read_again_if_changed(&org_id).await;
                return answer(created);
            }
            OrgAsk::UpdateSkill { org_id, id, input } => {
                validate_skill_input(&input, false).map_err(AskError::refused)?;
                let saved = skills.update_skill(&org_id, &id, &input).await?;
                skills.read_again_if_changed(&org_id).await;
                return answer(saved);
            }
            OrgAsk::EnableSkill { org_id, id, on } => return answer(skills.set_enabled(&org_id, &id, on).await?),
            OrgAsk::DeleteSkill { org_id, id } => skills.delete(&org_id, &id).await?,
            OrgAsk::SkillSlug { name } => return answer(slugify_skill_name(&name)),
            OrgAsk::SearchDecisions { org_id, query } => return answer(skills.search_decisions(&org_id, &query).await?),

            OrgAsk::GitHub { org_id } => return answer(orgs.github_status(&org_id).await?),
            OrgAsk::GitHubLink { org_id } => return answer(orgs.github_link(&org_id).await?),
            OrgAsk::UpdateRepo { org_id, repo, change } => return answer(orgs.github_update_repo(&org_id, &repo, &change).await?),
            OrgAsk::AdoptInstallation { org_id, installation_id } => orgs.github_adopt(&org_id, installation_id).await?,
            OrgAsk::SyncRepoDocs { org_id, repo_id } => return answer(orgs.github_sync_docs(&org_id, &repo_id).await?),
            OrgAsk::SpaceCards { spaces, projects } => return answer(space_cards(&spaces, &projects)),

            OrgAsk::UpdateProfile { name, email } => {
                me.update_profile(&name, &email).await?;
            }
            OrgAsk::ChangePassword { current, next } => {
                let outcome = me.change_password(&current, &next).await?;
                // A forced change starts with a token of no organization.
                orgs.load().await;
                return answer(outcome == PasswordChanged::Done);
            }
            OrgAsk::SetLanguage { tag } => me.set_language(&tag).await?,
            OrgAsk::ForgotPassword { login, locale } => me.forgot_password(&login, spoken(&locale)).await?,
            OrgAsk::Devices { locale } => return answer(me.device_rows(spoken(&locale)).await?),
            OrgAsk::CloseDevice { id } => me.close_device_session(&id).await?,
            OrgAsk::CloseOtherDevices => me.close_other_device_sessions().await?,
            OrgAsk::Tokens => return answer(me.list_personal_tokens().await?),
            OrgAsk::CreateToken { name, scopes } => {
                let created = me.create_personal_token(&name, &scopes, "").await?;
                return Ok(json!({ "id": created.id, "name": created.name, "scopes": created.scopes, "value": created.value.expose() }));
            }
            OrgAsk::SetTokenScopes { id, scopes } => return answer(me.update_personal_token_scopes(&id, &scopes).await?),
            OrgAsk::RevokeToken { id } => me.revoke_personal_token(&id).await?,

            OrgAsk::Passkeys => return answer(me.passkeys().await?),
            OrgAsk::PasskeyProofOptions => return answer(me.passkey_proof_options().await?),
            OrgAsk::PasskeyAddOptions { proof } => return answer(me.passkey_add_options(proof).await?),
            OrgAsk::AddPasskey { answer: credential, name } => return answer(me.add_passkey(credential, &name).await?),
            OrgAsk::RenamePasskey { id, name } => me.rename_passkey(&id, &name).await?,
            OrgAsk::RemovePasskey { id, proof } => me.remove_passkey(&id, proof).await?,

            OrgAsk::PushKey => return answer(me.push_key().await?),
            OrgAsk::SavePush { subscription } => me.save_push(subscription).await?,
            OrgAsk::DropPush { endpoint } => me.drop_push(&endpoint).await?,

            OrgAsk::Search { query, locale, groups } => return answer(search_sections(&me.search_in(&query, groups).await?, spoken(&locale))),

            OrgAsk::NodeIncidents { node } => return answer(me.node_incidents(&node).await?),
            OrgAsk::ServerIncidents { server_id } => return answer(me.server_incidents(&server_id).await?),
            OrgAsk::Incident { id } => return answer(me.incident(&id).await?),
        }
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Breakages it catches: a member offered what the server refuses them
    /// (inviting, its rules); a viewer writing skills; an admin of the
    /// organization deleting it, which is only for the platform; a superadmin
    /// left out for not being a member.
    #[test]
    fn each_role_may_do_what_the_server_lets_it() {
        let orgs = ["admin", "member", "viewer"]
            .map(|role| serde_json::from_value(json!({ "id": role, "name": role, "slug": role, "role": role, "createdAt": "" })).unwrap())
            .to_vec();
        let of = |superadmin: bool| {
            let view = OrgsView::of(OrgsState { orgs: orgs.clone(), ..OrgsState::default() }, superadmin);
            ["admin", "member", "viewer"].map(|role| {
                let rights = &view.rights[role];
                assert_eq!(rights.tabs.contains(&"invites".to_string()), rights.manage, "{role}");
                (rights.manage, rights.write_skills, rights.delete)
            })
        };
        assert_eq!(of(false), [(true, true, false), (false, true, false), (false, false, false)]);
        assert_eq!(of(true), [(true, true, true); 3]);
    }
}
