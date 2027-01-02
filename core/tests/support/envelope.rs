//! The envelope of every answer, as the server writes it.

use serde_json::{json, Value};

/// Go leaves `data` out when it is empty (`omitempty`): answering `[]` instead
/// passes for a server that does not exist. An object is always written.
pub fn envelope(data: impl serde::Serialize) -> Value {
    match json!(data) {
        empty if empty == json!([]) || empty == json!(false) || empty == json!(0) || empty == json!("") || empty.is_null() => json!({ "success": true }),
        data => json!({ "success": true, "data": data }),
    }
}
