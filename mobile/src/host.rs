//! What the phone implements: where secrets live and who hears about changes.
//!
//! Every method returns a `Result` even when there is nothing to answer. With
//! a plain return type UniFFI panics when Kotlin or Swift throws, and that
//! panic would land in the middle of whatever the core was doing.

use std::sync::OnceLock;

use crate::error::CacError;

use cac_core::{ConnectionState, MyWorkState, OrgsState, ServerEvent, Session, TreeState, SESSION_KEY};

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

/// Something changed. Calls arrive on any thread and can overtake each other,
/// so do not paint what they bring: read `CacCore.workspace()` again, on the
/// main thread.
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

/// What the core sees of the phone. One that fails loses that one call and
/// nothing else.
/// «Entrar de nuevo» cuando la sesión guardada no se va a poder leer nunca:
/// la borra. Sólo a petición de la persona.
#[uniffi::export]
pub fn forget_stored_session(storage: Box<dyn SecureStorage>) -> Result<(), CacError> {
    storage.remove(SESSION_KEY.into()).map_err(|error| CacError::Storage { reason: error.to_string() })
}

pub(crate) struct Host {
    pub storage: Box<dyn SecureStorage>,
    pub listener: Box<dyn CoreListener>,
    /// Por qué no se pudo leer la sesión: no es lo mismo que no tenerla.
    pub unreadable: OnceLock<String>,
}

impl cac_core::Storage for Host {
    fn get(&self, key: &str) -> Option<String> {
        self.storage.get(key.into()).unwrap_or_else(|error| {
            if key == SESSION_KEY {
                let _ = self.unreadable.set(error.to_string());
            }
            None
        })
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.storage.set(key.into(), value.into()).map_err(|error| error.to_string())
    }
    fn remove(&self, key: &str) {
        let _ = self.storage.remove(key.into());
    }
}

impl cac_core::Listener for Host {
    fn session_changed(&self, session: Option<Session>) {
        let _ = self.listener.session_changed(session);
    }
    fn orgs_changed(&self, state: OrgsState) {
        let _ = self.listener.orgs_changed(state);
    }
    fn tree_changed(&self, state: TreeState) {
        let _ = self.listener.tree_changed(state);
    }
    fn my_work_changed(&self, state: MyWorkState) {
        let _ = self.listener.my_work_changed(state);
    }
    fn connection_changed(&self, state: ConnectionState) {
        let _ = self.listener.connection_changed(state);
    }
    fn server_event(&self, event: ServerEvent) {
        let _ = self.listener.server_event(event);
    }
}
