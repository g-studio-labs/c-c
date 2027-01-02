//! Documents and notes: a single command, because the core has a single way to
//! ask (`cac_core::LibraryAsk`). What changes is told in `core://library`.

use cac_core::{LibraryAnswer, LibraryAsk, LibraryChange};
use tauri::State;

use crate::core_bridge::CoreSlot;

pub const LIBRARY_EVENT: &str = "core://library";

#[tauri::command]
pub async fn library_ask(slot: State<'_, CoreSlot>, ask: LibraryAsk) -> Result<LibraryAnswer, String> {
    Ok(slot.get()?.library().ask(ask).await)
}

#[tauri::command]
pub fn library_state(slot: State<'_, CoreSlot>) -> Result<Vec<LibraryChange>, String> {
    Ok(slot.get()?.library().state())
}
