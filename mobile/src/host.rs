//! What the phone implements: where secrets live and who hears about changes.
//!
//! Every method returns a `Result` even when there is nothing to answer. With
//! a plain return type UniFFI panics when Kotlin or Swift throws, and that
//! panic would land in the middle of whatever the core was doing.

use cac_core::{ConnectionState, MyWorkState, OrgsState, ServerEvent, Session, TreeState};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum HostError {
    #[error("{reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for HostError {
    // The exception's own text is dropped: one thrown while storing the
    // session could quote it, and this text can reach a screen or a log.
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        HostError::Failed { reason: "the platform threw an exception".into() }
    }
}

/// Keystore on Android, Keychain on iOS. What goes in includes the refresh
/// token: encrypted, out of backups, never logged.
///
/// `set` returns once the value is on disk. A refresh token is single use: if
/// the app dies after `set` and comes back with the previous one, the server
/// takes it for stolen and signs the person out everywhere.
#[uniffi::export(callback_interface)]
pub trait SecureStorage: Send + Sync {
    fn get(&self, key: String) -> Result<Option<String>, HostError>;
    fn set(&self, key: String, value: String) -> Result<(), HostError>;
    fn remove(&self, key: String) -> Result<(), HostError>;
}

/// Each call brings the whole state, not a difference: paint it as it comes.
/// Calls arrive on any thread; hop to the main one before touching the screen.
#[uniffi::export(callback_interface)]
pub trait CoreListener: Send + Sync {
    /// `None`: nobody is signed in. It also fires when a token is renewed, with
    /// the same person: compare the id before reloading anything.
    fn session_changed(&self, session: Option<Session>) -> Result<(), HostError>;
    fn orgs_changed(&self, state: OrgsState) -> Result<(), HostError>;
    fn tree_changed(&self, state: TreeState) -> Result<(), HostError>;
    fn my_work_changed(&self, state: MyWorkState) -> Result<(), HostError>;
    fn connection_changed(&self, state: ConnectionState) -> Result<(), HostError>;
    /// The core already applied it to its own state; it is passed on for what
    /// belongs to the platform.
    fn server_event(&self, event: ServerEvent) -> Result<(), HostError>;
}

pub(crate) struct StorageBridge(pub Box<dyn SecureStorage>);

impl cac_core::Storage for StorageBridge {
    fn get(&self, key: &str) -> Option<String> {
        self.0.get(key.into()).ok().flatten()
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.set(key.into(), value.into()).map_err(|error| error.to_string())
    }
    fn remove(&self, key: &str) {
        let _ = self.0.remove(key.into());
    }
}

/// A listener that fails loses that notice and nothing else.
pub(crate) struct ListenerBridge(pub Box<dyn CoreListener>);

impl cac_core::Listener for ListenerBridge {
    fn session_changed(&self, session: Option<Session>) {
        let _ = self.0.session_changed(session);
    }
    fn orgs_changed(&self, state: OrgsState) {
        let _ = self.0.orgs_changed(state);
    }
    fn tree_changed(&self, state: TreeState) {
        let _ = self.0.tree_changed(state);
    }
    fn my_work_changed(&self, state: MyWorkState) {
        let _ = self.0.my_work_changed(state);
    }
    fn connection_changed(&self, state: ConnectionState) {
        let _ = self.0.connection_changed(state);
    }
    fn server_event(&self, event: ServerEvent) {
        let _ = self.0.server_event(event);
    }
}
