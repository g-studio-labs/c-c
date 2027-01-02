//! `cac-core` for the web app: the same logic as the native ones, compiled to
//! WebAssembly.
//!
//! Nothing is decided here. The page sends intentions and paints the state
//! that comes back through `CoreEvent`, whole each time. The TypeScript types
//! come out of the Rust ones (`tsify`); none is written by hand.

pub mod comms;
pub mod events;
pub mod storage;

use std::rc::Rc;
use std::sync::Arc;

use cac_core::{ApiError, Config, ConnectionState, Core, MyWorkState, OrgsState, Session, WorkLens, WorkScope};
use js_sys::{Function, Reflect};
use serde::de::DeserializeOwned;
use serde::Serialize;
use tsify::Tsify;
use wasm_bindgen::prelude::*;
use web_sys::StorageEvent;

use events::{CoreSlot, Forward, SessionView};
use storage::{is_session, LocalStorage};

/// What the server answered. An error status is an answer too.
#[derive(Serialize, Tsify)]
pub struct ReplyView {
    pub status: u16,
    pub body: String,
}

pub(crate) fn to_js<T: Serialize>(value: &T) -> JsValue {
    // As `JSON.parse` would give it: plain objects, and `null` for nothing.
    value.serialize(&serde_wasm_bindgen::Serializer::json_compatible()).unwrap_or(JsValue::NULL)
}

pub(crate) fn from_js<T: DeserializeOwned>(value: JsValue) -> Result<T, JsValue> {
    serde_wasm_bindgen::from_value(value).map_err(|error| js_sys::Error::new(&error.to_string()).into())
}

/// An `Error` with the `code` to tell cases apart and the `status`, besides
/// the phrase to read.
pub(crate) fn js_error(error: ApiError) -> JsValue {
    let (code, status) = match &error {
        ApiError::Network(_) => ("network-error", 0),
        ApiError::SessionExpired => ("session-expired", 401),
        ApiError::Server { code, status, .. } => (code.as_str(), *status),
        ApiError::Storage(_) => ("storage", 0),
    };
    let thrown = js_sys::Error::new(&error.to_string());
    let _ = Reflect::set(&thrown, &"code".into(), &code.into());
    let _ = Reflect::set(&thrown, &"status".into(), &status.into());
    thrown.into()
}

/// The core of this tab. One per page.
#[wasm_bindgen]
pub struct CacCore {
    pub(crate) core: Core,
    slot: CoreSlot,
    on_storage: Closure<dyn FnMut(StorageEvent)>,
}

#[wasm_bindgen]
impl CacCore {
    /// Starts with the session that was stored, if any, also the one of the web
    /// app before the core: `session()` answers right away, before the first
    /// paint.
    #[wasm_bindgen(constructor)]
    pub fn new(
        #[wasm_bindgen(js_name = baseUrl)] base_url: String,
        #[wasm_bindgen(js_name = onEvent, unchecked_param_type = "(event: CoreEvent) => void")] on_event: Function,
    ) -> Result<CacCore, JsValue> {
        console_error_panic_hook::set_once();
        let window = web_sys::window().ok_or_else(|| js_sys::Error::new("the core needs a window"))?;
        let mut config = Config::for_page(base_url);
        config.client = Some("web".into());
        let slot = CoreSlot::default();
        let core = Core::new(config, Arc::new(LocalStorage), Arc::new(Forward::new(on_event, Rc::clone(&slot)))).map_err(js_error)?;
        *slot.borrow_mut() = Some(core.clone());

        // It only sounds in the *other* tabs: one of them renewed, came in or
        // left. A `null` key is the whole storage being emptied.
        let on_storage = Closure::<dyn FnMut(StorageEvent)>::new({
            let core = core.clone();
            move |event: StorageEvent| {
                if is_session(event.key().as_deref()) {
                    core.follow_storage();
                }
            }
        });
        window.add_event_listener_with_callback("storage", on_storage.as_ref().unchecked_ref())?;
        Ok(Self { core, slot, on_storage })
    }

    #[wasm_bindgen(unchecked_return_type = "SessionView")]
    pub fn session(&self) -> JsValue {
        to_js(&SessionView::of(&self.core))
    }

    #[wasm_bindgen(unchecked_return_type = "Session")]
    pub async fn login(&self, username: String, password: String) -> Result<JsValue, JsValue> {
        self.core.login(&username, &password).await.map(|session| to_js(&session)).map_err(js_error)
    }

    /// Someone came in some other way: an invitation, a changed password.
    #[wasm_bindgen(js_name = signIn)]
    pub fn sign_in(
        &self,
        #[wasm_bindgen(unchecked_param_type = "Session")] session: JsValue,
        #[wasm_bindgen(js_name = accessToken)] access_token: String,
        #[wasm_bindgen(js_name = refreshToken)] refresh_token: String,
    ) -> Result<(), JsValue> {
        self.core.sign_in(from_js(session)?, access_token, refresh_token).map_err(js_error)
    }

    #[wasm_bindgen(js_name = updateSession)]
    pub fn update_session(&self, #[wasm_bindgen(unchecked_param_type = "Session")] session: JsValue) -> Result<(), JsValue> {
        self.core.update_session(from_js::<Session>(session)?).map_err(js_error)
    }

    /// Asks again who is in.
    #[wasm_bindgen(unchecked_return_type = "Session")]
    pub async fn me(&self) -> Result<JsValue, JsValue> {
        self.core.me().await.map(|session| to_js(&session)).map_err(js_error)
    }

    /// A new access token, for whoever was refused one outside the core (an
    /// upload): `refused` is that one. `undefined` if there is none to give,
    /// also when it was of someone who is not in any more.
    pub async fn refresh(&self, refused: String) -> Option<String> {
        self.core.refresh_refused_token(&refused).await
    }

    pub async fn logout(&self) {
        self.core.logout().await;
    }

    /// Any call to the server, with the session on and renewed if it expired.
    /// It is what lets each store move to the core on its own.
    #[wasm_bindgen(unchecked_return_type = "ReplyView")]
    pub async fn request(&self, method: String, path: String, body: Option<String>, auth: bool) -> Result<JsValue, JsValue> {
        let reply = self.core.request(&method, &path, body, auth).await.map_err(js_error)?;
        Ok(to_js(&ReplyView { status: reply.status, body: reply.body }))
    }

    /// Opens the event stream and brings what someone who is in needs.
    #[wasm_bindgen(js_name = openWorkspace)]
    pub async fn open_workspace(&self) {
        self.core.open_workspace().await;
    }

    #[wasm_bindgen(js_name = startStream)]
    pub fn start_stream(&self) {
        self.core.stream().start();
    }

    #[wasm_bindgen(js_name = stopStream)]
    pub fn stop_stream(&self) {
        self.core.stream().stop();
    }

    #[wasm_bindgen(unchecked_return_type = "ConnectionState")]
    pub fn connection(&self) -> JsValue {
        to_js::<ConnectionState>(&self.core.stream().state())
    }

    #[wasm_bindgen(unchecked_return_type = "OrgsState")]
    pub fn orgs(&self) -> JsValue {
        to_js::<OrgsState>(&self.core.orgs().state())
    }

    #[wasm_bindgen(js_name = loadOrgs)]
    pub async fn load_orgs(&self) {
        self.core.orgs().load().await;
    }

    /// Only which one is being looked at: whoever calls it brings what they
    /// show of it. `false` if it is not one of theirs, as far as is known.
    #[wasm_bindgen(js_name = setCurrentOrg)]
    pub fn set_current_org(&self, #[wasm_bindgen(js_name = orgId)] org_id: String) -> bool {
        self.core.orgs().set_current(&org_id)
    }

    /// The same, and brings everything the core keeps of it. `false` if it is
    /// not one of theirs, or something half written is holding it back.
    #[wasm_bindgen(js_name = switchOrg)]
    pub async fn switch_org(&self, #[wasm_bindgen(js_name = orgId)] org_id: String) -> bool {
        self.core.switch_org(&org_id).await
    }

    #[wasm_bindgen(js_name = myWork, unchecked_return_type = "MyWorkState")]
    pub fn my_work(&self) -> JsValue {
        to_js::<MyWorkState>(&self.core.my_work().state())
    }

    #[wasm_bindgen(js_name = loadMyWork)]
    pub async fn load_my_work(&self, #[wasm_bindgen(js_name = orgId)] org_id: Option<String>) {
        self.core.my_work().load(org_id).await;
    }

    /// Only if what is there does not answer the question already.
    #[wasm_bindgen(js_name = ensureMyWork)]
    pub async fn ensure_my_work(&self, #[wasm_bindgen(js_name = orgId)] org_id: Option<String>) {
        self.core.my_work().ensure_loaded(org_id).await;
    }

    #[wasm_bindgen(js_name = setMyWorkLens)]
    pub fn set_my_work_lens(&self, #[wasm_bindgen(unchecked_param_type = "WorkLens")] lens: JsValue) -> Result<(), JsValue> {
        self.core.my_work().set_lens(from_js::<WorkLens>(lens)?);
        Ok(())
    }

    #[wasm_bindgen(js_name = setMyWorkIncludeClosed)]
    pub fn set_my_work_include_closed(&self, on: bool) {
        self.core.my_work().set_include_closed(on);
    }

    #[wasm_bindgen(js_name = setMyWorkScope)]
    pub fn set_my_work_scope(&self, #[wasm_bindgen(unchecked_param_type = "WorkScope | null")] scope: JsValue) -> Result<(), JsValue> {
        self.core.my_work().set_scope(from_js::<Option<WorkScope>>(scope)?);
        Ok(())
    }

    #[wasm_bindgen(js_name = setWatching)]
    pub async fn set_watching(&self, #[wasm_bindgen(js_name = taskId)] task_id: String, on: bool) -> Result<(), JsValue> {
        self.core.my_work().set_watching(&task_id, on).await.map_err(js_error)
    }

    #[wasm_bindgen(js_name = forgetTask)]
    pub fn forget_task(&self, #[wasm_bindgen(js_name = taskId)] task_id: String) {
        self.core.my_work().forget(&task_id);
    }

    /// Paints a new due date before the server answers; gives back the one
    /// there was, to undo it.
    #[wasm_bindgen(js_name = setDueLocal)]
    pub fn set_due_local(&self, #[wasm_bindgen(js_name = taskId)] task_id: String, #[wasm_bindgen(js_name = dueAt)] due_at: Option<String>) -> Option<String> {
        self.core.my_work().set_due_local(&task_id, due_at)
    }

    /// Today's brief comes in the state of my work.
    #[wasm_bindgen(js_name = loadBrief)]
    pub async fn load_brief(&self) {
        self.core.my_work().load_brief().await;
    }

    #[wasm_bindgen(js_name = markBriefSeen)]
    pub async fn mark_brief_seen(&self, day: String) -> Result<(), JsValue> {
        self.core.my_work().mark_brief_seen(&day).await.map_err(js_error)
    }
}

impl Drop for CacCore {
    fn drop(&mut self) {
        if let Some(window) = web_sys::window() {
            let _ = window.remove_event_listener_with_callback("storage", self.on_storage.as_ref().unchecked_ref());
        }
        self.core.stream().stop();
        self.slot.borrow_mut().take();
    }
}
