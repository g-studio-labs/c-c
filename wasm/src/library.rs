//! Documents and notes, for the page: one way to ask, and the state back.

use cac_core::{LibraryAnswer, LibraryAsk, LibraryChange};
use wasm_bindgen::prelude::*;

use crate::{from_js, to_js, CacCore};

#[wasm_bindgen]
impl CacCore {
    /// It never throws for what the server says: that comes in `error`, along
    /// with the state it left.
    #[wasm_bindgen(js_name = libraryAsk, unchecked_return_type = "LibraryAnswer")]
    pub async fn library_ask(&self, #[wasm_bindgen(unchecked_param_type = "LibraryAsk")] ask: JsValue) -> Result<JsValue, JsValue> {
        // Before waiting for anything: it is for whoever is in now.
        let library = self.core.library();
        let answer: LibraryAnswer = library.ask(from_js::<LibraryAsk>(ask)?).await;
        Ok(to_js(&answer))
    }

    #[wasm_bindgen(unchecked_return_type = "LibraryChange[]")]
    pub fn library(&self) -> JsValue {
        to_js::<Vec<LibraryChange>>(&self.core.library().state())
    }
}
