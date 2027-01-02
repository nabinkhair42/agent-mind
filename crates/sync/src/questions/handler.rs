use super::{Deed, How, NOT_ACCEPTED};
use crate::files::{Counted, Edit, Opened, Saved, Stamp};
use crate::shells::{Grid, Printed, Program};
use agentmind::accounts::Login;
use agentmind::attached::Attached;
use agentmind::background::Task;
use agentmind::live::{Answer, Doing, Live as Picture};
use agentmind::models::{Choice, Model, Pick};
use agentmind::modes::Modes;
use agentmind::steps::{Output, Step};
use agentmind::store::{Act, Does, Lead, SessionMark, Wish};
use agentmind::suggested::{Plan, Told};
use agentmind::team::Peer;
use agentmind::usage::{Breakdown, Limit};
use agentmind_changes::{Around, Diff, FileChange, Scope};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;
use tokio::sync::watch;

/// None for one that is gone.
pub type Pictures = Result<Vec<Option<Vec<u8>>>, String>;

/// What an agent runs beside its work, the latest first, and what was printed by those that were asked for.
pub type Behind = Vec<(Task, Option<Output>)>;

/// The session that began one, by its id on its own device. `on` is that device, when it is not the one that says it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Began {
    pub by: String,
    #[serde(default)]
    pub on: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Live {
    /// Running sessions only.
    pub sessions: Vec<LiveSession>,
    /// Project folders a new task may start in.
    pub folders: Vec<String>,
    /// The name of the project in each of the folders. A computer with an older AgentMind names none.
    #[serde(default)]
    pub projects: Vec<String>,
    pub agents: Vec<String>,
    /// The files of a project, and follow-ups in its queue. An older AgentMind would only hang up when it is asked.
    #[serde(default)]
    pub lists_and_moves: bool,
    /// Agents whose finished sessions go on with a follow-up. An older AgentMind keeps it until the session is opened.
    #[serde(default)]
    pub goes_on: Vec<String>,
    /// The agents that nobody there has asked yet, because AgentMind has just started, and those that do not answer. That the
    /// other lists do not name them or their sessions means nothing then. An older AgentMind does not say.
    #[serde(default)]
    pub looks: Vec<String>,
    /// Finished sessions that only the person there can go on with. An AgentMind before 0.9.0 says it to a device that it does
    /// not call its own, and so it is with all below that name such a version.
    #[serde(default)]
    pub refuses: Vec<String>,
    /// Finished sessions of these agents that nobody can go on with, under the sentence that says why.
    #[serde(default)]
    pub stuck: BTreeMap<String, Vec<String>>,
    /// Finished sessions of the other agents that another computer can go on with.
    #[serde(default)]
    pub again: Vec<String>,
    /// Its sessions that work in a linked worktree, each with the branch there. None is a commit without a branch.
    #[serde(default)]
    pub worktrees: BTreeMap<String, Option<String>>,
    /// Its sessions that another session began, by their ids there. An older AgentMind does not say it.
    #[serde(default)]
    pub began: BTreeMap<String, Began>,
    /// The agents with which another computer can start a task there, beside Claude Code and Codex when `agents` has
    /// them. One before 0.9.2 refuses these two until they had a session there, and never names them here.
    #[serde(default)]
    pub starts: Vec<String>,
    /// It lists models, and takes the choice of one for a new task. An older AgentMind would ignore the choice.
    #[serde(default)]
    pub chooses: bool,
    /// The same for a session and a follow-up. An older AgentMind would send the words without the choice.
    #[serde(default)]
    pub switches: bool,
    /// It takes a mode from the computer that asks. One before 0.9.0 says so only to a device that it calls its own.
    #[serde(default)]
    pub modes: bool,
    /// For the next messages, also of finished sessions. An older one: None.
    #[serde(default)]
    pub choices: Option<Choices>,
    /// `Store::wishes_at`. None from an older AgentMind. Version 0.8.7 says it as
    /// `wishes`: its wishes belong to projects, so it would show ours wrongly. Without the name each keeps its own (ADR 0041).
    #[serde(default)]
    pub wish_lists: Option<i64>,
    /// Its sessions that are a control room. None from an older AgentMind, which
    /// would only hang up when a control room wants something of a session there.
    #[serde(default)]
    pub leads: Option<Vec<Lead>>,
    /// The names, moved projects and archive of its sessions, with the number of their last change. None from an
    /// AgentMind before 0.9.0, which keeps its own and would only hang up when it is told one.
    #[serde(default)]
    pub marks: Option<(i64, Vec<SessionMark>)>,
    /// It shows the tasks that its sessions suggest, and starts them.
    #[serde(default)]
    pub suggests: bool,
    /// An older AgentMind would only hang up when it is asked, as with the next ones.
    #[serde(default)]
    pub tells_steps: bool,
    #[serde(default)]
    pub tells_context: bool,
    #[serde(default)]
    pub takes_files: bool,
    /// It names what git ignores.
    #[serde(default)]
    pub lists_ignored: bool,
    /// A person on another device makes, renames, moves, trashes and edits a file below the folder of one of its sessions
    /// (ADR 0053). An older AgentMind would only hang up when it is asked.
    #[serde(default)]
    pub changes_files: bool,
    /// It also copies one, which came later.
    #[serde(default)]
    pub copies_files: bool,
    #[serde(default)]
    pub answers: bool,
    /// What a person asks beside a session can have pictures and files, as `takes_files` for a message.
    #[serde(default)]
    pub answers_files: bool,
    /// Its sessions can write in an exchange with one of another device.
    #[serde(default)]
    pub replies: bool,
    /// Another agent can go on with a session of it.
    #[serde(default)]
    pub hands_over: bool,
    /// It compares a session with another branch, and says how far its commits went. An older AgentMind would hang up.
    #[serde(default)]
    pub compares: bool,
    /// The device that asks gets nothing of it yet (ADR 0055). Only that: whether a list exists when something is shared is
    /// not told, because it would say that there are projects that it does not get. An older AgentMind does not say it.
    #[serde(default)]
    pub nothing_yet: bool,
    /// It shows what runs in the background of its sessions, ends it, and names their branches. False from one before 0.9.0 that
    /// does not call this device its own, and None from an older one, which would only hang up.
    #[serde(default)]
    pub shows: Option<bool>,
    /// How much of its subscriptions is used. `Limit::agent` is the id of an added account, which `accounts` has.
    #[serde(default)]
    pub limits: Vec<Limit>,
    /// The requests from the computer that asks that went into a running turn there, and that the agent has not read yet.
    /// None from an older AgentMind, where everything from another computer waits for the end of the turn.
    #[serde(default)]
    pub joined: Option<Vec<String>>,
    /// The work that its sessions gave to those of the computer that asks, as `tell:42` there, with when the giver had its
    /// end, or the end itself where it wanted none. An older AgentMind does not say, and the work keeps its session.
    #[serde(default)]
    pub handed: BTreeMap<String, i64>,
    /// The sessions whose agent does not answer there, so nobody knows what they do. An older AgentMind leaves them out.
    #[serde(default)]
    pub unknown: Vec<String>,
    /// It runs a terminal for the computer that asks: `std::env::consts::OS` there. Empty from one before 0.9.0
    /// that does not call this device its own, and None from an older one.
    #[serde(default)]
    pub system: Option<String>,
    /// The sessions that wait there until another program lets go of them, to go on in AgentMind, and with a reason those
    /// that could not. None from an older AgentMind, which cannot do that.
    #[serde(default)]
    pub coming: Option<BTreeMap<String, Option<String>>>,
    /// The version of its AgentMind. One from before 0.2 says none.
    #[serde(default)]
    pub version: String,
    /// It takes `Ask::Do` and what comes with that. One before 0.9.0 would only hang up, and says nothing of the fields below.
    #[serde(default)]
    pub does_all: bool,
    /// What its agents want and only a person can allow, there or on any connected device.
    #[serde(default)]
    pub approvals: Vec<Wants>,
    /// By the name of the agent, as far as anybody asked whose they are: the usual one first.
    #[serde(default)]
    pub accounts: Vec<(String, Vec<Login>)>,
    /// Which of them its sessions have, by their ids. One that is not here says nothing.
    #[serde(default)]
    pub whose: BTreeMap<String, Option<String>>,
    /// The sessions whose agent may start others without a question.
    #[serde(default)]
    pub starts_alone: Vec<String>,
    /// The sessions of which a new one can begin as a copy, where the agent alone does not tell.
    #[serde(default)]
    pub copies: Vec<String>,
}

/// An approval, see `messaging::Approval`.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wants {
    pub id: i64,
    pub session: String,
    /// The title of the session that a control room wants to lead. None: it wants to start one by the `plan`.
    pub leads: Option<String>,
    pub plan: Option<Plan>,
    pub at: String,
}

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
    pub needs_you: Option<String>,
    pub can_send: bool,
    /// Why `can_send` is false, as a sentence for the user.
    pub blocked: Option<String>,
    /// Why its follow-ups wait although it is free. An older AgentMind does not say.
    #[serde(default)]
    pub paused: Option<Paused>,
    /// A follow-up can go into its running turn. An older AgentMind does not say, and lets those of a computer that it
    /// calls its own go there by themselves.
    #[serde(default)]
    pub joins: bool,
    #[serde(default)]
    pub does: Does,
    /// A stop was asked for, and nothing says yet that the turn ended. For an older AgentMind it simply works.
    #[serde(default)]
    pub stopping: bool,
    /// The turn went on after a stop, and what is known about it.
    #[serde(default)]
    pub still: Option<String>,
    /// From another device, like `answers`. An older AgentMind does not say, and then the page finds out.
    #[serde(default)]
    pub stops: bool,
    #[serde(default)]
    pub answers: bool,
    /// AgentMind runs its program there, and can let it go. An older AgentMind does not say.
    #[serde(default)]
    pub ours: bool,
    /// Another program there has it open, and the session can go on in AgentMind once that lets go of it.
    #[serde(default)]
    pub moves: bool,
    /// The commands that go on in the background, each in a few words. An older AgentMind does not say.
    #[serde(default)]
    pub behind: Vec<String>,
    /// What its sub-agents do now, by their ids without `subagent:`. An older AgentMind does not say.
    #[serde(default)]
    pub helpers: Vec<(String, Doing)>,
    /// When its last turn ended, as its agent wrote it down. None where the agent writes no end, and from an older AgentMind.
    #[serde(default)]
    pub ended: Option<String>,
}

impl LiveSession {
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
    /// Since when, in seconds since 1970. An older AgentMind does not say, and the device that asks then ends no work by it.
    #[serde(default)]
    pub since: Option<i64>,
    /// Why the turn ended with an error, in the words of its agent, through the secret filter and on one line.
    #[serde(default)]
    pub said: Option<String>,
}

pub struct Changed {
    pub folder: PathBuf,
    pub scope: Scope,
    pub files: Vec<FileChange>,
}

/// What a computer knows about one message beyond its text, so that the line above it can be there. Nobody stores it.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Work {
    pub message: String,
    pub worked: bool,
    /// The title of what it thought, for how many milliseconds, and whether there is more to read.
    pub thought: Option<(String, Option<i64>, bool)>,
    /// It was the last one of a turn, which took so many seconds.
    pub ended: bool,
    pub seconds: Option<i64>,
}

/// What the app does with requests from connected devices. An `Err` must mean nothing was started.
/// Called on a thread that may block. The defaults refuse everything.
pub trait Handler: Send + Sync + 'static {
    /// Queues a follow-up and returns its queue id. Keep the sender's id with it, so that it ends with a removal.
    fn follow_up(&self, _session: &str, _text: &str, _choice: &Choice, _sender: &Peer) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// `_with` is an agent and one of its accounts here.
    fn new_task(
        &self,
        _with: (&str, Option<&str>),
        _folder: &str,
        _text: &str,
        _choice: &Choice,
        _sender: &Peer,
    ) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// In the folder of that session. Returns the new session id.
    fn go_on(
        &self,
        _session: &str,
        _with: (&str, Option<&str>),
        _text: &str,
        _choice: &Choice,
        _sender: &Peer,
    ) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    fn act(&self, _deed: &Deed, _sender: &Peer) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Returns the id of the session that goes on. Can take a minute.
    fn begin(&self, _session: &str, _text: &str, _how: &How, _sender: &Peer) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// See `Ask::Moving`.
    fn moving(&self, _session: &str, _agent: &str, _account: Option<&str>) -> Result<(bool, bool), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// See `Ask::Commands`. Each with what it is for. Can take ten seconds.
    fn commands(&self, _agent: Option<&str>, _at: &str) -> Result<Vec<(String, String)>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// See `Ask::SkillFiles`.
    fn skill_files(&self, _agent: Option<&str>, _at: &str) -> Result<Vec<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// See `Ask::Skill`: its path and its Markdown, with secrets covered.
    fn skill(&self, _agent: Option<&str>, _at: &str, _name: &str) -> Result<Option<(String, String)>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The events of its log, which only the app can read.
    fn happened(&self, _session: &str) -> Result<Vec<Value>, String> {
        Err(NOT_ACCEPTED.into())
    }
    fn models(&self, _agent: &str, _account: Option<&str>) -> Result<Vec<Model>, String> {
        Err(NOT_ACCEPTED.into())
    }
    fn session_models(&self, _session: &str) -> Result<Vec<Model>, String> {
        Err(NOT_ACCEPTED.into())
    }
    fn session_modes(&self, _session: &str) -> Result<Modes, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// For an agent whose modes are not the same everywhere.
    fn task_modes(&self, _agent: &str) -> Result<Modes, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// See `Ask::Choose`. Returns `Choices::at` after it.
    fn choose(&self, _session: &str, _pick: Pick, _on: bool, _ago: u64, _sender: &Peer) -> Result<i64, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What the control room `by`, a session of the sender, wants of a session here. Can take half a minute.
    fn lead(&self, _session: &str, _by: &str, _act: &Act, _sender: &Peer) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// See `Ask::Suggestions`.
    fn suggestions(&self, _session: &str, _open: &[String]) -> Result<Told, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Starts it, or puts it away. Does nothing when that was done before. Can take half a minute.
    fn suggested(&self, _session: &str, _id: &str, _start: bool) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Returns `Live::wish_lists` after it.
    fn wish(&self, _wish: &Wish, _sender: &Peer) -> Result<i64, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// For a session here. Returns the number of `Live::marks` after it.
    fn mark(&self, _mark: SessionMark, _sender: &Peer) -> Result<i64, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Ends one turn, by the name that a picture from `follow` gave it, and never another one.
    fn stop(&self, _session: &str, _turn: &str) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Answers what a picture from `follow` said that the agent asks.
    fn permit(&self, _session: &str, _id: &str, _answer: &Answer) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Goes on with a session here once another program lets go of it, or takes that back.
    fn come(&self, _session: &str, _on: bool) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// `sure` ends a turn too. Can take fifteen seconds.
    fn let_go(&self, _session: &str, _sure: bool) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Starts the person's shell in the folder of that session, which prints into `out`.
    fn shell(
        &self,
        _session: &str,
        _mark: &str,
        _grid: Grid,
        _out: Arc<Printed>,
        _sender: &Peer,
    ) -> Result<Box<dyn Program>, String> {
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
    /// None when its transcript is gone or was rewritten.
    fn steps(&self, _message: &str) -> Result<Option<Vec<Step>>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// `step` is the agent's own id of it.
    fn output(&self, _id: &str, _step: &str) -> Result<Option<Output>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// None when its transcript is gone or has no numbers.
    fn context(&self, _session: &str) -> Result<Option<Breakdown>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// `open` has the ids of those whose output is wanted.
    fn background(&self, _session: &str, _open: &[String]) -> Result<Behind, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Can take ten seconds.
    fn end_background(&self, _session: &str, _task: &str) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The branch of a session, and the one it is compared with.
    fn branches(&self, _session: &str) -> Result<(String, String), String> {
        Err(NOT_ACCEPTED.into())
    }
    fn around(&self, _session: &str) -> Result<Around, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Can take two minutes, and five for a person who asks `aside`.
    fn answer(&self, _session: &str, _question: &str, _aside: bool, _sender: &Peer) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// About a page of the messages of a session or a sub-agent, from one on.
    fn work(&self, _id: &str, _from: &str) -> Result<Vec<Work>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Whether it still has to come, or why it is not taken.
    fn wants(&self, _file: &Attached, _sender: &Peer) -> Result<bool, String> {
        Err(NOT_ACCEPTED.into())
    }
    fn take(&self, _file: &Attached, _bytes: &[u8], _sender: &Peer) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    fn pictures(&self, _message: &str) -> Pictures {
        Err(NOT_ACCEPTED.into())
    }
    /// By the ids of `output`.
    fn step_pictures(&self, _id: &str, _step: &str) -> Pictures {
        Err(NOT_ACCEPTED.into())
    }
    /// The files below a session's folder, like `files`. Nothing outside of it, as in `find_file` and `open_file`.
    fn session_files(&self, _session: &str) -> Result<Vec<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What `session_files` leaves out. A folder ends with a slash.
    fn ignored(&self, _session: &str, _open: &[String]) -> Result<Vec<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What a text in the file `from`, or in the session when that is empty, names: the path of a file below the folder.
    fn find_file(&self, _session: &str, _from: &str, _path: &str) -> Result<Option<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    fn open_file(&self, _session: &str, _path: &str, _known: Option<(SystemTime, u64)>) -> Result<Opened, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Below the folder of that session and never in `.git`, as in every call below. A person on the device that asks
    /// clicked or pressed a key for it; nothing of an agent ever gets here (ADR 0053). `folder` makes one instead of a file.
    fn make_file(&self, _session: &str, _path: &str, _folder: bool) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Rename and move, files and folders. Never over anything, except a change of upper and lower case alone.
    fn move_file(&self, _session: &str, _from: &str, _to: &str) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Under the first name that is free in the folder `into`. Gives the path of the copy.
    fn copy_file(&self, _session: &str, _from: &str, _into: &str) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Into the trash of this system, never deleted for good. Gives what this system calls that place.
    fn trash_file(&self, _session: &str, _path: &str) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Refused for a file that can hold keys, or in which the filter covers something: the values stay on this device
    /// (ADR 0044 and 0045).
    fn edit_file(&self, _session: &str, _path: &str) -> Result<Edit, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Whole or not at all. `stamp` is the one that `edit_file` gave.
    fn save_file(&self, _session: &str, _path: &str, _text: &str, _stamp: Stamp) -> Result<Saved, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Everything below that folder, what git ignores as well, up to `MOST_COUNTED`.
    fn count_files(&self, _session: &str, _path: &str) -> Result<Counted, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What became of a follow-up from this teammate, by the id that `follow_up` returned.
    fn fate(&self, _queued: &str, _sender: &Peer) -> Fate {
        Fate::Waits
    }
    fn files(&self, _folder: &str) -> Result<Vec<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Only among those of this teammate. Both are ids that `follow_up` returned; without `_before` it goes last.
    fn move_follow_up(&self, _queued: &str, _before: Option<&str>, _sender: &Peer) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The follow-up of that computer goes into the running turn.
    fn send_now(&self, _queued: &str, _sender: &Peer) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// See `Live::handed`.
    fn handed(&self, _computer: &str) -> BTreeMap<String, i64> {
        BTreeMap::new()
    }
    fn unanswered(&self, _computer: &str) -> Vec<String> {
        Vec::new()
    }
    fn ended(&self, _computer: &str, _request: &str, _fate: Fate) {}
}

impl Handler for () {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Fate {
    Waits,
    /// The agent has it for its running turn, and reads it after its present step. It travels in `Live::joined`, because an
    /// older AgentMind would understand nothing of an answer with it.
    #[serde(skip)]
    Joined,
    Sent,
    Failed(String),
    Gone,
}
