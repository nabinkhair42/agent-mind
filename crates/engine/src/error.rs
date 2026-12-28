/// Each case reads as the sentence that a person sees.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// In our own words.
    #[error("{0}")]
    Told(String),
    #[error(transparent)]
    Graph(#[from] agentmind::Error),
    #[error(transparent)]
    Messaging(#[from] agentmind_messaging::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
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
