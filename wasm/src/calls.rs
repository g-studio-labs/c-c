//! The calls: what the page asks, what it reads, and the engine it lends.
//!
//! The microphone, the camera, the screen and the connection to the room are
//! the browser's, so the engine is an object of the page. It is told what to
//! do here, and it tells what happened through `callEvent`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use cac_core::{CallAsk, CallFailure, CallListsState, Config, Core, ScreenSource, ScreenSources, Storage, VoiceEngine, VoiceEvent, VoiceFuture, VoiceState};
use js_sys::Function;
use send_wrapper::SendWrapper;
use wasm_bindgen::prelude::*;

use crate::events::Forward;
use crate::{from_js, to_js, CacCore};

#[wasm_bindgen(typescript_custom_section)]
const CALL_ENGINE: &str = r#"
/** What the browser does for a call. Going in is with the microphone closed: the core opens it. */
export interface CallEngine {
  /** Answers one's identity in the room; fails with an `Error` whose message is the code. */
  join(url: string, token: string, noise: boolean): Promise<string>;
  leave(): Promise<void>;
  setMic(on: boolean): void;
  setDeaf(on: boolean): void;
  setNoiseSuppression(on: boolean): void;
  setCamera(on: boolean): void;
  shareScreen(): void;
  stopShare(): void;
}
"#;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "CallEngine")]
    pub type CallEngine;

    #[wasm_bindgen(method, catch)]
    async fn join(this: &CallEngine, url: String, token: String, noise: bool) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, catch)]
    async fn leave(this: &CallEngine) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(method, js_name = setMic)]
    fn set_mic(this: &CallEngine, on: bool);
    #[wasm_bindgen(method, js_name = setDeaf)]
    fn set_deaf(this: &CallEngine, on: bool);
    #[wasm_bindgen(method, js_name = setNoiseSuppression)]
    fn set_noise_suppression(this: &CallEngine, on: bool);
    #[wasm_bindgen(method, js_name = setCamera)]
    fn set_camera(this: &CallEngine, on: bool);
    #[wasm_bindgen(method, js_name = shareScreen)]
    fn share_screen(this: &CallEngine);
    #[wasm_bindgen(method, js_name = stopShare)]
    fn stop_share(this: &CallEngine);
}

struct PageEngine(SendWrapper<Rc<CallEngine>>);

/// A future of the page where the core asks for one that may change threads:
/// here there is only one.
struct Here<T>(SendWrapper<Pin<Box<dyn Future<Output = T>>>>);

impl<T> Future for Here<T> {
    type Output = T;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        self.0.as_mut().poll(cx)
    }
}

fn later<T: 'static>(work: impl Future<Output = T> + 'static) -> VoiceFuture<T> {
    Box::pin(Here(SendWrapper::new(Box::pin(work))))
}

fn said(error: JsValue) -> String {
    match error.dyn_ref::<js_sys::Error>() {
        Some(error) => String::from(error.message()),
        None => error.as_string().unwrap_or_else(|| "voice-connect".into()),
    }
}

impl VoiceEngine for PageEngine {
    fn join(&self, url: String, token: String, noise: bool) -> VoiceFuture<Result<String, String>> {
        let engine = Rc::clone(&self.0);
        later(async move { engine.join(url, token, noise).await.map(|me| me.as_string().unwrap_or_default()).map_err(said) })
    }
    fn leave(&self) -> VoiceFuture<()> {
        let engine = Rc::clone(&self.0);
        later(async move {
            let _ = engine.leave().await;
        })
    }
    fn set_mic(&self, on: bool) {
        self.0.set_mic(on);
    }
    fn set_deaf(&self, on: bool) {
        self.0.set_deaf(on);
    }
    fn set_noise_suppression(&self, on: bool) {
        self.0.set_noise_suppression(on);
    }
    /// The browser fetches only what is on screen on its own.
    fn watch_video(&self, _: bool) {}
    fn set_camera(&self, on: bool) {
        self.0.set_camera(on);
    }
    /// The dialog of the browser chooses.
    fn screen_sources(&self) -> ScreenSources {
        ScreenSources::default()
    }
    fn share_screen(&self, _: Option<ScreenSource>) {
        self.0.share_screen();
    }
    fn stop_share(&self) {
        self.0.stop_share();
    }
}

/// What a page that must not keep anything keeps: nothing past itself.
#[derive(Default)]
struct Forgetful(Mutex<HashMap<String, String>>);

impl Storage for Forgetful {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().ok()?.get(key).cloned()
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.lock().map_err(|error| error.to_string())?.insert(key.into(), value.into());
        Ok(())
    }
    fn remove(&self, key: &str) {
        if let Ok(mut kept) = self.0.lock() {
            kept.remove(key);
        }
    }
}

/// As `js_error`, of something asked of a call.
fn refused(failure: CallFailure) -> JsValue {
    let error = js_sys::Error::new(&failure.message);
    for (key, value) in [("code", JsValue::from(failure.code)), ("status", JsValue::from(failure.status))] {
        let _ = js_sys::Reflect::set(&error, &key.into(), &value);
    }
    error.into()
}

#[wasm_bindgen]
impl CacCore {
    /// A core for someone from outside: nobody's session, and nothing of this
    /// browser's read or written. Whoever has an account and opens an
    /// invitation is, in that page, a guest.
    pub fn guest(base_url: String, #[wasm_bindgen(unchecked_param_type = "(event: CoreEvent) => void")] on_event: Function) -> Result<CacCore, JsValue> {
        let slot = Rc::new(RefCell::new(None));
        let listener = Arc::new(Forward::new(on_event, Rc::clone(&slot)));
        let mut config = Config::new(base_url);
        config.client = Some("web".into());
        let core = Core::new(config, Arc::new(Forgetful::default()), listener).map_err(crate::js_error)?;
        *slot.borrow_mut() = Some(core.clone());
        // Nothing of other tabs concerns it.
        Ok(CacCore { core, slot, on_storage: Closure::new(|_| {}) })
    }

    /// The engine of this page. The same one for the whole page.
    #[wasm_bindgen(js_name = setCallEngine)]
    pub fn set_call_engine(&self, engine: CallEngine) {
        self.core.set_voice_engine(Arc::new(PageEngine(SendWrapper::new(Rc::new(engine)))));
    }

    /// What the engine heard in the room.
    #[wasm_bindgen(js_name = callEvent)]
    pub fn call_event(&self, #[wasm_bindgen(unchecked_param_type = "VoiceEvent")] event: JsValue) -> Result<(), JsValue> {
        self.core.voice().engine_event(from_js::<VoiceEvent>(event)?);
        Ok(())
    }

    #[wasm_bindgen(js_name = askCall)]
    pub async fn ask_call(&self, #[wasm_bindgen(unchecked_param_type = "CallAsk")] ask: JsValue) -> Result<JsValue, JsValue> {
        self.core.ask_call(from_js::<CallAsk>(ask)?).await.map(|answer| to_js(&answer)).map_err(refused)
    }

    #[wasm_bindgen(unchecked_return_type = "VoiceState")]
    pub fn voice(&self) -> JsValue {
        to_js::<VoiceState>(&self.core.voice().state())
    }

    #[wasm_bindgen(js_name = callLists, unchecked_return_type = "CallListsState")]
    pub fn call_lists(&self) -> JsValue {
        to_js::<CallListsState>(&self.core.call_lists().state())
    }
}
