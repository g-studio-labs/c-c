//! Levantar una tarjeta en cac cuando algo se rompe (`lib/file-crash.ts`).
//!
//! Un fallo no siempre tira la pantalla: abrir una tarea que no carga dejaba
//! un callejón sin motivo, sin código y sin rastro, y un reporte de cliente
//! estuvo una semana sin aterrizar en ningún tablero. El fichado sale aquí y
//! lo usa quien no pudo cargar algo.

use serde_json::json;

use crate::Core;
use crate::voice_report::signature;

/// Command and control → App → tasks. La lista no tiene canal, así que nada
/// de lo que se levante aquí llega a un cliente, que es lo que importa: una
/// traza es justo lo que no puede salir.
pub const CRASH_LIST: &str = "ca0bfd49-0909-43eb-8135-bc8ecd0f282c";

/// Cómo fue el fichado de una tarjeta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum Filed {
    /// No se intentó: sin sesión, o en una compilación de desarrollo.
    #[default]
    No,
    Filing,
    Done,
    Failed,
}

impl Filed {
    /// La frase que lo dice (`common:crash.*`).
    pub fn key(self) -> &'static str {
        match self {
            Filed::No => "common:crash.noSession",
            Filed::Filing => "common:crash.filing",
            Filed::Done => "common:crash.filed",
            Filed::Failed => "common:crash.failed",
        }
    }
}

/// Lo que se levanta: título, cuerpo y la clave que hace que veinte clics
/// sean una tarjeta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashCard {
    pub title: String,
    pub description: String,
    pub key: String,
}

/// La tarjeta de un detalle que no cargó. La clave sale del **motivo** y
/// nunca del id de lo que falló: si mañana fallan cuarenta por lo mismo, eso
/// es un problema, no cuarenta.
pub fn open_failed_card(reason: &str, id: &str) -> CrashCard {
    CrashCard {
        title: format!("No abre una tarjeta: {reason}"),
        description: ["**El detalle de un item no cargó.**".to_string(), String::new(), format!("Motivo del servidor: `{reason}`"), format!("Item: `{id}`"), "Origen: app nativa".to_string()].join("\n"),
        key: signature(&format!("detail-failed: {reason}")),
    }
}

/// El cuerpo que se manda al servidor.
pub(crate) fn payload(card: &CrashCard) -> serde_json::Value {
    json!({
        "title": card.title.chars().take(200).collect::<String>(),
        "description": card.description,
        "priority": "high",
        // Cinturón y tirantes: decirlo impide que vincular la lista algún día
        // convierta las trazas en algo que lee un cliente.
        "visibility": "internal",
        "idempotencyKey": card.key,
    })
}

impl Core {
    /// Ficha la tarjeta. Sin sesión no hay con qué, y en desarrollo esto
    /// ensuciaría el tablero de verdad con fallos que alguien provoca a
    /// propósito. Reportar un fallo no puede causar otro: si no sale, se dice
    /// y ya.
    pub async fn file_crash(&self, card: &CrashCard) -> Filed {
        if cfg!(debug_assertions) || self.access_token().is_none() {
            return Filed::No;
        }
        match self.call_ok("POST", &format!("/api/v1/task-lists/{CRASH_LIST}/tasks"), Some(payload(card))).await {
            Ok(()) => Filed::Done,
            Err(_) => Filed::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El mismo motivo es la misma tarjeta, venga del item que venga, y la
    /// tarjeta es interna y de prioridad alta.
    ///
    /// Roturas que atrapa: meter el id en la clave (cuarenta tarjetas por un
    /// mismo fallo); perder `visibility: internal`; una clave distinta a la
    /// de la web para el mismo motivo.
    #[test]
    fn the_same_reason_is_one_card_whatever_the_item() {
        let one = open_failed_card("not-found", "task-1");
        let other = open_failed_card("not-found", "task-2");
        assert_eq!(one.key, other.key);
        assert_ne!(one.key, open_failed_card("forbidden", "task-1").key);
        assert_eq!(one.key, signature("detail-failed: not-found"));
        let body = payload(&one);
        assert_eq!(body["visibility"], "internal");
        assert_eq!(body["priority"], "high");
        assert_eq!(body["idempotencyKey"], one.key.as_str());
        assert!(one.description.contains("`task-1`") && one.description.contains("`not-found`"));
    }

    #[test]
    fn a_long_title_is_cut_for_the_server() {
        let card = CrashCard { title: "x".repeat(500), description: String::new(), key: "k".into() };
        assert_eq!(payload(&card)["title"].as_str().unwrap().chars().count(), 200);
    }

    /// Cada resultado tiene su frase.
    #[test]
    fn every_outcome_has_its_line() {
        let keys: Vec<_> = [Filed::No, Filed::Filing, Filed::Done, Filed::Failed].iter().map(|filed| filed.key()).collect();
        assert_eq!(keys.len(), 4);
        for key in keys {
            assert!(!crate::texts::text(crate::texts::Locale::Es, key).is_empty() && crate::texts::text(crate::texts::Locale::Es, key) != key, "{key}");
        }
    }
}
