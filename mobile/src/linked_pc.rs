//! «Mi PC» for the phone. The rules are in `cac_core::linked_pc`.

use std::sync::Arc;

use cac_core::{LinkedPc, Locale, PcClaim, PcMessage, PcNote, PcQr, Session};

use crate::{CacCore, CacError};

/// A scan that claimed its QR and waits for the computer to say yes. The code
/// and the verifier stay on this side.
#[derive(uniffi::Object)]
pub struct PendingPcLink {
    attempt: Arc<cac_core::PcLinkAttempt>,
}

#[uniffi::export]
impl PendingPcLink {
    /// What to show before the person goes on.
    pub fn claim(&self) -> PcClaim {
        self.attempt.claim.clone()
    }
}

#[uniffi::export]
pub fn parse_pc_qr(scanned: String) -> Option<PcQr> {
    cac_core::parse_pc_qr(&scanned)
}

#[uniffi::export]
pub fn pc_message_note(locale: Locale, message: PcMessage) -> Option<PcNote> {
    cac_core::pc_message_note(locale, &message)
}

#[uniffi::export]
pub fn pc_status_line(locale: Locale, pc: LinkedPc) -> String {
    cac_core::pc_status_line(locale, &pc)
}

#[uniffi::export]
impl CacCore {
    pub async fn has_linked_pc(&self) -> Result<bool, CacError> {
        self.run(|core| async move { Ok(core.has_linked_pc().await?) }).await
    }

    pub async fn linked_pcs(&self) -> Result<Vec<LinkedPc>, CacError> {
        self.run(|core| async move { Ok(core.linked_pcs().await?) }).await
    }

    pub async fn pc_messages(&self, pc_id: String) -> Result<Vec<PcMessage>, CacError> {
        self.run(|core| async move { Ok(core.pc_messages(&pc_id).await?) }).await
    }

    pub async fn send_to_pc(&self, pc_id: String, body: String, session_id: Option<String>) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.send_to_pc(&pc_id, &body, session_id.as_deref()).await?) }).await
    }

    pub async fn assign_pc_message(&self, pc_id: String, message_id: String, session_id: String) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.assign_pc_message(&pc_id, &message_id, &session_id).await?) }).await
    }

    pub async fn disconnect_pc(&self, pc_id: String) -> Result<(), CacError> {
        self.run(|core| async move { Ok(core.disconnect_pc(&pc_id).await?) }).await
    }

    pub async fn claim_pc_link(&self, qr: PcQr, device_name: String) -> Result<Arc<PendingPcLink>, CacError> {
        let os = if cfg!(target_os = "ios") { "ios" } else { "android" };
        self.run(move |core| async move {
            let attempt = core.claim_pc_link(&qr, &device_name, os).await?;
            Ok(Arc::new(PendingPcLink { attempt: Arc::new(attempt) }))
        })
        .await
    }

    /// `None` while the computer has not answered; a session once it says yes.
    pub async fn finish_pc_link(&self, pending: Arc<PendingPcLink>) -> Result<Option<Session>, CacError> {
        let attempt = pending.attempt.clone();
        self.run(|core| async move { Ok(core.finish_pc_link(&attempt).await?) }).await
    }
}
