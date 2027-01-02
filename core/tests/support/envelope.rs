//! The envelope of every answer, as the server writes it.

use serde_json::{json, Value};

/// Go leaves `data` out when it is empty (`omitempty`): answering `[]` instead
/// passes for a server that does not exist. An object is always written.
pub fn envelope(data: &Value) -> Value {
    if [json!([]), json!(false), json!(0), json!(""), Value::Null].contains(data) {
        return json!({ "success": true });
    }
    json!({ "success": true, "data": data })
}
