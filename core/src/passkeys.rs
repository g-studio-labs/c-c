//! The passkeys of whoever is in: listing, adding, naming and removing them.
//!
//! Creating a credential and proving one are of the browser. What it is asked
//! and what it answers goes through here untouched.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{ApiError, Core};

const BASE: &str = "/api/v1/auth/passkeys";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct Passkey {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
}

impl Core {
    pub async fn passkeys(&self) -> Result<Vec<Passkey>, ApiError> {
        self.get_list(BASE).await
    }

    /// What the browser signs to prove that it is them, before a change.
    pub async fn passkey_proof_options(&self) -> Result<Value, ApiError> {
        self.call("POST", &format!("{BASE}/proof-options"), Some(json!({}))).await
    }

    /// `proof` is the password or an answer of the browser.
    pub async fn passkey_add_options(&self, proof: Value) -> Result<Value, ApiError> {
        self.call("POST", &format!("{BASE}/options"), Some(proof)).await
    }

    pub async fn add_passkey(&self, mut answer: Value, name: &str) -> Result<Passkey, ApiError> {
        if let Some(fields) = answer.as_object_mut() {
            fields.insert("name".into(), name.into());
        }
        self.call("POST", BASE, Some(answer)).await
    }

    pub async fn rename_passkey(&self, id: &str, name: &str) -> Result<(), ApiError> {
        self.call_ok("PATCH", &format!("{BASE}/{id}"), Some(json!({ "name": name }))).await
    }

    pub async fn remove_passkey(&self, id: &str, proof: Value) -> Result<(), ApiError> {
        self.call_ok("POST", &format!("{BASE}/{id}/remove"), Some(proof)).await
    }
}
