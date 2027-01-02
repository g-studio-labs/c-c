//! Where the core keeps things in a browser, and the turn between tabs.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use cac_core::{RefreshTurn, RefreshTurnFuture, SharedStorage, Storage, SESSION_KEY};
use js_sys::{Function, Promise, Reflect};
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{spawn_local, JsFuture};

/// Apart from what the web app itself keeps in the same place.
const PREFIX: &str = "cac-core:";

const LOCK: &str = "cac-core:refresh";

fn full_key(key: &str) -> String {
    format!("{PREFIX}{key}")
}

/// The one thing that goes elsewhere: the session stays exactly where the web
/// app has always kept it (`app/src/store/auth.store.ts`, persisted by
/// zustand), and in its shape. So there is a single pair with a single place,
/// whichever version is running: publishing this one, going back to the one
/// before and publishing again all find whoever is in, with their latest pair.
/// A copy of our own would be a second owner of the same refresh, and one of
/// the two would end up presenting a spent one.
const WEB_SESSION: &str = "cac-auth";
/// A second copy of the access token that the web app also keeps.
const WEB_ACCESS_TOKEN: &str = "access_token";
/// Which organization is being looked at: kept where the web app has always
/// kept it too, and for the same reason as the session. The key is the one of
/// `cac-core` (`orgs.rs`).
const ORGS_KEY: &str = "orgs";
const WEB_ORGS: &str = "cac-orgs";
/// The notes at hand and what is waiting to be sent, also where the web app has
/// always kept them: whatever an earlier version left waiting is sent by this
/// one, and the other way round. There is one for the page, which is of one
/// person; the record says whose it is.
const NOTES_KEY: &str = "library-";
const WEB_NOTES: &str = "cac-notes";
/// From this version on the open note it kept carries its version.
const WEB_NOTES_VERSION: u64 = 2;
const SESSION_FIELDS: [&str; 4] = ["session", "accessToken", "refreshToken", "entry"];

/// Whether what changed in the storage may be who is in. `None` is the whole
/// storage being emptied.
pub fn is_session(changed: Option<&str>) -> bool {
    changed.is_none_or(|key| key == WEB_SESSION)
}

/// `localStorage`: the same for every tab of this origin.
pub struct LocalStorage;

fn local() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn record(storage: &web_sys::Storage, key: &str) -> Option<Value> {
    serde_json::from_str(&storage.get_item(key).ok()??).ok()
}

fn web_session(storage: &web_sys::Storage) -> Option<Value> {
    record(storage, WEB_SESSION)
}

fn set_orgs(storage: &web_sys::Storage, value: &str) -> Result<(), String> {
    let state: Value = serde_json::from_str(value).map_err(|error| error.to_string())?;
    put(storage, WEB_ORGS, &json!({ "state": state, "version": 0 }).to_string())
}

fn put(storage: &web_sys::Storage, key: &str, value: &str) -> Result<(), String> {
    storage.set_item(key, value).map_err(|_| "this browser has no room left for this page".into())
}

fn set_session(storage: &web_sys::Storage, held: &str) -> Result<(), String> {
    let held: Value = serde_json::from_str(held).map_err(|error| error.to_string())?;
    let mut whole = web_session(storage).filter(|whole| whole["state"].is_object()).unwrap_or_else(|| json!({ "state": {}, "version": 0 }));
    for field in SESSION_FIELDS {
        whole["state"][field] = held[field].clone();
    }
    // Whoever is in is not a guest, as in `setAuth`.
    whole["state"]["guest"] = json!(false);
    put(storage, WEB_SESSION, &whole.to_string())?;
    let _ = put(storage, WEB_ACCESS_TOKEN, held["accessToken"].as_str().unwrap_or_default());
    Ok(())
}

fn remove_session(storage: &web_sys::Storage) {
    let _ = storage.remove_item(WEB_ACCESS_TOKEN);
    let Some(mut whole) = web_session(storage) else { return };
    let Some(state) = whole.get_mut("state").and_then(Value::as_object_mut) else { return };
    for field in SESSION_FIELDS {
        state.insert(field.into(), Value::Null);
    }
    let _ = put(storage, WEB_SESSION, &whole.to_string());
}

fn notes(storage: &web_sys::Storage) -> Option<String> {
    let mut whole = record(storage, WEB_NOTES)?;
    let old = whole["version"].as_u64().unwrap_or_default() < WEB_NOTES_VERSION;
    let state = whole.get_mut("state")?.as_object_mut()?;
    if old {
        state.remove("detail");
    }
    Some(whole["state"].to_string())
}

fn set_notes(storage: &web_sys::Storage, value: &str) -> Result<(), String> {
    let state: Value = serde_json::from_str(value).map_err(|error| error.to_string())?;
    put(storage, WEB_NOTES, &json!({ "state": state, "version": WEB_NOTES_VERSION }).to_string())
}

impl Storage for LocalStorage {
    fn get(&self, key: &str) -> Option<String> {
        let storage = local()?;
        if key == ORGS_KEY {
            return Some(record(&storage, WEB_ORGS)?.get("state")?.to_string());
        }
        if key.starts_with(NOTES_KEY) {
            return notes(&storage);
        }
        if key != SESSION_KEY {
            return storage.get_item(&full_key(key)).ok()?;
        }
        let mut state = web_session(&storage)?.get_mut("state")?.take();
        // Null once they left: nobody, and not a session that cannot be read.
        state.as_object_mut()?.retain(|_, value| !value.is_null());
        state.get("session")?;
        Some(state.to_string())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        let storage = local().ok_or("this browser keeps nothing for this page")?;
        match key {
            SESSION_KEY => set_session(&storage, value),
            ORGS_KEY => set_orgs(&storage, value),
            _ if key.starts_with(NOTES_KEY) => set_notes(&storage, value),
            _ => put(&storage, &full_key(key), value),
        }
    }

    fn remove(&self, key: &str) {
        let Some(storage) = local() else { return };
        match key {
            SESSION_KEY => remove_session(&storage),
            ORGS_KEY => drop(storage.remove_item(WEB_ORGS)),
            _ if key.starts_with(NOTES_KEY) => drop(storage.remove_item(WEB_NOTES)),
            _ => drop(storage.remove_item(&full_key(key))),
        }
    }

    fn shared(&self) -> Option<&dyn SharedStorage> {
        Some(self)
    }
}

#[wasm_bindgen]
extern "C" {
    type LockManager;
    #[wasm_bindgen(method, catch)]
    fn request(this: &LockManager, name: &str, granted: &Function) -> Result<Promise, JsValue>;
}

fn locks() -> Option<LockManager> {
    let navigator = Reflect::get(&js_sys::global(), &"navigator".into()).ok()?;
    let locks = Reflect::get(&navigator, &"locks".into()).ok()?;
    (!locks.is_undefined() && !locks.is_null()).then(|| locks.unchecked_into())
}

/// The browser keeps a lock until the promise of its callback settles, or
/// until the tab dies.
struct Held;

thread_local! {
    static HELD: RefCell<Option<Function>> = const { RefCell::new(None) };
}

impl Drop for Held {
    fn drop(&mut self) {
        give_back_turn();
    }
}

/// For the page to call when the core breaks: nothing is dropped then, and the
/// lock of a tab that stays open would leave every other one without renewing.
#[wasm_bindgen(js_name = giveBackTurn)]
pub fn give_back_turn() {
    if let Some(settle) = HELD.take() {
        let _ = settle.call0(&JsValue::UNDEFINED);
    }
}

fn nothing_to_hold() -> RefreshTurn {
    Box::new(()) as Box<dyn Any>
}

impl SharedStorage for LocalStorage {
    /// It may never come: the core gives up on it after a while
    /// (`Config::refresh_turn_wait`), and a turn granted after that goes back
    /// by itself.
    fn refresh_turn(&self) -> RefreshTurnFuture {
        Box::pin(async {
            // Web Locks only exist in a secure page. Without them the storage
            // is still read again before asking, which leaves only the exact
            // same instant, and for that the server gives a minute of grace.
            let Some(locks) = locks() else { return nothing_to_hold() };
            let (sender, turn) = tokio::sync::oneshot::channel::<RefreshTurn>();
            let sender = Rc::new(RefCell::new(Some(sender)));
            let granted = Closure::once_into_js({
                let sender = sender.clone();
                move || {
                    Promise::new(&mut |settle, _| {
                        if let Some(sender) = sender.borrow_mut().take() {
                            // If nobody waits any more it drops here, and the
                            // lock goes back at once.
                            HELD.set(Some(settle));
                            let _ = sender.send(Box::new(Held));
                        }
                    })
                }
            });
            let Ok(asked) = locks.request(LOCK, granted.unchecked_ref()) else { return nothing_to_hold() };
            spawn_local(async move {
                if JsFuture::from(asked).await.is_err() {
                    // Never granted (the page is going away): do not leave
                    // whoever waits hanging.
                    if let Some(sender) = sender.borrow_mut().take() {
                        let _ = sender.send(nothing_to_hold());
                    }
                }
            });
            turn.await.unwrap_or_else(|_| nothing_to_hold())
        })
    }
}
