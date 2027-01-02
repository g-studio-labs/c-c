//! The tasks module of the screen: one command that hands each intention to
//! the core (`TaskAsk`) as it comes, and the events its state goes out by.
//! Nothing is decided here.

use cac_core::{AskError, TaskAsk};
use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::core_bridge::CoreSlot;

pub const TREE_EVENT: &str = "core://tree";
pub const OPEN_LIST_EVENT: &str = "core://open-list";
pub const TASK_EVENT: &str = "core://task";
pub const ACTIVITY_EVENT: &str = "core://activity";

/// The error goes out whole and not as its text: the screen looks its phrase
/// up by the code.
#[tauri::command]
pub async fn tasks_ask(slot: State<'_, CoreSlot>, ask: TaskAsk) -> Result<Value, AskError> {
    let core = slot.get().map_err(|message| AskError { code: message.clone(), status: 0, message })?.clone();
    core.ask(ask).await
}

/// What there is now of each piece, for whoever starts listening late.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TasksView {
    tree: cac_core::TreeState,
    open_list: cac_core::OpenListState,
    task: cac_core::TaskState,
    activity: Option<cac_core::ActivityView>,
}

#[tauri::command]
pub fn tasks_state(slot: State<'_, CoreSlot>) -> Result<TasksView, String> {
    let core = slot.get()?;
    Ok(TasksView { tree: core.tree().state(), open_list: core.open_list().state(), task: core.tasks().state(), activity: core.activity().state().map(Into::into) })
}
