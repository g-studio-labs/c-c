//! The pushes of a browser, on the side of the server: its key, and which
//! subscriptions are of whoever is in. Subscribing is of the browser.

use serde::Deserialize;
use serde_json::Value;

use crate::chat::query_escaped;
use crate::{ApiError, Core};

const SUBSCRIPTIONS: &str = "/api/v1/notifications/push/subscriptions";

#[derive(Deserialize, Default)]
struct Key {
    #[serde(default)]
    key: String,
}

impl Core {
    /// Empty if the server has no pushes.
    pub async fn push_key(&self) -> Result<String, ApiError> {
        Ok(self.get::<Key>("/api/v1/notifications/push/key").await?.key)
    }

    /// Ties it to this person and this session. `push-not-yours` if it is of
    /// someone who did not sign out of this browser.
    pub async fn save_push(&self, subscription: Value) -> Result<(), ApiError> {
        self.call_ok("POST", SUBSCRIPTIONS, Some(subscription)).await
    }

    pub async fn drop_push(&self, endpoint: &str) -> Result<(), ApiError> {
        self.call_ok("DELETE", &format!("{SUBSCRIPTIONS}?endpoint={}", query_escaped(endpoint)), None).await
    }
}
