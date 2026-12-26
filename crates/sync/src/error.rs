//! What can go wrong between two computers of a team.

use crate::Link;
use tokio::time::error::Elapsed;

/// Each case reads as the sentence that a person sees.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// In our own words.
    #[error("{0}")]
    Told(String),
    /// Another computer cannot be asked, and `why` is the sentence for it.
    #[error("{why}")]
    Cut { link: Link, why: String },
    /// The request may have arrived, so another try has to be the same request.
    #[error("{0} It is safe to try again.")]
    Unsure(String),
    /// Why `Team::join` failed, when the text says all that a person needs.
    #[error("{0}")]
    Whole(String),
    /// The other computer was silent for too long.
    #[error(transparent)]
    Late(#[from] Elapsed),
    /// A file of this computer.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// From the network, the graph or a library. Nobody tells these apart.
    #[error(transparent)]
    Other(Box<dyn std::error::Error + Send + Sync>),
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

macro_rules! other {
    ($($error:ty),* $(,)?) => {
        $(impl From<$error> for Error {
            fn from(error: $error) -> Self {
                Self::Other(Box::new(error))
            }
        })*
    };
}

other!(
    iroh::KeyParsingError,
    iroh::endpoint::BindError,
    iroh::endpoint::ConnectError,
    iroh::endpoint::ConnectingError,
    iroh::endpoint::ConnectionError,
    iroh::endpoint::ReadExactError,
    iroh::endpoint::VarIntBoundsExceeded,
    iroh::endpoint::WriteError,
    rusqlite::Error,
    serde_json::Error,
    swarm_discovery::SpawnError,
    swarm_discovery::TxtAttributeError,
    tokio::task::JoinError,
);
