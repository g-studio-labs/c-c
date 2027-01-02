//! Communication, the bell and «Por atender»: one way in for all of it. What can
//! be asked for is `cac_core::comms_page::CommsAction`.

use cac_core::comms_page::CommsAction;
use wasm_bindgen::prelude::*;

use crate::{from_js, js_error, to_js, CacCore};

#[wasm_bindgen]
impl CacCore {
    /// Answers what only matters to whoever asked; the rest comes as
    /// `CoreEvent`.
    #[wasm_bindgen(unchecked_return_type = "unknown")]
    pub async fn comms(&self, #[wasm_bindgen(unchecked_param_type = "CommsAction")] action: JsValue) -> Result<JsValue, JsValue> {
        self.core.comms_action(from_js::<CommsAction>(action)?).await.map(|answer| to_js(&answer)).map_err(js_error)
    }
}
