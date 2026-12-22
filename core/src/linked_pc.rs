//! «Mi PC» (command-and-control-738): la conversación de una persona con las
//! sesiones de Claude de su computadora, y el QR con el que entra su teléfono.

use serde::Deserialize;
use serde_json::json;

use crate::error::ApiError;
use crate::pkce::pkce_pair;
use crate::session::{unwrap_data, AuthData, Session};
use crate::texts::{text, text_with, Locale};
use crate::Core;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PcSessionRow {
    pub session_id: String,
    pub name: String,
    #[serde(default)]
    pub topic: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct LinkedPc {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub listening: bool,
    #[serde(default)]
    pub sessions: Vec<PcSessionRow>,
    #[serde(default)]
    pub waiting: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PcMessage {
    pub id: String,
    #[serde(default)]
    pub from_pc: bool,
    pub body: String,
    #[serde(default)]
    pub session_name: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub created_at: String,
}

/// Lo que va bajo un mensaje: en qué está, y si toca elegir sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct PcNote {
    pub text: String,
    /// Se ofrece la lista de sesiones para que la persona elija.
    pub choose: bool,
}

/// El pie de un mensaje. `None` cuando no hay nada que decir.
pub fn pc_message_note(locale: Locale, message: &PcMessage) -> Option<PcNote> {
    if message.from_pc {
        return (!message.session_name.is_empty()).then(|| PcNote { text: message.session_name.clone(), choose: false });
    }
    let (key, choose) = match message.state.as_str() {
        "pending" => ("common:pc.pending", false),
        "choose" => ("common:pc.choose", true),
        "offered" => ("common:pc.offered", true),
        "taken" => ("common:pc.taken", false),
        "orphaned" => ("common:pc.orphaned", true),
        _ => return None,
    };
    Some(PcNote { text: text_with(locale, key, &[("session", &message.session_name)]), choose })
}

/// Si la PC escucha, y con cuántas sesiones.
pub fn pc_status_line(locale: Locale, pc: &LinkedPc) -> String {
    if !pc.listening {
        return text(locale, "common:pc.notListening");
    }
    let names: Vec<&str> = pc.sessions.iter().map(|s| s.name.as_str()).collect();
    text_with(locale, "common:pc.listening", &[("sessions", &names.join(", "))])
}

/// Lo que dice un QR de «Conectar esta PC»: `cac-link:<pc>:<código>`.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct PcQr {
    pub pc_id: String,
    pub code: String,
}

impl std::fmt::Debug for PcQr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PcQr").field("pc_id", &self.pc_id).finish_non_exhaustive()
    }
}

/// `None` para cualquier otra cosa: un QR ajeno no lleva a ninguna parte. El
/// servidor no viaja en el QR, así que no puede mandar el teléfono a otro.
pub fn parse_pc_qr(scanned: &str) -> Option<PcQr> {
    let (pc_id, code) = scanned.trim().strip_prefix("cac-link:")?.split_once(':')?;
    let plain = |s: &str, max: usize| !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    (plain(pc_id, 36) && plain(code, 64)).then(|| PcQr { pc_id: pc_id.into(), code: code.into() })
}

/// Lo que el teléfono enseña antes de entrar: a qué cuenta y a qué PC, y el
/// número que la computadora tiene que mostrar igual.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PcClaim {
    pub pc_id: String,
    pub pc_name: String,
    pub account: String,
    pub check: String,
}

/// Un intento de entrar por QR. El código y el verificador no salen de aquí.
pub struct PcLinkAttempt {
    pub claim: PcClaim,
    code: String,
    verifier: String,
}

/// El QR recién hecho, para el escritorio.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PcLinkTicket {
    pub link_id: String,
    pub qr: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PcLinkState {
    pub status: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub check: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PcPhone {
    pub id: String,
    pub device_name: String,
}

/// El acceso de una máquina recién conectada: se guarda en su llavero.
#[derive(Deserialize)]
pub struct PcAccess {
    pub pc: LinkedPc,
    pub token: String,
}

fn refused(status: u16, code: &str) -> ApiError {
    ApiError::Server { status, code: code.into(), message: code.into() }
}

/// Un id que va en una ruta. Lo que no lo parezca no se pide.
fn segment(id: &str) -> Result<&str, ApiError> {
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        Ok(id)
    } else {
        Err(refused(404, "pc-not-found"))
    }
}

impl Core {
    /// Si el servidor tiene «Mi PC»: las apps pueden salir antes que él. Va sin
    /// sesión, así que un 401 ya dice que la ruta está. Sin respuesta clara es
    /// un error, no un «no»: quien pregunta se queda con lo que sabía.
    pub async fn has_linked_pc(&self) -> Result<bool, ApiError> {
        match self.request("GET", "/api/v1/linked-pc", None, false).await?.status {
            404 => Ok(false),
            200 | 401 | 403 => Ok(true),
            status => Err(refused(status, "unknown")),
        }
    }

    pub async fn linked_pcs(&self) -> Result<Vec<LinkedPc>, ApiError> {
        self.get_list("/api/v1/linked-pc").await
    }

    pub async fn pc_messages(&self, pc_id: &str) -> Result<Vec<PcMessage>, ApiError> {
        self.get_list(&format!("/api/v1/linked-pc/{}/messages", segment(pc_id)?)).await
    }

    pub async fn send_to_pc(&self, pc_id: &str, body: &str, session_id: Option<&str>) -> Result<(), ApiError> {
        let body = json!({ "body": body, "sessionId": session_id.unwrap_or_default() });
        self.call_ok("POST", &format!("/api/v1/linked-pc/{}/messages", segment(pc_id)?), Some(body)).await
    }

    pub async fn assign_pc_message(&self, pc_id: &str, message_id: &str, session_id: &str) -> Result<(), ApiError> {
        let path = format!("/api/v1/linked-pc/{}/messages/{}/assign", segment(pc_id)?, segment(message_id)?);
        self.call_ok("POST", &path, Some(json!({ "sessionId": session_id }))).await
    }

    pub async fn disconnect_pc(&self, pc_id: &str) -> Result<(), ApiError> {
        self.call_ok("DELETE", &format!("/api/v1/linked-pc/{}", segment(pc_id)?), None).await
    }

    /// Sólo el escritorio: crea o renueva el acceso de esta máquina.
    pub async fn connect_pc(&self, name: &str, os: &str) -> Result<PcAccess, ApiError> {
        self.call("POST", "/api/v1/linked-pc", Some(json!({ "name": name, "os": os }))).await
    }

    pub async fn create_pc_link(&self, pc_id: &str) -> Result<PcLinkTicket, ApiError> {
        self.call("POST", &format!("/api/v1/linked-pc/{}/links", segment(pc_id)?), None).await
    }

    pub async fn pc_link_state(&self, pc_id: &str, link_id: &str) -> Result<PcLinkState, ApiError> {
        self.get(&format!("/api/v1/linked-pc/{}/links/{}", segment(pc_id)?, segment(link_id)?)).await
    }

    pub async fn decide_pc_link(&self, pc_id: &str, link_id: &str, allow: bool) -> Result<(), ApiError> {
        let verb = if allow { "confirm" } else { "reject" };
        let path = format!("/api/v1/linked-pc/{}/links/{}/{verb}", segment(pc_id)?, segment(link_id)?);
        self.call_ok("POST", &path, None).await
    }

    pub async fn pc_phones(&self, pc_id: &str) -> Result<Vec<PcPhone>, ApiError> {
        self.get_list(&format!("/api/v1/linked-pc/{}/phones", segment(pc_id)?)).await
    }

    pub async fn revoke_pc_phone(&self, pc_id: &str, phone_id: &str) -> Result<(), ApiError> {
        self.call_ok("DELETE", &format!("/api/v1/linked-pc/{}/phones/{}", segment(pc_id)?, segment(phone_id)?), None).await
    }

    /// El teléfono sin sesión reclama el código. Con sesión no entra por aquí:
    /// un QR nunca cambia la cuenta que ya está dentro.
    pub async fn claim_pc_link(&self, qr: &PcQr, device_name: &str, os: &str) -> Result<PcLinkAttempt, ApiError> {
        if self.session().is_some() {
            return Err(refused(409, "already-signed-in"));
        }
        let (verifier, challenge) = pkce_pair();
        let body = json!({ "code": qr.code, "codeChallenge": challenge, "deviceName": device_name, "deviceOs": os });
        let reply = self.request("POST", "/api/v1/auth/pc-link/claim", Some(body.to_string()), false).await?;
        Ok(PcLinkAttempt { claim: unwrap_data(&reply)?, code: qr.code.clone(), verifier })
    }

    /// `Ok(None)` mientras la computadora no confirme. Al confirmar, entra.
    pub async fn finish_pc_link(&self, attempt: &PcLinkAttempt) -> Result<Option<Session>, ApiError> {
        let body = json!({ "code": attempt.code, "codeVerifier": attempt.verifier });
        let reply = self.request("POST", "/api/v1/auth/pc-link/token", Some(body.to_string()), false).await?;
        if reply.status == 202 {
            return Ok(None);
        }
        let data: AuthData = unwrap_data::<AuthData>(&reply)?;
        // Alguien entró mientras tanto: no se le pisa.
        if self.session().is_some() {
            return Err(refused(409, "already-signed-in"));
        }
        self.sign_in(data.session.clone(), data.access_token, data.refresh_token)?;
        Ok(Some(data.session))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_cac_link_is_a_pc_qr() {
        let qr = parse_pc_qr(" cac-link:0a1b-2c:Abc_-9 ").expect("a good one");
        assert_eq!((qr.pc_id.as_str(), qr.code.as_str()), ("0a1b-2c", "Abc_-9"));
        for bad in [
            "https://evil.example/cac-link:a:b",
            "cac-link:a",
            "cac-link::b",
            "cac-link:a:",
            "cac-link:../x:b",
            "cac-link:a:b:c",
            "cac-link:a:b?server=evil.example",
        ] {
            assert!(parse_pc_qr(bad).is_none(), "{bad}");
        }
        assert!(!format!("{qr:?}").contains("Abc"), "the code gets printed");
    }

    #[test]
    fn a_message_says_where_it_stands_and_when_to_choose() {
        let mut message = PcMessage {
            id: "m".into(), from_pc: false, body: "hola".into(), session_name: "backend".into(),
            state: String::new(), created_at: String::new(),
        };
        for (state, choose) in [("pending", false), ("choose", true), ("offered", true), ("taken", false), ("orphaned", true)] {
            message.state = state.into();
            let note = pc_message_note(Locale::Es, &message).unwrap_or_else(|| panic!("{state}"));
            assert_eq!(note.choose, choose, "{state}");
            assert!(!note.text.contains("common:") && !note.text.contains("{{"), "{}", note.text);
        }
        message.state = "answered".into();
        assert!(pc_message_note(Locale::Es, &message).is_none());
        message.from_pc = true;
        assert_eq!(pc_message_note(Locale::Es, &message).unwrap().text, "backend");
    }

    #[test]
    fn an_id_cannot_walk_to_another_route() {
        assert!(segment("../auth/tokens").is_err());
        assert!(segment("").is_err());
        assert!(segment("0a-1b").is_ok());
    }
}
