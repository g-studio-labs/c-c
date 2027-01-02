//! The tasks module of the page: every intention goes through one door
//! (`TaskAsk`, in the core), and the state comes back as `CoreEvent`.

use cac_core::{ActivityView, AskError, TaskAsk};
use js_sys::Reflect;
use wasm_bindgen::prelude::*;

use crate::{from_js, to_js, CacCore};

fn thrown(error: AskError) -> JsValue {
    let said = js_sys::Error::new(&error.message);
    let _ = Reflect::set(&said, &"code".into(), &error.code.into());
    let _ = Reflect::set(&said, &"status".into(), &error.status.into());
    said.into()
}

#[wasm_bindgen]
impl CacCore {
    /// What it answers depends on what is asked; most answer `null`.
    #[wasm_bindgen(js_name = askTasks, unchecked_return_type = "unknown")]
    pub async fn ask_tasks(&self, #[wasm_bindgen(unchecked_param_type = "TaskAsk")] ask: JsValue) -> Result<JsValue, JsValue> {
        self.core.ask(from_js::<TaskAsk>(ask)?).await.map(|answer| to_js(&answer)).map_err(thrown)
    }

    /// What there is now of each piece, for whoever starts listening late.
    #[wasm_bindgen(js_name = tree, unchecked_return_type = "TreeState")]
    pub fn tree(&self) -> JsValue {
        to_js(&self.core.tree().state())
    }

    #[wasm_bindgen(js_name = openList, unchecked_return_type = "OpenListState")]
    pub fn open_list(&self) -> JsValue {
        to_js(&self.core.open_list().state())
    }

    #[wasm_bindgen(js_name = task, unchecked_return_type = "TaskState")]
    pub fn task(&self) -> JsValue {
        to_js(&self.core.tasks().state())
    }

    #[wasm_bindgen(js_name = activity, unchecked_return_type = "ActivityView | null")]
    pub fn activity(&self) -> JsValue {
        to_js(&self.core.activity().state().map(ActivityView::from))
    }
}
