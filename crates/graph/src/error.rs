//! What can go wrong while the graph reads transcripts and stores them.

/// Each case reads as the sentence that a person sees. Every crate has such a type, with the cases of its own.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// In our own words.
    #[error("{0}")]
    Told(String),
    /// The transcript is read again later.
    #[error("git did not answer in time in this session's project")]
    GitSilent,
    #[error(transparent)]
    AccountRemoved(#[from] crate::accounts::Removed),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Res<T> = Result<T, Error>;

impl From<String> for Error {
    fn from(words: String) -> Self {
        Self::Told(words)
    }
}

impl From<&str> for Error {
    fn from(words: &str) -> Self {
        Self::Told(words.into())
    }
}
