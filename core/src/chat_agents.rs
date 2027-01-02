//! Quién contesta en un canal sin ser una persona: los agentes con nombre
//! sentados en él (`/task-spaces/{id}/chat/agents`).

use serde::Deserialize;

use crate::{ApiError, Core};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct SeatedAgent {
    pub id: String,
    pub name: String,
    /// De quién es.
    pub owner_name: String,
}

impl Core {
    pub async fn seated_agents(&self, space_id: &str) -> Result<Vec<SeatedAgent>, ApiError> {
        self.get_list(&format!("/api/v1/task-spaces/{space_id}/chat/agents")).await
    }
}
