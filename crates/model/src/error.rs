use thiserror::Error;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Every failure a screen can show. The text is what the user reads, so it holds no secrets, no
/// URL with a key and no type names.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("No connection to the server")]
    Offline,
    #[error("The server took too long to answer")]
    Timeout,
    #[error("The proxy refused the connection")]
    Proxy,
    #[error("The server's certificate is not trusted")]
    Certificate {
        /// SHA-256 of the certificate the server showed, so the user can choose to pin it.
        fingerprint: Option<String>,
    },
    #[error("The server refused the API key or login")]
    Unauthorized,
    #[error("Not found on the server")]
    NotFound,
    #[error("{message}")]
    Rejected {
        status: u16,
        /// The server's own validation messages when it sent some.
        message: String,
    },
    #[error("The server answered with something unexpected")]
    Unexpected { detail: String },
    #[error("The answer is too large")]
    TooLarge,
    #[error("Saved data could not be read or written")]
    Storage { detail: String },
    #[error("Saved credentials can no longer be read. Enter them again.")]
    SecretsLost,
    #[error("{0}")]
    Invalid(String),
    #[error("Cancelled")]
    Cancelled,
}

impl Error {
    /// Whether the same write may succeed later, which is what puts it in the offline queue.
    /// A timeout counts, although the server may have received the request: the queue marks such
    /// a write as uncertain.
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Offline | Self::Timeout | Self::Proxy)
            || matches!(self, Self::Rejected { status, .. } if matches!(status, 429 | 502..=504))
    }
}
