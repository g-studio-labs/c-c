//! The calls module of the screen: one command that hands each intention to
//! the core (`CallAsk`) as it comes, and the engine the core uses to be in a
//! room, on top of `voice.rs`. Nothing is decided here.

use cac_core::{CallAsk, CallFailure, CallListsState, Core, ScreenSource, ScreenSources, VideoSource, VoiceEngine, VoiceFuture, VoiceState};
use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::core_bridge::CoreSlot;
use crate::voice;

pub const VOICE_EVENT: &str = "core://voice";
pub const LISTS_EVENT: &str = "core://calls";

/// The error goes out whole and not as its text: the screen looks its phrase
/// up by the code.
#[tauri::command]
pub async fn calls_ask(slot: State<'_, CoreSlot>, ask: CallAsk) -> Result<Value, CallFailure> {
    let core = slot.get().map_err(|message| CallFailure { code: message.clone(), status: 0, message })?.clone();
    core.ask_call(ask).await
}

/// What there is now, for a screen that starts listening late.
#[derive(Serialize)]
pub struct CallsView {
    voice: VoiceState,
    lists: CallListsState,
}

#[tauri::command]
pub fn calls_state(slot: State<'_, CoreSlot>) -> Result<CallsView, String> {
    let core = slot.get()?;
    Ok(CallsView { voice: core.voice().state(), lists: core.call_lists().state() })
}

/// Gives the core its engine, and the engine whoever hears it.
pub fn attach(core: &Core) {
    core.set_voice_engine(std::sync::Arc::new(TauriEngine));
    let core = core.clone();
    voice::listen(move |event| core.voice().engine_event(event));
}

struct TauriEngine;

impl VoiceEngine for TauriEngine {
    fn join(&self, url: String, token: String, noise_suppression: bool) -> VoiceFuture<Result<String, String>> {
        voice::set_noise_suppression(noise_suppression);
        let entry = voice::next_entry();
        Box::pin(voice::join(url, token, entry))
    }
    fn leave(&self) -> VoiceFuture<()> {
        Box::pin(voice::leave())
    }
    fn set_mic(&self, on: bool) {
        voice::set_mic(on);
    }
    fn set_deaf(&self, on: bool) {
        voice::set_deaf(on);
    }
    fn set_noise_suppression(&self, on: bool) {
        voice::set_noise_suppression(on);
    }
    fn set_camera(&self, on: bool) {
        voice::publish(VideoSource::Camera, on, None);
    }
    fn screen_sources(&self) -> ScreenSources {
        ScreenSources { screens: voice::screen_sources(), windows: Vec::new() }
    }
    fn share_screen(&self, source: Option<ScreenSource>) {
        voice::publish(VideoSource::Screen, true, source.map(|source| source.id));
    }
    fn stop_share(&self) {
        voice::publish(VideoSource::Screen, false, None);
    }
}
