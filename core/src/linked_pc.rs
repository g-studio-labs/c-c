//! «Mi PC» (command-and-control-738), the computer's side: give this machine its
//! access, show the QR a phone signs in with, and take it away again.

use serde::Deserialize;
use serde_json::json;

use crate::error::ApiError;
use crate::Core;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LinkedPc {
    pub id: String,
    pub name: String,
}

/// A fresh QR.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PcLinkTicket {
    pub link_id: String,
    pub qr: String,
}

/// Where a QR stands: `waiting`, `claimed`, `confirmed`, `done`, `rejected` or
/// `expired`. `check` is the number the phone shows too.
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
    /// RFC 3339; what tells apart two phones with the same name.
    #[serde(default)]
    pub linked_at: String,
}

/// The access of a machine that just connected: it goes to its keychain.
#[derive(Deserialize)]
pub struct PcAccess {
    pub pc: LinkedPc,
    pub token: String,
}

fn refused(status: u16, code: &str) -> ApiError {
    ApiError::Server { status, code: code.into(), message: code.into() }
}

/// An id that goes into a path. Anything else is never requested.
fn segment(id: &str) -> Result<&str, ApiError> {
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        Ok(id)
    } else {
        Err(refused(404, "pc-not-found"))
    }
}

impl Core {
    /// Whether the server has «Mi PC»: the apps may ship before it does. Asked
    /// without a session, so a 401 already says the route is there. No clear
    /// answer is an error, not a «no»: the caller keeps what it knew.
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

    /// Creates or renews this machine's access; the previous one stops working.
    pub async fn connect_pc(&self, name: &str, os: &str) -> Result<PcAccess, ApiError> {
        self.call("POST", "/api/v1/linked-pc", Some(json!({ "name": name, "os": os }))).await
    }

    pub async fn disconnect_pc(&self, pc_id: &str) -> Result<(), ApiError> {
        self.call_ok("DELETE", &format!("/api/v1/linked-pc/{}", segment(pc_id)?), None).await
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
}
