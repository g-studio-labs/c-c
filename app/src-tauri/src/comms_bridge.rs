//! Communication, the bell and «Por atender» for the page: one command, the same
//! list of actions as in the browser (`cac_core::comms_page`).

use cac_core::comms_page::{CommsAction, CommsEvent};
use cac_core::ApiError;
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, State};

use crate::core_bridge::CoreSlot;

pub const COMMS_EVENT: &str = "core://comms";

pub(crate) fn tell(app: &AppHandle, event: CommsEvent) {
    let _ = app.emit(COMMS_EVENT, event);
}

/// The same three fields as the `Error` of the browser (`wasm/src/lib.rs`).
#[derive(Serialize)]
pub struct Failure {
    code: String,
    status: u16,
    message: String,
}

impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        let (code, status) = match &error {
            ApiError::Network(_) => ("network-error".to_string(), 0),
            ApiError::SessionExpired => ("session-expired".to_string(), 401),
            ApiError::Server { code, status, .. } => (code.clone(), *status),
            ApiError::Storage(_) => ("storage".to_string(), 0),
        };
        Self { code, status, message: error.to_string() }
    }
}

#[tauri::command]
pub async fn comms(slot: State<'_, CoreSlot>, action: CommsAction) -> Result<Value, Failure> {
    let core = slot.get().map_err(|code| Failure { message: code.clone(), code, status: 0 })?.clone();
    Ok(core.comms_action(action).await?)
}
