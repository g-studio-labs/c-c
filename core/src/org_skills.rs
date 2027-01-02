//! Versioned organization skills (`OrgSkills.tsx`, `OrgSkillDialog.tsx`).
//!
//! Mirrors the Go backend contract (`/api/v1/orgs/{orgId}/skills` and
//! `/api/v1/orgs/{orgId}/skills/{slugOrId}`), validation rules, and shared state
//! emitted on `Listener::org_skills_changed`.

use std::collections::HashSet;
use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::chat::query_escaped;
use crate::doc_pages::or_empty;
use crate::error::ApiError;
use crate::orgs::Organization;
use crate::search::{SearchResults, SEARCH_MIN_CHARS};
use crate::Core;

pub const ORG_SKILL_MAX_SLUG_LEN: usize = 64;
pub const ORG_SKILL_MAX_FILE_NAME_LEN: usize = 128;

const BUILTIN_SKILL_SLUGS: [&str; 7] = [
    "cac-work",
    "cac-consolidar",
    "cac-catch-up",
    "cac-listen",
    "cac-goal",
    "cac-tablero",
    "cac-ux-review",
];

/// A text file under `scripts/` or `references/` bundled with an organization skill.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgSkillFile {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub content: String,
}

/// A same-org active decision resolved when rendering a skill.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgSkillDecisionRef {
    #[serde(default)]
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_from_id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub decided_at: String,
    #[serde(default)]
    pub superseded: bool,
}

/// Lightweight metadata for a version snapshot in skill history.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgSkillVersionSummary {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub rendered_sha256: String,
    #[serde(default)]
    pub change_note: String,
    #[serde(default)]
    pub created_by_id: String,
    #[serde(default)]
    pub created_by_name: String,
    #[serde(default)]
    pub created_at: String,
}

/// Organization skill summary returned by `GET /api/v1/orgs/{orgId}/skills`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgSkillSummary {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub org_id: String,
    #[serde(default)]
    pub space_id: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub rendered_sha256: String,
    #[serde(default, deserialize_with = "or_empty")]
    pub decision_ids: Vec<String>,
    #[serde(default, deserialize_with = "or_empty")]
    pub resolved_decisions: Vec<OrgSkillDecisionRef>,
    #[serde(default)]
    pub file_count: i64,
    #[serde(default)]
    pub latest_version: Option<OrgSkillVersionSummary>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub created_at: String,
}

/// Full organization skill detail returned by `GET /api/v1/orgs/{orgId}/skills/{slugOrId}`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgSkillDetail {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub org_id: String,
    #[serde(default)]
    pub space_id: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub effective_version: i64,
    #[serde(default)]
    pub rendered_markdown: String,
    #[serde(default)]
    pub rendered_sha256: String,
    #[serde(default, deserialize_with = "or_empty")]
    pub decision_ids: Vec<String>,
    #[serde(default, deserialize_with = "or_empty")]
    pub resolved_decisions: Vec<OrgSkillDecisionRef>,
    #[serde(default, deserialize_with = "or_empty")]
    pub files: Vec<OrgSkillFile>,
    #[serde(default, deserialize_with = "or_empty")]
    pub versions: Vec<OrgSkillVersionSummary>,
    #[serde(default)]
    pub created_by_id: String,
    #[serde(default)]
    pub updated_by_id: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

/// Payload for creating or updating an organization skill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgSkillInput {
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub space_id: String,
    #[serde(default, deserialize_with = "or_empty")]
    pub decision_ids: Vec<String>,
    #[serde(default, deserialize_with = "or_empty")]
    pub files: Vec<OrgSkillFile>,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub change_note: String,
}

fn default_enabled() -> bool {
    true
}

impl Default for OrgSkillInput {
    fn default() -> Self {
        Self {
            slug: String::new(),
            name: String::new(),
            description: String::new(),
            body: String::new(),
            space_id: String::new(),
            decision_ids: Vec::new(),
            files: Vec::new(),
            enabled: true,
            change_note: String::new(),
        }
    }
}

impl OrgSkillInput {
    /// Builds an editable form input prefilled from an existing skill detail.
    pub fn from_detail(detail: &OrgSkillDetail) -> Self {
        Self {
            slug: detail.slug.clone(),
            name: detail.name.clone(),
            description: detail.description.clone(),
            body: detail.body.clone(),
            space_id: detail.space_id.clone(),
            decision_ids: detail.decision_ids.clone(),
            files: detail.files.clone(),
            enabled: detail.enabled,
            change_note: String::new(),
        }
    }

    /// Serializes the JSON payload for `POST /api/v1/orgs/{orgId}/skills`.
    pub fn create_body(&self) -> Value {
        json!({
            "slug": self.slug.trim(),
            "name": self.name.trim(),
            "description": self.description.trim(),
            "body": self.body,
            "spaceId": self.space_id.trim(),
            "decisionIds": self.decision_ids,
            "files": self.files,
            "enabled": self.enabled,
            "changeNote": self.change_note.trim(),
        })
    }

    /// Serializes the JSON payload for `PUT /api/v1/orgs/{orgId}/skills/{slugOrId}`.
    pub fn update_body(&self) -> Value {
        json!({
            "name": self.name.trim(),
            "description": self.description.trim(),
            "body": self.body,
            "spaceId": self.space_id.trim(),
            "decisionIds": self.decision_ids,
            "files": self.files,
            "enabled": self.enabled,
            "changeNote": self.change_note.trim(),
        })
    }
}

/// Decision search hit candidate for linking into a skill.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgSkillDecisionCandidate {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub place: Option<String>,
}

/// Shared organization skills state emitted to listeners on every change.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OrgSkillsState {
    pub org_id: Option<String>,
    pub skills: Vec<OrgSkillSummary>,
    pub loading: bool,
    pub error: Option<String>,
    pub selected_slug: Option<String>,
    pub selected_version: Option<i64>,
    pub detail: Option<OrgSkillDetail>,
    pub detail_loading: bool,
    pub detail_error: Option<String>,
}

/// Whether the current viewer can create, edit, enable/disable, or delete skills.
///
/// Mirrors `authorizeOrg(w, r, orgID, true)`: admins, members, and platform
/// superadmins can write; viewers are read-only.
pub fn can_write_org_skills(org: &Organization, superadmin: bool) -> bool {
    superadmin || matches!(org.role.as_str(), "admin" | "member")
}

/// Generates a lowercase hyphenated skill slug from a human display name.
pub fn slugify_skill_name(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in name.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    trimmed.chars().take(ORG_SKILL_MAX_SLUG_LEN).collect()
}

/// Validates a skill slug, returning the catalog error key on failure.
pub fn validate_skill_slug(raw: &str) -> Option<&'static str> {
    let slug = raw.trim();
    if slug.is_empty() || slug.len() > ORG_SKILL_MAX_SLUG_LEN {
        return Some("org:skills.errInvalidSlug");
    }
    let parts_valid = !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
        && slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !parts_valid {
        return Some("org:skills.errInvalidSlug");
    }
    if BUILTIN_SKILL_SLUGS.contains(&slug) || slug.starts_with("cac-") {
        return Some("org:skills.errReservedSlug");
    }
    None
}

/// Validates a supporting file path (`scripts/<name>` or `references/<name>`).
pub fn validate_skill_file_path(path: &str) -> bool {
    if path.is_empty()
        || path != path.trim()
        || path.contains('\0')
        || path.contains('\\')
        || path.starts_with('/')
        || path.contains("..")
    {
        return false;
    }
    let mut parts = path.split('/');
    let Some(dir) = parts.next() else { return false };
    let Some(name) = parts.next() else { return false };
    if parts.next().is_some() {
        return false;
    }
    if dir != "scripts" && dir != "references" {
        return false;
    }
    if name.is_empty()
        || name.len() > ORG_SKILL_MAX_FILE_NAME_LEN
        || name == "."
        || name == ".."
        || name.ends_with('.')
    {
        return false;
    }
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else { return false };
    first.is_ascii_alphanumeric()
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Validates a create or update skill payload, returning a catalog key on failure.
pub fn validate_skill_input(input: &OrgSkillInput, is_create: bool) -> Result<(), &'static str> {
    if is_create {
        if let Some(err_key) = validate_skill_slug(&input.slug) {
            return Err(err_key);
        }
    }
    if input.name.trim().is_empty() || input.description.trim().is_empty() || input.body.trim().is_empty() {
        return Err("org:skills.errRequiredFields");
    }
    let mut seen = HashSet::with_capacity(input.files.len());
    for file in &input.files {
        if !validate_skill_file_path(&file.path) {
            return Err("org:skills.errInvalidFilePath");
        }
        if !seen.insert(file.path.trim().to_string()) {
            return Err("org:skills.errDuplicateFile");
        }
    }
    Ok(())
}

/// Filters organization skills by space scope (`""` = all, `"__org__"` = org-wide,
/// otherwise matching `space_id`) and search query (name, slug, or description).
pub fn filter_org_skills(skills: &[OrgSkillSummary], query: &str, space_filter: &str) -> Vec<OrgSkillSummary> {
    let q = query.trim().to_lowercase();
    skills
        .iter()
        .filter(|skill| match space_filter {
            "" => true,
            "__org__" => skill.space_id.is_empty(),
            space_id => skill.space_id == space_id,
        })
        .filter(|skill| {
            q.is_empty()
                || skill.name.to_lowercase().contains(&q)
                || skill.slug.to_lowercase().contains(&q)
                || skill.description.to_lowercase().contains(&q)
        })
        .cloned()
        .collect()
}

/// Organization skills client and state handle on [`Core`].
pub struct OrgSkills {
    pub(crate) core: Core,
}

impl Core {
    pub fn org_skills(&self) -> OrgSkills {
        OrgSkills { core: self.seated() }
    }
}

impl OrgSkills {
    pub fn state(&self) -> OrgSkillsState {
        self.core.own().org_skills.lock().expect("org_skills lock").clone()
    }

    fn update(&self, change: impl FnOnce(&mut OrgSkillsState)) {
        let state = {
            let mut state = self.core.own().org_skills.lock().expect("org_skills lock");
            change(&mut state);
            state.clone()
        };
        self.core.tell(|to| to.org_skills_changed(state));
    }

    pub fn clear(&self) {
        self.core.own().org_skills_turn.fetch_add(1, Ordering::SeqCst);
        self.core.own().org_skills_detail_turn.fetch_add(1, Ordering::SeqCst);
        self.update(|state| *state = OrgSkillsState::default());
    }

    /// Nothing open, at no version; the one selected stays selected.
    pub(crate) fn close(&self) {
        self.core.own().org_skills_detail_turn.fetch_add(1, Ordering::SeqCst);
        self.update(|state| {
            state.detail = None;
            state.selected_version = None;
            state.detail_loading = false;
            state.detail_error = None;
        });
    }

    /// What is open stops being so when the list just read no longer has it, or
    /// already tells of another: who edited it would put the old text back.
    /// Answers whether it did.
    pub(crate) fn close_if_changed(&self, org_id: &str) -> bool {
        let state = self.state();
        let Some(open) = state.detail.filter(|_| state.error.is_none() && state.org_id.as_deref() == Some(org_id)) else { return false };
        let same = state.skills.iter().any(|skill| skill.id == open.id && skill.version == open.version && skill.enabled == open.enabled);
        if !same {
            self.update(|state| state.detail = None);
        }
        !same
    }

    /// After writing one and reading the list: somebody else may have written
    /// it in between, and then it is read again.
    pub(crate) async fn read_again_if_changed(&self, org_id: &str) {
        if self.close_if_changed(org_id) {
            let state = self.state();
            if let Some(slug) = state.selected_slug {
                let _ = self.load_detail(org_id, &slug, state.selected_version).await;
            }
        }
    }

    fn list_path(org_id: &str) -> String {
        format!("/api/v1/orgs/{}/skills", query_escaped(org_id))
    }

    fn item_path(org_id: &str, slug_or_id: &str) -> String {
        format!("/api/v1/orgs/{}/skills/{}", query_escaped(org_id), query_escaped(slug_or_id))
    }

    fn is_stale_org(&self, org_id: &str, expected_turn: u64) -> bool {
        self.core.own().org_skills_turn.load(Ordering::SeqCst) != expected_turn
            || self.core.orgs().state().current_org_id.as_deref().is_some_and(|cur| cur != org_id)
            || self.state().org_id.as_deref().is_some_and(|cur| cur != org_id)
    }

    /// Lists all skills (including disabled) for `org_id` and updates shared state.
    pub async fn list(&self, org_id: &str) -> Result<Vec<OrgSkillSummary>, ApiError> {
        if self.core.orgs().state().current_org_id.as_deref().is_some_and(|cur| cur != org_id) {
            return Ok(Vec::new());
        }
        let turn = self.core.own().org_skills_turn.fetch_add(1, Ordering::SeqCst) + 1;
        let org_changed = self.state().org_id.as_deref() != Some(org_id);
        self.update(|state| {
            if org_changed {
                *state = OrgSkillsState { org_id: Some(org_id.to_string()), loading: true, ..OrgSkillsState::default() };
            } else {
                state.org_id = Some(org_id.to_string());
                state.loading = true;
                state.error = None;
            }
        });
        let path = format!("{}?includeDisabled=true", Self::list_path(org_id));
        match self.core.get_list::<OrgSkillSummary>(&path).await {
            Ok(skills) => {
                if self.is_stale_org(org_id, turn) {
                    return Ok(skills);
                }
                self.update(|state| {
                    if self.core.own().org_skills_turn.load(Ordering::SeqCst) != turn {
                        return;
                    }
                    state.loading = false;
                    state.error = None;
                    let keep_selected = state
                        .selected_slug
                        .as_ref()
                        .is_some_and(|slug| skills.iter().any(|skill| &skill.slug == slug));
                    if !keep_selected {
                        state.selected_slug = skills.first().map(|skill| skill.slug.clone());
                        state.selected_version = None;
                        if state.selected_slug.is_none() {
                            state.detail = None;
                            state.detail_error = None;
                        }
                    }
                    state.skills = skills.clone();
                });
                Ok(skills)
            }
            Err(error) => {
                if !self.is_stale_org(org_id, turn) {
                    self.update(|state| {
                        if self.core.own().org_skills_turn.load(Ordering::SeqCst) == turn {
                            state.loading = false;
                            state.error = Some(error.to_string());
                        }
                    });
                }
                Err(error)
            }
        }
    }

    /// Fetches a skill's detail (optionally at a specific historical version).
    pub async fn load_detail(&self, org_id: &str, slug_or_id: &str, version: Option<i64>) -> Result<OrgSkillDetail, ApiError> {
        let turn = self.core.own().org_skills_detail_turn.fetch_add(1, Ordering::SeqCst) + 1;
        let list_turn = self.core.own().org_skills_turn.load(Ordering::SeqCst);
        let version = version.filter(|&v| v > 0);
        let switching_skill = self.state().selected_slug.as_deref() != Some(slug_or_id);
        self.update(|state| {
            state.org_id = Some(org_id.to_string());
            state.selected_slug = Some(slug_or_id.to_string());
            state.selected_version = version;
            state.detail_loading = true;
            state.detail_error = None;
            if switching_skill {
                state.detail = None;
            }
        });
        let qs = version.map(|v| format!("?version={v}")).unwrap_or_default();
        let path = format!("{}{qs}", Self::item_path(org_id, slug_or_id));
        match self.core.get::<OrgSkillDetail>(&path).await {
            Ok(detail) => {
                if self.core.own().org_skills_detail_turn.load(Ordering::SeqCst) != turn || self.is_stale_org(org_id, list_turn) {
                    return Ok(detail);
                }
                self.update(|state| {
                    if self.core.own().org_skills_detail_turn.load(Ordering::SeqCst) != turn || self.core.own().org_skills_turn.load(Ordering::SeqCst) != list_turn {
                        return;
                    }
                    state.detail_loading = false;
                    state.detail_error = None;
                    state.selected_slug = Some(detail.slug.clone());
                    state.selected_version = version.filter(|&v| v != detail.version);
                    state.detail = Some(detail.clone());
                });
                Ok(detail)
            }
            Err(error) => {
                if self.core.own().org_skills_detail_turn.load(Ordering::SeqCst) == turn && !self.is_stale_org(org_id, list_turn) {
                    self.update(|state| {
                        state.detail_loading = false;
                        state.detail_error = Some(error.to_string());
                    });
                }
                Err(error)
            }
        }
    }

    /// Creates a new organization skill at v1 and refreshes the catalog list.
    pub async fn create(&self, org_id: &str, input: &OrgSkillInput) -> Result<OrgSkillDetail, ApiError> {
        let turn = self.core.own().org_skills_turn.load(Ordering::SeqCst);
        let detail: OrgSkillDetail = self.core.call("POST", &Self::list_path(org_id), Some(input.create_body())).await?;
        if self.is_stale_org(org_id, turn) {
            return Ok(detail);
        }
        self.update(|state| {
            if self.core.own().org_skills_turn.load(Ordering::SeqCst) != turn {
                return;
            }
            state.org_id = Some(org_id.to_string());
            state.selected_slug = Some(detail.slug.clone());
            state.selected_version = None;
            state.detail = Some(detail.clone());
            state.detail_error = None;
        });
        if !self.is_stale_org(org_id, turn) {
            let _ = self.list(org_id).await;
        }
        Ok(detail)
    }

    /// Updates an organization skill (creating a new version when content changes).
    pub async fn update_skill(&self, org_id: &str, slug_or_id: &str, input: &OrgSkillInput) -> Result<OrgSkillDetail, ApiError> {
        let turn = self.core.own().org_skills_turn.load(Ordering::SeqCst);
        let detail: OrgSkillDetail = self.core.call("PUT", &Self::item_path(org_id, slug_or_id), Some(input.update_body())).await?;
        if self.is_stale_org(org_id, turn) {
            return Ok(detail);
        }
        self.update(|state| {
            if self.core.own().org_skills_turn.load(Ordering::SeqCst) != turn {
                return;
            }
            state.org_id = Some(org_id.to_string());
            state.selected_slug = Some(detail.slug.clone());
            state.selected_version = None;
            state.detail = Some(detail.clone());
            state.detail_error = None;
        });
        if !self.is_stale_org(org_id, turn) {
            let _ = self.list(org_id).await;
        }
        Ok(detail)
    }

    /// Toggles `enabled` on an existing skill without modifying its content or bumping version.
    pub async fn set_enabled(&self, org_id: &str, slug_or_id: &str, enabled: bool) -> Result<OrgSkillDetail, ApiError> {
        let turn = self.core.own().org_skills_turn.load(Ordering::SeqCst);
        let detail: OrgSkillDetail = self.core.call("PUT", &Self::item_path(org_id, slug_or_id), Some(json!({ "enabled": enabled }))).await?;
        if self.is_stale_org(org_id, turn) {
            return Ok(detail);
        }
        self.update(|state| {
            if self.core.own().org_skills_turn.load(Ordering::SeqCst) != turn {
                return;
            }
            if let Some(summary) = state.skills.iter_mut().find(|item| item.id == detail.id) {
                summary.enabled = detail.enabled;
            }
            if state.detail.as_ref().is_some_and(|current| current.id == detail.id) {
                state.detail = Some(detail.clone());
            }
        });
        Ok(detail)
    }

    /// Permanently deletes an organization skill and its version history.
    pub async fn delete(&self, org_id: &str, slug_or_id: &str) -> Result<(), ApiError> {
        let turn = self.core.own().org_skills_turn.load(Ordering::SeqCst);
        self.core.call_ok("DELETE", &Self::item_path(org_id, slug_or_id), None).await?;
        if self.is_stale_org(org_id, turn) {
            return Ok(());
        }
        self.update(|state| {
            if self.core.own().org_skills_turn.load(Ordering::SeqCst) != turn {
                return;
            }
            state.skills.retain(|item| item.id != slug_or_id && item.slug != slug_or_id);
            if state.detail.as_ref().is_some_and(|d| d.id == slug_or_id || d.slug == slug_or_id) {
                state.detail = None;
                state.selected_version = None;
            }
            if state.selected_slug.as_deref() == Some(slug_or_id)
                || !state.selected_slug.as_ref().is_some_and(|s| state.skills.iter().any(|item| &item.slug == s))
            {
                state.selected_slug = state.skills.first().map(|item| item.slug.clone());
            }
        });
        if !self.is_stale_org(org_id, turn) {
            let _ = self.list(org_id).await;
        }
        Ok(())
    }

    /// Searches same-org decisions that can be linked to an organization skill.
    pub async fn search_decisions(&self, org_id: &str, query: &str) -> Result<Vec<OrgSkillDecisionCandidate>, ApiError> {
        let q = query.trim();
        if q.chars().count() < SEARCH_MIN_CHARS {
            return Ok(Vec::new());
        }
        let path = format!("/api/v1/search/?orgId={}&q={}&limit=15", query_escaped(org_id), query_escaped(q));
        let results: SearchResults = self.core.call("GET", &path, None).await?;
        Ok(results
            .docs
            .into_iter()
            .filter(|hit| hit.kind == "decision")
            .map(|hit| OrgSkillDecisionCandidate { id: hit.id, title: hit.title, place: hit.place })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_contract_deserializes_go_summary_and_detail_payloads_including_null_slices() {
        let summary_json = json!({
            "id": "sk-1",
            "orgId": "org-1",
            "spaceId": "",
            "slug": "ux-review",
            "name": "UX Review",
            "description": "Review desktop screens.",
            "enabled": true,
            "version": 2,
            "renderedSha256": "abc123def456",
            "decisionIds": null,
            "resolvedDecisions": null,
            "fileCount": 1,
            "latestVersion": {
                "id": "v-2",
                "version": 2,
                "renderedSha256": "abc123def456",
                "changeNote": "Added checklist",
                "createdById": "u-1",
                "createdByName": "alice",
                "createdAt": "2026-12-20T00:00:00Z"
            },
            "updatedAt": "2026-12-20T00:00:00Z",
            "createdAt": "2026-12-19T00:00:00Z"
        });
        let summary: OrgSkillSummary = serde_json::from_value(summary_json).unwrap();
        assert_eq!(summary.slug, "ux-review");
        assert_eq!(summary.version, 2);
        assert!(summary.decision_ids.is_empty());
        assert!(summary.resolved_decisions.is_empty());
        assert_eq!(summary.latest_version.as_ref().unwrap().created_by_name, "alice");

        let detail_json = json!({
            "id": "sk-1",
            "orgId": "org-1",
            "spaceId": "sp-1",
            "slug": "ux-review",
            "name": "UX Review",
            "description": "Review desktop screens.",
            "body": "# Method\n1. Check layout.",
            "enabled": true,
            "version": 2,
            "effectiveVersion": 1,
            "renderedMarkdown": "---\nname: ux-review\n---\n# Method\n",
            "renderedSha256": "oldhash",
            "decisionIds": ["dec-1"],
            "resolvedDecisions": [{
                "id": "dec-2",
                "resolvedFromId": "dec-1",
                "title": "Use theme tokens",
                "body": "Always read theme.rs",
                "decidedAt": "2026-12-18T12:00:00Z",
                "superseded": true
            }],
            "files": [{"path": "scripts/check.sh", "content": "#!/bin/sh\necho ok\n"}],
            "versions": [{
                "id": "v-2",
                "version": 2,
                "renderedSha256": "newhash",
                "changeNote": "Bump",
                "createdById": "u-1",
                "createdByName": "alice",
                "createdAt": "2026-12-20T00:00:00Z"
            }],
            "createdById": "u-1",
            "updatedById": "u-1",
            "createdAt": "2026-12-19T00:00:00Z",
            "updatedAt": "2026-12-20T00:00:00Z"
        });
        let detail: OrgSkillDetail = serde_json::from_value(detail_json).unwrap();
        assert_eq!(detail.effective_version, 1);
        assert_eq!(detail.version, 2);
        assert_eq!(detail.resolved_decisions[0].resolved_from_id.as_deref(), Some("dec-1"));
        assert!(detail.resolved_decisions[0].superseded);
        assert_eq!(detail.files[0].path, "scripts/check.sh");
    }

    #[test]
    fn slug_and_file_path_validation_matches_backend_rules() {
        assert_eq!(slugify_skill_name("  UX Review v2! "), "ux-review-v2");
        assert_eq!(validate_skill_slug("ux-review"), None);
        assert_eq!(validate_skill_slug("cac-work"), Some("org:skills.errReservedSlug"));
        assert_eq!(validate_skill_slug("cac-custom"), Some("org:skills.errReservedSlug"));
        assert_eq!(validate_skill_slug("UX_Review"), Some("org:skills.errInvalidSlug"));
        assert_eq!(validate_skill_slug("-leading"), Some("org:skills.errInvalidSlug"));

        assert!(validate_skill_file_path("scripts/check.sh"));
        assert!(validate_skill_file_path("references/rubric.md"));
        assert!(!validate_skill_file_path("other/file.txt"));
        assert!(!validate_skill_file_path("scripts/../secret.sh"));
        assert!(!validate_skill_file_path("scripts/nested/run.sh"));
        assert!(!validate_skill_file_path("/scripts/check.sh"));
        assert!(!validate_skill_file_path("scripts/bad."));
    }

    #[test]
    fn write_permission_allows_admin_member_and_superadmin_but_blocks_viewer() {
        let base = Organization {
            id: "o1".into(),
            name: "Org".into(),
            slug: "org".into(),
            role: "viewer".into(),
            member_count: 1,
            created_at: "2026-12-01T00:00:00Z".into(),
            domain: None,
            default_invite_role: None,
            clients_see_only_their_space: false,
            guests_can_use_dev_tools: false,
            done_needs_subtasks_done: false,
            timezone: String::new(),
        };
        assert!(!can_write_org_skills(&base, false));
        assert!(can_write_org_skills(&base, true));
        assert!(can_write_org_skills(&Organization { role: "member".into(), ..base.clone() }, false));
        assert!(can_write_org_skills(&Organization { role: "admin".into(), ..base }, false));
    }

    #[test]
    fn filtering_skills_matches_scope_and_search_query() {
        let skills = vec![
            OrgSkillSummary {
                id: "1".into(),
                slug: "ux-review".into(),
                name: "UX Review".into(),
                description: "Desktop checklists".into(),
                space_id: String::new(),
                ..Default::default()
            },
            OrgSkillSummary {
                id: "2".into(),
                slug: "db-guard".into(),
                name: "DB Guard".into(),
                description: "Safe production migrations".into(),
                space_id: "sp-1".into(),
                ..Default::default()
            },
        ];
        assert_eq!(filter_org_skills(&skills, "", "__org__").len(), 1);
        assert_eq!(filter_org_skills(&skills, "", "sp-1")[0].slug, "db-guard");
        assert_eq!(filter_org_skills(&skills, "migration", "")[0].slug, "db-guard");
        assert_eq!(filter_org_skills(&skills, "ux-rev", "")[0].slug, "ux-review");
    }
}
