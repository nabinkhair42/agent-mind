use crate::Blocked;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Told(String),
    #[error(transparent)]
    Blocked(#[from] Blocked),
    #[error("The {0} command was not found on this computer.")]
    NoCommand(String),
    /// OpenCode knows this message id from another session. It took nothing, and only another id can help.
    #[error("OpenCode refused the follow-up (409). Send it again.")]
    IdTaken,
    /// VS Code can repeat a turn that ended with an error, such as used-up credit. Until somebody does, it starts
    /// nothing that waits there, so nothing was sent.
    #[error("The last turn ended with an error.")]
    LastTurnFailed,
    /// The session asks its person about the account first, so nothing was sent.
    #[error("This session was started with another Claude account.")]
    OtherAccount,
    /// OpenCode's server ended in the middle of a turn, and nobody has told the person yet. Nothing was sent.
    #[error("OpenCode's background server ended in the middle of a turn.")]
    CutOff,
    /// The person gave the turn that runs a mode that is not for the words of others. Nothing was sent.
    #[error("It waits for the end of the turn.")]
    Later,
    #[error("{0} does not say who is signed in.")]
    Unsaid(&'static str),
    /// The person removed its account from AgentMind. With another one nothing may be sent.
    #[error(transparent)]
    AccountRemoved(#[from] agentmind::accounts::Removed),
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
