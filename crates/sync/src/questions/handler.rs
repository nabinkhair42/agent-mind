//! What a computer answers to its team. The engine does the work.

use super::NOT_ACCEPTED;
use crate::files::Opened;
use agentmind::attached::Attached;
use agentmind::live::{Answer, Live as Picture};
use agentmind::models::{Choice, Model, Pick};
use agentmind::modes::Modes;
use agentmind::steps::{Output, Step};
use agentmind::store::Does;
use agentmind::team::Peer;
use agentmind::usage::{Breakdown, Limit};
use agentmind_changes::{Diff, FileChange, Scope};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;
use tokio::sync::watch;

/// The bytes of pictures, and None for one that is gone.
pub type Pictures = Result<Vec<Option<Vec<u8>>>, String>;

/// What one computer can do right now.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Live {
    /// Running sessions only.
    pub sessions: Vec<LiveSession>,
    /// Project folders a new task may start in.
    pub folders: Vec<String>,
    /// The name of the project in each of the folders. A computer with an older AgentMind names none.
    #[serde(default)]
    pub projects: Vec<String>,
    /// Agents installed on the computer.
    pub agents: Vec<String>,
    /// It can list the files of a project and move follow-ups in its queue. An older AgentMind cannot, and would only hang
    /// up when it is asked.
    #[serde(default)]
    pub lists_and_moves: bool,
    /// The agents whose finished sessions go on when a follow-up comes. An older AgentMind keeps it until somebody opens
    /// the session.
    #[serde(default)]
    pub goes_on: Vec<String>,
    /// The agents that nobody there has asked yet, because AgentMind has just started, and those that do not answer. That the
    /// other lists do not name them or their sessions means nothing then. An older AgentMind does not say.
    #[serde(default)]
    pub looks: Vec<String>,
    /// Finished sessions of these agents that only the person there can go on with.
    #[serde(default)]
    pub refuses: Vec<String>,
    /// Finished sessions of these agents that nobody can go on with, under the sentence that says why.
    #[serde(default)]
    pub stuck: BTreeMap<String, Vec<String>>,
    /// Finished sessions of the other agents that a computer of the same person can go on with.
    #[serde(default)]
    pub again: Vec<String>,
    /// Its sessions that work in a linked worktree, each with the branch there. None is a commit without a branch.
    #[serde(default)]
    pub worktrees: BTreeMap<String, Option<String>>,
    /// The agents with which a computer of the same person can start a task there, beside Claude Code and Codex. An older
    /// AgentMind starts only these two.
    #[serde(default)]
    pub starts: Vec<String>,
    /// It lists models, and takes the choice of one for a new task. An older AgentMind would ignore the choice.
    #[serde(default)]
    pub chooses: bool,
    /// It tells which models a session can go on with, and takes the choice of one with a follow-up. An older AgentMind
    /// would send the words without it.
    #[serde(default)]
    pub switches: bool,
    /// It takes the choice of a mode from the computer that asks: it calls that one its own. An older AgentMind would leave
    /// the mode out.
    #[serde(default)]
    pub modes: bool,
    /// What is chosen for the next messages of its sessions, also of finished ones. Only the person's own computers hear it
    /// and can change it. None also from an older AgentMind.
    #[serde(default)]
    pub choices: Option<Choices>,
    /// It tells what its agents do and did, step by step. An older AgentMind cannot, and would only hang up when asked.
    #[serde(default)]
    pub tells_steps: bool,
    /// It tells what stands in the context window of a session. An older AgentMind would only hang up when asked.
    #[serde(default)]
    pub tells_context: bool,
    /// It takes the files that go with a message, and shows the pictures of its own ones. An older AgentMind cannot.
    #[serde(default)]
    pub takes_files: bool,
    /// Its sessions answer questions. An older AgentMind would only hang up.
    #[serde(default)]
    pub answers: bool,
    /// Another agent can go on with a session of it, for a computer of the same person. An older AgentMind would only hang
    /// up.
    #[serde(default)]
    pub hands_over: bool,
    /// How much of its subscriptions is used. Only the person's own computers hear it.
    #[serde(default)]
    pub limits: Vec<Limit>,
    /// The requests from the computer that asks that went into a running turn there, and that the agent has not read yet.
    /// None from an older AgentMind, where everything from another computer waits for the end of the turn.
    #[serde(default)]
    pub joined: Option<Vec<String>>,
    /// The sessions whose agent does not answer there, so nobody knows what they do. An older AgentMind leaves them out.
    #[serde(default)]
    pub unknown: Vec<String>,
    /// The version of its AgentMind. One from before 0.2 says none.
    #[serde(default)]
    pub version: String,
}

/// See `Live::choices`.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choices {
    /// Grows with each change, so that whoever changed something knows whether this has it already.
    pub at: i64,
    /// By the ids of `LiveSession`.
    pub all: Vec<(String, Pick)>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveSession {
    pub agent: String,
    /// The graph's node id without its `session:` prefix, as everywhere in this crate.
    pub session: String,
    /// None when the agent does not say.
    pub busy: Option<bool>,
    /// When this run of the session began, in seconds since 1970. None when the agent or an older AgentMind does not say.
    pub started_at: Option<i64>,
    /// What the session waits for the user to do.
    pub needs_you: Option<String>,
    pub can_send: bool,
    /// Why `can_send` is false, as a sentence for the user.
    pub blocked: Option<String>,
    /// Why its follow-ups wait although it is free. An older AgentMind does not say.
    #[serde(default)]
    pub paused: Option<Paused>,
    /// A follow-up can go into its running turn. Only for the person at its own computer, so it is never sent.
    #[serde(skip)]
    pub joins: bool,
    /// What it does and still has to do. An older AgentMind does not say.
    #[serde(default)]
    pub does: Does,
    /// A stop was asked for, and nothing says yet that the turn ended. For an older AgentMind it simply works.
    #[serde(default)]
    pub stopping: bool,
    /// The turn went on after a stop, and what is known about it.
    #[serde(default)]
    pub still: Option<String>,
    /// Its turn can be stopped from another device of its person, and its questions answered. An older AgentMind does not
    /// say, and then the page finds out.
    #[serde(default)]
    pub stops: bool,
    #[serde(default)]
    pub answers: bool,
    /// The commands that go on in the background, each in a few words. An older AgentMind does not say.
    #[serde(default)]
    pub behind: Vec<String>,
}

impl LiveSession {
    /// Whether it is at it, or waits for its person in the middle of it.
    pub fn works(&self) -> bool {
        self.busy == Some(true) || self.needs_you.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paused {
    /// `stopped`, `error` or `credit`.
    pub why: String,
    /// When there is credit again, in seconds since 1970, if the agent said it.
    pub until: Option<i64>,
}

/// The files that a session changed, and what was compared to find them.
pub struct Changed {
    pub folder: PathBuf,
    pub scope: Scope,
    pub files: Vec<FileChange>,
}

/// What a computer knows about one message beyond its text, so that the line above it can be there. Nobody stores it.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Work {
    /// The graph's id of the message there.
    pub message: String,
    pub worked: bool,
    /// The title of what it thought, for how many milliseconds, and whether there is more to read.
    pub thought: Option<(String, Option<i64>, bool)>,
    /// It was the last one of a turn, which took so many seconds.
    pub ended: bool,
    pub seconds: Option<i64>,
}

/// What the app does with requests from teammates. An `Err` must mean nothing was started.
/// Called on a thread that may block. The defaults refuse everything.
pub trait Handler: Send + Sync + 'static {
    /// Whether the person here called that computer their own too.
    fn trusts(&self, _peer: &Peer) -> bool {
        false
    }
    /// Queues a follow-up and returns its queue id. Keep the sender's id with it, so that it ends with a removal.
    fn follow_up(&self, _session: &str, _text: &str, _choice: &Choice, _sender: &Peer) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Starts a task and returns the new session id. `folder` and `agent` are ones `live` listed.
    fn new_task(
        &self,
        _agent: &str,
        _folder: &str,
        _text: &str,
        _choice: &Choice,
        _sender: &Peer,
    ) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Has another agent go on with the work of a session, in the folder of that one, and returns the new session id. Only
    /// asked for a computer that this one `trusts`.
    fn go_on(
        &self,
        _session: &str,
        _agent: &str,
        _text: &str,
        _choice: &Choice,
        _sender: &Peer,
    ) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The models that one of the agents `live` listed offers for a new task.
    fn models(&self, _agent: &str) -> Result<Vec<Model>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The models that a follow-up can choose from for one session, or why it can choose none.
    fn session_models(&self, _session: &str) -> Result<Vec<Model>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The mode of one session, and those that a follow-up can choose. Only asked for a computer that this one `trusts`.
    fn session_modes(&self, _session: &str) -> Result<Modes, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The modes that a new task of an agent can begin in, for an agent whose modes are not the same everywhere.
    fn task_modes(&self, _agent: &str) -> Result<Modes, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// See `Ask::Choose`. Returns `Choices::at` after it. Only asked for a computer that this one `trusts`.
    fn choose(&self, _session: &str, _pick: Pick, _on: bool, _ago: u64, _sender: &Peer) -> Result<i64, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Ends one turn, by the name that a picture from `follow` gave it, and never another one.
    fn stop(&self, _session: &str, _turn: &str) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Answers what a picture from `follow` said that the agent asks. Only asked for a computer that this one `trusts`.
    fn permit(&self, _session: &str, _id: &str, _answer: &Answer) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    fn live(&self) -> Live {
        Live::default()
    }
    /// The app finds the folder of one of its own sessions; a teammate never names a folder.
    fn changed_files(&self, _session: &str, _scope: &Scope) -> Result<Changed, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// `file` is one of those in `changed`, which `changed_files` returned.
    fn diff(&self, _changed: &Changed, _file: &FileChange) -> Result<Diff, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What a session or a sub-agent of this computer does, each time that changes, until the receiver is dropped. This id
    /// and those below are the graph's, and only this computer's own may be found.
    fn follow(&self, _id: &str) -> Result<watch::Receiver<Picture>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What the agent did before a message. None when its transcript is gone or was rewritten.
    fn steps(&self, _message: &str) -> Result<Option<Vec<Step>>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What came back from one step of a session or a sub-agent, by the agent's own id of it.
    fn output(&self, _id: &str, _step: &str) -> Result<Option<Output>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What stands in the context window of a session. None when its transcript is gone or has no numbers.
    fn context(&self, _session: &str) -> Result<Option<Breakdown>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What a session of this computer says to a question of another session, or why it does not. Can take two minutes.
    fn answer(&self, _session: &str, _question: &str) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// About a page of the messages of a session or a sub-agent, from one on.
    fn work(&self, _id: &str, _from: &str) -> Result<Vec<Work>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Whether a file that a teammate offers still has to come, or why it is not taken.
    fn wants(&self, _file: &Attached, _sender: &Peer) -> Result<bool, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Keeps such a file, for a message that comes after it.
    fn take(&self, _file: &Attached, _bytes: &[u8], _sender: &Peer) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The pictures that a person sent with a message, and None for one that is gone.
    fn pictures(&self, _message: &str) -> Pictures {
        Err(NOT_ACCEPTED.into())
    }
    /// The same for what came back from one step, by the ids of `output`.
    fn step_pictures(&self, _id: &str, _step: &str) -> Pictures {
        Err(NOT_ACCEPTED.into())
    }
    /// The files below a session's folder, like `files`. Here and in the next two, a computer that it does not trust gets
    /// only what is shared with a team.
    fn session_files(&self, _session: &str, _sender: &Peer) -> Result<Vec<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What a text in the file `from`, or in the session when that is empty, names: the path of a file below the folder.
    fn find_file(&self, _session: &str, _from: &str, _path: &str, _sender: &Peer) -> Result<Option<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    fn open_file(
        &self,
        _session: &str,
        _path: &str,
        _known: Option<(SystemTime, u64)>,
        _sender: &Peer,
    ) -> Result<Opened, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What became of a follow-up from this teammate, by the id that `follow_up` returned.
    fn fate(&self, _queued: &str, _sender: &Peer) -> Fate {
        Fate::Waits
    }
    /// Files in a project's folder. `folder` is one `live` listed.
    fn files(&self, _folder: &str) -> Result<Vec<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Gives a follow-up from this teammate another place among its own that wait here. Both are ids that `follow_up`
    /// returned; without `before` it goes last.
    fn move_follow_up(&self, _queued: &str, _before: Option<&str>, _sender: &Peer) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The requests that a teammate took and whose end the app wants to know.
    fn unanswered(&self, _computer: &str) -> Vec<String> {
        Vec::new()
    }
    fn ended(&self, _computer: &str, _request: &str, _fate: Fate) {}
}

impl Handler for () {}

/// What became of a follow-up on the computer that has the session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Fate {
    Waits,
    /// The agent has it for its running turn, and reads it after its present step. It travels in `Live::joined`, because an
    /// older AgentMind would understand nothing of an answer with it.
    #[serde(skip)]
    Joined,
    /// The agent has it.
    Sent,
    /// A sentence says why the agent does not.
    Failed(String),
    /// It is not in the queue there any more.
    Gone,
}
