//! Registrar una decisión (`DecisionForm.tsx`): el mismo formulario desde el
//! documento, desde una tarea y desde un mensaje.
//!
//! Lo escrito es lo mismo en los tres sitios; lo que cambia es la procedencia,
//! y ésa no la escribe nadie: la pone quien llama (`origin`). El registro sólo
//! crece, así que lo único que se valida aquí es que haya un título.

use serde_json::{json, Value};

use crate::docs::{kind_segment, Docs};
use crate::error::ApiError;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DecisionDraft {
    pub title: String,
    pub body: String,
    pub tag: String,
}

impl DecisionDraft {
    /// Si ya se puede registrar: un título, y nada más.
    pub fn is_ready(&self) -> bool {
        !self.title.trim().is_empty()
    }

    /// Lo que viaja, recortado. 
    pub fn payload(&self) -> Result<Value, ApiError> {
        if !self.is_ready() {
            return Err(ApiError::Server { status: 0, code: "empty-title".into(), message: "A decision needs a title".into() });
        }
        Ok(json!({ "title": self.title.trim(), "body": self.body.trim(), "tag": self.tag.trim() }))
    }

    /// Con su procedencia: `doc`, o `message` con el mensaje y el canal.
    pub fn payload_from(&self, origin: &str, message: Option<(&str, &str)>) -> Result<Value, ApiError> {
        let mut payload = self.payload()?;
        payload["origin"] = json!(origin);
        if let Some((message_id, channel_id)) = message {
            payload["originMessageId"] = json!(message_id);
            payload["originChannelId"] = json!(channel_id);
        }
        Ok(payload)
    }
}

impl Docs {
    /// La decisión, escrita en el documento abierto («se decidió aquí»).
    pub async fn record_decision(&self, draft: &DecisionDraft) -> Result<(), ApiError> {
        let target = self.state().target.ok_or_else(|| ApiError::Server { status: 0, code: "no-doc".into(), message: "No document is open".into() })?;
        let payload = draft.payload_from("doc", None)?;
        let path = format!("/api/v1/docs/{}/{}/decisions", kind_segment(target.kind), target.id);
        self.core.call_ok("POST", &path, Some(payload)).await?;
        self.refresh().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(title: &str, body: &str, tag: &str) -> DecisionDraft {
        DecisionDraft { title: title.into(), body: body.into(), tag: tag.into() }
    }

    #[test]
    fn a_decision_needs_a_title_and_nothing_else() {
        assert!(!draft("  ", "porque sí", "x").is_ready());
        assert!(draft("Sin colas", "", "").is_ready());
        assert!(draft("  ", "", "").payload().is_err());
    }

    #[test]
    fn the_payload_is_trimmed() {
        let payload = draft("  Sin colas ", " por simple\n", " arquitectura ").payload().unwrap();
        assert_eq!(payload["title"], "Sin colas");
        assert_eq!(payload["body"], "por simple");
        assert_eq!(payload["tag"], "arquitectura");
    }

    #[test]
    fn the_origin_is_set_by_the_caller_and_a_message_carries_where_from() {
        let from_doc = draft("a", "", "").payload_from("doc", None).unwrap();
        assert_eq!(from_doc["origin"], "doc");
        assert!(from_doc.get("originMessageId").is_none());
        let from_message = draft("a", "", "").payload_from("message", Some(("m1", "s1"))).unwrap();
        assert_eq!(from_message["origin"], "message");
        assert_eq!(from_message["originMessageId"], "m1");
        assert_eq!(from_message["originChannelId"], "s1");
        // Lo escrito no puede pisar la procedencia.
        assert!(draft("", "", "").payload_from("doc", None).is_err());
    }
}
