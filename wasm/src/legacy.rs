//! The session the web kept by itself before the core existed
//! (`app/src/store/auth.store.ts`, persisted by zustand).

use cac_core::Session;
use serde::Deserialize;
use serde_json::Value;

const KEY: &str = "cac-auth";
/// A second copy of the access token, for code that did not use the store.
const TOKEN_KEY: &str = "access_token";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    session: Session,
    access_token: String,
    refresh_token: String,
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn read_whole() -> Option<Value> {
    serde_json::from_str(&storage()?.get_item(KEY).ok()??).ok()
}

pub fn read() -> Option<(Session, String, String)> {
    let saved: Saved = serde_json::from_value(read_whole()?.get("state")?.clone()).ok()?;
    Some((saved.session, saved.access_token, saved.refresh_token))
}

/// Takes the tokens out, and leaves the rest (having chosen to go in as a
/// guest). Left there, whoever logged out would be back in on the next load
/// with a refresh that is already spent.
pub fn strip() {
    let Some(storage) = storage() else { return };
    let _ = storage.remove_item(TOKEN_KEY);
    let Some(mut whole) = read_whole() else { return };
    let Some(state) = whole.get_mut("state").and_then(Value::as_object_mut) else { return };
    for field in ["session", "accessToken", "refreshToken"] {
        if state.contains_key(field) {
            state.insert(field.into(), Value::Null);
        }
    }
    let _ = storage.set_item(KEY, &whole.to_string());
}
