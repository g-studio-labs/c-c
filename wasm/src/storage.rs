//! Where the core keeps things in a browser, and the turn between tabs.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use cac_core::{RefreshTurn, RefreshTurnFuture, SharedStorage, Storage};
use js_sys::{Function, Promise, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{spawn_local, JsFuture};

/// Apart from what the web app itself keeps in the same place.
const PREFIX: &str = "cac-core:";

const LOCK: &str = "cac-core:refresh";

pub fn full_key(key: &str) -> String {
    format!("{PREFIX}{key}")
}

/// `localStorage`: the same for every tab of this origin.
pub struct LocalStorage;

fn local() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

impl Storage for LocalStorage {
    fn get(&self, key: &str) -> Option<String> {
        local()?.get_item(&full_key(key)).ok()?
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        let storage = local().ok_or("this browser keeps nothing for this page")?;
        storage.set_item(&full_key(key), value).map_err(|_| "this browser has no room left for this page".into())
    }

    fn remove(&self, key: &str) {
        if let Some(storage) = local() {
            let _ = storage.remove_item(&full_key(key));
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
struct Held(Function);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.call0(&JsValue::UNDEFINED);
    }
}

fn nothing_to_hold() -> RefreshTurn {
    Box::new(()) as Box<dyn Any>
}

impl SharedStorage for LocalStorage {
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
                            let _ = sender.send(Box::new(Held(settle)));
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
