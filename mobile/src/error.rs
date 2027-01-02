use cac_core::ApiError;

/// `cac_core::ApiError` for Kotlin and Swift. It is not exported as it is
/// because its `message` field collides with `Throwable.message` in the Kotlin
/// that UniFFI generates.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum CacError {
    /// No answer: no network, or it timed out.
    #[error("network: {reason}")]
    Network { reason: String },
    /// The session expired and could not be renewed.
    #[error("session-expired")]
    SessionExpired,
    /// The server said no. `code` is for the program, `phrase` for the reader.
    #[error("{phrase}")]
    Server { status: u16, code: String, phrase: String },
    #[error("storage: {reason}")]
    Storage { reason: String },
    /// Plain `http` without having asked for it.
    #[error("insecure-url")]
    InsecureUrl,
}

impl From<ApiError> for CacError {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::Network(reason) => CacError::Network { reason },
            ApiError::SessionExpired => CacError::SessionExpired,
            ApiError::Server { status, code, message } => CacError::Server { status, code, phrase: message },
            ApiError::Storage(reason) => CacError::Storage { reason },
        }
    }
}

impl CacError {
    pub(crate) fn into_core(self) -> ApiError {
        match self {
            CacError::Network { reason } => ApiError::Network(reason),
            CacError::SessionExpired => ApiError::SessionExpired,
            CacError::Server { status, code, phrase } => ApiError::Server { status, code, message: phrase },
            CacError::Storage { reason } => ApiError::Storage(reason),
            CacError::InsecureUrl => ApiError::Network("insecure-url".into()),
        }
    }
}
