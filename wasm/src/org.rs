//! Organizations and the account: every intention goes through one door
//! (`OrgAsk`, in the core), and the state comes back as `CoreEvent`.

use cac_core::org_asks::AskError;
use cac_core::{InvitationsState, OrgAsk, OrgSkillsState, UsersState};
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
    #[wasm_bindgen(js_name = askOrg, unchecked_return_type = "unknown")]
    pub async fn ask_org(&self, #[wasm_bindgen(unchecked_param_type = "OrgAsk")] ask: JsValue) -> Result<JsValue, JsValue> {
        self.core.ask_org(from_js::<OrgAsk>(ask)?).await.map(|answer| to_js(&answer)).map_err(thrown)
    }

    #[wasm_bindgen(unchecked_return_type = "UsersState")]
    pub fn users(&self) -> JsValue {
        to_js::<UsersState>(&self.core.users().state())
    }

    #[wasm_bindgen(unchecked_return_type = "InvitationsState")]
    pub fn invitations(&self) -> JsValue {
        to_js::<InvitationsState>(&self.core.orgs().invitations())
    }

    #[wasm_bindgen(js_name = orgSkills, unchecked_return_type = "OrgSkillsState")]
    pub fn org_skills(&self) -> JsValue {
        to_js::<OrgSkillsState>(&self.core.org_skills().state())
    }
}
