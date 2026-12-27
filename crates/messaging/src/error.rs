//! What can go wrong between AgentMind and an agent.

use crate::Blocked;

/// Each case reads as the sentence that a person sees.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// In our own words, or in those of an agent.
    #[error("{0}")]
    Told(String),
    #[error(transparent)]
    Blocked(#[from] Blocked),
    #[error("The {0} command was not found on this computer.")]
    NoCommand(String),
    /// OpenCode knows this message id from another session. It took nothing, and only another id can help.
    #[error("OpenCode refused the follow-up (409). Send it again.")]
    IdTaken,
    /// The last turn of a chat in VS Code ended with an error that VS Code can repeat, such as used-up credit. Until
    /// somebody does that, it starts nothing that waits there, so nothing was sent.
    #[error("The last turn ended with an error.")]
    LastTurnFailed,
    /// The session asks its person about the account first, so nothing was sent.
    #[error("This session was started with another Claude account.")]
    OtherAccount,
    /// The person removed its account from AgentMind. With another one nothing may be sent.
    #[error(transparent)]
    AccountRemoved(#[from] agentmind::accounts::Removed),
    /// From the knowledge graph.
    #[error(transparent)]
    Graph(#[from] agentmind::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// An agent gave something else where a number belongs.
    #[error(transparent)]
    Number(#[from] std::num::ParseIntError),
    #[error(transparent)]
    Clock(#[from] std::time::SystemTimeError),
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
