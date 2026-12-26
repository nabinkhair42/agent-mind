//! Finds running agent sessions, delivers queued follow-ups to them and starts new ones.

mod acp;
mod agents;
mod ask;
mod begin;
mod claude;
mod codex;
mod cut;
mod delivery;
mod error;
mod free;
pub mod github;
mod local;
mod modes;
mod opencode;
mod outgoing;
mod queue;
mod resets;
mod sizes;
mod tell;
mod vscode;

pub use agents::{CLAUDE_NEEDED, RUNNING, add_mod, agent, loads_alone, models, move_mod, remove_mod};
pub use ask::{ANSWER_TIME, ANSWERS, Asked, COPY, answer, answer_there, answered, questions, told};
use begin::known_project;
pub use begin::{
    REFUSED, again, can_start, copies, fork, has_transcript, refuses, start, start_from, start_in, start_modes, stuck,
    task_models, task_modes,
};
pub use claude::{follow as claude_follow, in_shell, job_turn as claude_turn, wait_for_answer};
pub use codex::our_turn as codex_turn;
pub use cut::{edit, fork_at};
pub use delivery::{CLAUDE_KEEPS, claude_done, claude_next, deliver, renew_mods, signs};
use delivery::{
    Sent, UNSURE, Words, caught_up, change, claim, mod_is_new, next_mode, plugin_alive, set_status, signal, source,
};
pub use error::{Error, Res};
pub use free::KEPT;
pub use modes::session_modes;
use outgoing::insert_to;
pub use outgoing::{
    awaited, ended, enqueue_to, fail_old, from_teammates, move_there, next_for, standing, status_for, tried, unanswered,
};
pub use queue::{
    all_queued, claude_ended, claude_window, command, commands, enqueue, enqueue_command, enqueue_from, enqueue_with,
    forget, go_on, hold, move_from, move_to, queued, remove, reword, send_again, send_now, tend,
};
use queue::{check, check_session, insert, offered, signed};
pub use resets::go_on_after_reset;
pub use sizes::note_sizes;
pub use tell::tell;
pub use vscode::OFF as VSCODE_OFF;

use agentmind::live::Did;
use agentmind::models::{Choice, Model};
use agentmind::store::Store;
use agentmind::team::sent_by;
use agentmind::turns::{self, Why};
use std::path::{Path, PathBuf};

pub use agentmind::ingest::Agent;

/// A command that an agent runs when a follow-up begins with it.
#[derive(Clone, PartialEq, Debug)]
pub struct Command {
    /// Without the `/`.
    pub name: String,
    /// What it does, in one line. Empty when nobody wrote it down.
    pub about: String,
}

/// The folders the agents on this computer are found through.
#[derive(Debug, Clone, Default)]
pub struct Homes {
    /// AgentMind's own folder.
    pub data: PathBuf,
    /// Where Codex keeps its sessions.
    pub codex: PathBuf,
    /// Where OpenCode writes the address of its background server.
    pub opencode: PathBuf,
    /// VS Code's user data folder, where it publishes how to reach its Copilot sessions.
    pub vscode: PathBuf,
}

/// An agent session that is running on this machine right now.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveSession {
    pub agent: Agent,
    /// Matches the graph's node id without its `session:` prefix.
    pub session: String,
    pub cwd: String,
    /// None when the agent does not say.
    pub busy: Option<bool>,
    /// When this run of the session began, in seconds since 1970, when the agent says. Closing and opening it again
    /// begins a new one.
    pub started_at: Option<i64>,
    /// What the session waits for the user to do, when the agent reports it.
    pub needs_you: Option<String>,
    pub can_send: bool,
    /// Why `can_send` is false. `to_string()` gives a sentence for the user.
    pub blocked: Option<Blocked>,
    /// Its agent can take a follow-up into the turn that runs.
    pub joins: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Blocked {
    InstallPlugin,
    /// The mod is there but switched off.
    ModOff,
    UpdateClaude,
    /// The mod is on, but this session has not loaded it: with an older Claude Code the person has to say so.
    RestartSession,
    /// The same with one that loads it by itself.
    Starting,
    /// Claude Code did not say whether it has the mod.
    NoAnswer,
    UpdateCodex,
    /// The others are about a finished session that cannot go on: its folder does not exist any more.
    FolderGone,
    /// Claude Code deletes its transcripts after some weeks.
    TranscriptGone,
    FolderNotTrusted,
    OpenElsewhere,
    /// The person or their company switched background sessions off.
    BackgroundOff,
    /// It ran in the background before, and would go on with more rights than it had last.
    OtherRights,
    /// Claude Code starts its mode without checks only after the person accepted its own warning once.
    WarningFirst,
}

/// What this computer has of an agent.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentState {
    /// Its command is not on this computer.
    NotFound,
    /// Its command is there but gave no usable answer. A sentence for the user.
    Failed(String),
    /// `version` is only the number, and empty when the agent does not say it.
    Found { version: String, follow_ups: FollowUps },
}

/// Whether follow-ups can reach an agent's sessions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FollowUps {
    Ready,
    /// The mod is on, but a session was open before and has not loaded it: `/reload-plugins`, or a restart.
    RestartNeeded,
    ModOff,
    ModMissing,
    /// Claude Code is older than `CLAUDE_NEEDED`.
    UpdateNeeded,
}

/// What `Blocked` says where the mod is what is missing. A follow-up can be written all the same, and waits.
pub const ADD_ON_MISSING: &str = "Claude Code needs the AgentMind add-on to take what you write here.";
pub const ADD_ON_OFF: &str = "The AgentMind add-on is switched off in Claude Code.";
pub const ADD_ON_RELOAD: &str =
    "Type /reload-plugins in this session once, or restart it, to start the AgentMind add-on.";
pub const ADD_ON_STARTING: &str =
    "This session has not started the AgentMind add-on. It does that when its turn ends, or when you open it again.";
pub const CLAUDE_SILENT: &str = "Claude Code did not say whether it has the AgentMind add-on.";

impl std::error::Error for Blocked {}

impl Blocked {
    const ALL: [Self; 14] = [
        Self::InstallPlugin,
        Self::UpdateClaude,
        Self::RestartSession,
        Self::ModOff,
        Self::Starting,
        Self::NoAnswer,
        Self::UpdateCodex,
        Self::FolderGone,
        Self::TranscriptGone,
        Self::FolderNotTrusted,
        Self::OpenElsewhere,
        Self::BackgroundOff,
        Self::OtherRights,
        Self::WarningFirst,
    ];

    /// The one that a sentence stands for, also when it is the reason of a failed follow-up. Then the window can offer
    /// what helps.
    pub fn named(sentence: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|why| why.to_string() == sentence)
    }
}

impl std::fmt::Display for Blocked {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::UpdateClaude => return write!(f, "Update Claude Code to version {CLAUDE_NEEDED} or later and restart this session to send follow-ups here."),
            Self::InstallPlugin => ADD_ON_MISSING,
            Self::ModOff => ADD_ON_OFF,
            Self::RestartSession => ADD_ON_RELOAD,
            Self::Starting => ADD_ON_STARTING,
            Self::NoAnswer => CLAUDE_SILENT,
            Self::TranscriptGone => "Claude Code no longer has this session, so nothing can go on from it.",
            Self::UpdateCodex => "Update Codex to continue finished sessions here.",
            Self::FolderGone => "The folder of this session is gone, so it cannot go on.",
            Self::FolderNotTrusted => "Claude Code does not trust the folder of this session yet. Run claude there once and say yes, then send this again.",
            Self::OpenElsewhere => "This session is open somewhere else, so your message was not added to it. Write there, or close it and send this again.",
            Self::BackgroundOff => "Background sessions are switched off in Claude Code, so AgentMind cannot go on with a finished session.",
            Self::OtherRights => "Claude Code would give this session more rights than it had. Open it in Claude Code to go on.",
            Self::WarningFirst => "Claude Code wants you to accept its warning about this mode first. Run claude --dangerously-skip-permissions once in a terminal and say yes, then send this again.",
        })
    }
}

#[derive(Debug, Clone)]
pub struct Queued {
    pub id: i64,
    pub session: String,
    /// Empty once it was sent.
    pub text: String,
    /// "waiting", "sent" or "failed: <why>". "sent" means that the agent started on it: its own transcript shows the
    /// words, or it said so. Of a command only that it was accepted is known, because no transcript has to show it.
    pub status: String,
    /// It still counts as waiting, but an agent is taking it or has it, so it can no longer be changed or removed.
    pub sending: bool,
    /// Its agent has it, and nothing shows yet that it started on it. `sending` is true as well.
    pub given: Option<Given>,
    /// A teammate's or that of another agent session, so its text begins with who sent it.
    pub theirs: bool,
    /// The id of the teammate's computer it is for. None for a session here.
    pub computer: Option<String>,
    /// That computer has it, and it waits there. It also counts as waiting.
    pub there: bool,
    /// When it was written, in seconds since 1970. None when it is from before this was kept.
    pub at: Option<i64>,
    /// While it waits here: the local time at which `fail_old` gives it up, as `2026-01-31 14:05`.
    pub until: Option<String>,
    /// The failed one that was sent again with it.
    pub again: Option<i64>,
}

/// How far a follow-up got with an agent that took it. That ends when the agent's own record shows it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Given {
    /// The agent has not started on it.
    NotStarted,
    /// It was sent into the running turn, and the agent has not read it.
    Now,
}

/// A follow-up on its way to another computer.
#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    pub id: i64,
    /// As that computer knows the session.
    pub session: String,
    pub text: String,
    /// The same for every try, so that the other computer takes it once.
    pub request: String,
    /// An earlier try may have arrived.
    pub again: bool,
    pub choice: Choice,
}

/// What became of one try to hand a follow-up to another computer.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// It waits in the queue there.
    There,
    /// It never left, so nothing was tried.
    NotSent,
    /// It may have arrived. It goes again with the same request.
    Unsure,
    Failed(String),
}

impl Queued {
    /// The teammate or the agent session that sent it, and what they wrote. None for a follow-up of this computer's user.
    pub fn from(&self) -> Option<(&str, &str)> {
        sent_by("Follow-up", &self.text).filter(|_| self.theirs)
    }
}

/// Whether the reason of a failed follow-up leaves open that it arrived. All sentences that say so are ours.
pub fn unsure(why: &str) -> bool {
    ["may have arrived", "can still arrive", "may not have finished"].iter().any(|words| why.contains(words))
}

/// Longest message in bytes.
pub const MAX_BYTES: usize = agentmind::store::LONGEST_TASK;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS follow_up(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  session TEXT NOT NULL,
  text TEXT NOT NULL,
  sender TEXT, -- id of the computer it came from, NULL when this computer's user typed it here
  status TEXT NOT NULL DEFAULT 'waiting',
  claimed_at INTEGER,
  key TEXT, -- random, set when it is first sent, and the same when it is sent again
  computer TEXT, -- id of the computer that has the session, NULL when it is here
  request TEXT, -- by which that computer knows it when it comes again
  at INTEGER,
  place INTEGER, -- where it stands in the queue once somebody moved it, NULL means at its id
  arrived TEXT, -- the time of the row in which the agent wrote it down
  held INTEGER, -- until when it stays, with those behind it, because somebody edits it
  now INTEGER, -- set when the person wants it in the running turn
  again INTEGER, -- id of the failed one that was sent again with it
  choice TEXT, -- the model, the effort and the mode chosen for it, one in each line, NULL leaves the session as it is
  told TEXT, -- id of the agent session here that wrote it, empty when that is not known, NULL when a person did
  ended TEXT); -- how the work that an agent session here gave ended, when and why, see `Store::note_ends`
CREATE INDEX IF NOT EXISTS follow_up_session ON follow_up(session, id);
CREATE INDEX IF NOT EXISTS follow_up_status ON follow_up(status);
CREATE TRIGGER IF NOT EXISTS follow_up_sender_removed AFTER UPDATE OF removed ON computer WHEN new.removed BEGIN
  UPDATE follow_up SET status = 'failed: The computer that sent this was removed from the team.'
  WHERE sender = new.id AND status = 'waiting';
END;
CREATE TRIGGER IF NOT EXISTS follow_up_target_removed AFTER UPDATE OF removed ON computer WHEN new.removed BEGIN
  UPDATE follow_up SET status = iif(status = 'waiting', 'failed: That computer was removed from the team, so this was not sent.',
    'failed: That computer was removed from the team while this was being sent. It may have arrived.')
  WHERE computer = new.id AND status IN ('waiting', 'sending', 'there');
END;
-- Once it was delivered, nobody needs its words any more, nor those of the tries before it, and they can hold a secret.
CREATE TRIGGER IF NOT EXISTS follow_up_sent AFTER UPDATE OF status ON follow_up WHEN new.status = 'sent' BEGIN
  UPDATE follow_up SET text = '' WHERE id IN (
    WITH RECURSIVE tries(id) AS (SELECT new.id UNION SELECT f.again FROM follow_up f JOIN tries USING (id) WHERE f.again IS NOT NULL)
    SELECT id FROM tries);
END;
";

/// Follows what a session, or a sub-agent with a session of its own, does at this moment, where its agent has a stream for
/// that. It begins with [`Did::Rested`] and all that runs already, so it can simply be called again after it failed. `tell`
/// gets each thing with its time in seconds since 1970, and None about once a second in between. It goes on until `tell`
/// gives false, and then this is Ok(true). Ok(false) means that there is no stream, and an error that the stream ended.
pub fn listen(homes: &Homes, agent: Agent, session: &str, tell: &mut Tell) -> Res<bool> {
    match agent {
        _ if acp::has(session) => acp::listen(session, tell),
        Agent::Claude => claude::listen(&homes.data, session, tell),
        Agent::Copilot => vscode::listen(&homes.vscode, session, tell),
        Agent::Codex => codex::listen(&homes.codex, session, tell),
        Agent::OpenCode => opencode::listen(&homes.opencode, session, tell),
        _ => Ok(false),
    }
}

/// Ends the turn that [`Did::Turn`] named, in a session of this computer, and nothing else: one that ended by itself
/// meanwhile is no error, and the turn after it runs on. The follow-ups of the session then wait for the person, as after a
/// stop in the agent itself. Can take ten seconds.
pub fn stop(store: &Store, homes: &Homes, session: &str, turn: &str) -> Res<()> {
    check_session(session)?;
    if !agentmind::models::is_id(turn) {
        return Err("That turn does not exist.".into());
    }
    // Only this computer's own sessions have one.
    let stopped = match source(store, session)?.map(|(path, _)| Agent::of_source(&path)) {
        // It can be too new for the graph.
        _ if acp::has(session) => acp::stop(session, turn),
        // Its mod says how a turn ended that it stopped, see `claude_ended`.
        Some(Agent::Claude) => claude::stop(&homes.data, session, turn)?,
        Some(Agent::Codex) => codex::stop(&homes.codex, session, turn)?,
        Some(Agent::OpenCode) => opencode::stop(&homes.opencode, session, turn)?,
        Some(Agent::Copilot) => vscode::stop(&homes.vscode, session, turn)?,
        Some(Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok) => {
            return Err("AgentMind does not run this session, so it cannot stop it.".into());
        }
        None => return Err("That session is not on this computer.".into()),
    };
    if stopped {
        store.conn.execute_batch(SCHEMA)?;
        change(store, session, |db| turns::stops(db, session, Why::Stopped))?;
    }
    Ok(())
}

/// Answers what an agent in a session of this computer asks, see `agentmind::live::Permission`. Only for the person of this
/// computer. Can take three seconds.
pub fn permit(store: &Store, homes: &Homes, session: &str, id: &str, yes: bool) -> Res<()> {
    check_session(session)?;
    if !agentmind::models::is_id(id) {
        return Err("AgentMind cannot answer that.".into());
    }
    if acp::has(session) {
        return acp::permit(session, id, yes);
    }
    let (path, _) = source(store, session)?.ok_or("That session is not on this computer.")?;
    match Agent::of_source(&path) {
        Agent::Claude => claude::permit(&homes.data, session, id, yes),
        Agent::Codex => codex::permit(&homes.codex, session, id, yes),
        Agent::OpenCode => opencode::permit(&homes.opencode, session, id, yes),
        Agent::Copilot => vscode::permit(&homes.vscode, session, id, yes),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => Err("AgentMind cannot answer that.".into()),
    }
}

const ANSWERED: &str = "It does not wait for this answer any more.";

pub type Tell<'a> = dyn FnMut(Option<(Did, i64)>) -> bool + 'a;

/// Whether a finished session of an agent on this computer goes on with a follow-up, or why the agent cannot do that yet.
/// Can take ten seconds, and is kept for half a minute or longer. Of Copilot, it is about the sessions of the terminal.
pub fn goes_on(agent: Agent) -> Result<bool, Blocked> {
    match agent {
        Agent::Codex => codex::goes_on(),
        Agent::Claude => claude::goes_on(),
        Agent::OpenCode => Ok(false),
        Agent::Copilot | Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => Ok(agents::is_here(agent)),
    }
}

/// The agents that can say what their sessions do. Ask each one in a thread of its own, so that one that is slow or
/// silent holds up no other.
pub const ASKED: [Agent; 8] = [
    Agent::Claude,
    Agent::Codex,
    Agent::OpenCode,
    Agent::Copilot,
    Agent::Antigravity,
    Agent::Kiro,
    Agent::Cursor,
    Agent::Grok,
];

/// The open sessions of one agent, and none when it is not installed or does not run. An error says that it did not
/// answer, so nobody knows what its sessions do. Takes about a quarter of a second, and at most ten, or thirty for Claude
/// Code, which can be asked three things.
pub fn live_sessions(store: &Store, homes: &Homes, agent: Agent) -> Res<Vec<LiveSession>> {
    match agent {
        Agent::Claude => agents::claude_sessions(&homes.data),
        Agent::Codex => {
            let mut live = codex::sessions(&homes.codex);
            codex::note_busy(store, &mut live)?;
            codex::note_joins(&homes.codex, &mut live);
            Ok(live)
        }
        Agent::OpenCode => opencode::sessions(&homes.opencode, &[]),
        Agent::Copilot => Ok([vscode::sessions(&homes.vscode, &[])?, acp::sessions(store, agent)?].concat()),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => acp::sessions(store, agent),
    }
}

/// Whether a follow-up starts a finished session of the agents other than Claude Code and Codex again. Antigravity, Kiro and
/// Cursor have some that only they can go on with.
pub fn starts_again(store: &Store, session: &str) -> Res<bool> {
    Ok(source(store, session)?.is_some_and(|(path, _)| match Agent::of_source(&path) {
        Agent::OpenCode => true,
        Agent::Copilot if vscode::wrote(Path::new(&path)) => true,
        _ => acp::takes(&path),
    }))
}

/// Whether a transcript is of a Copilot session in VS Code, and not of one in a terminal.
pub fn of_vscode(transcript: &str) -> bool {
    Agent::of_source(transcript) == Agent::Copilot && vscode::wrote(Path::new(transcript))
}

/// Whether AgentMind runs a program for a session itself when it goes on, so no other app has to be open.
pub fn runs_itself(store: &Store, session: &str) -> Res<bool> {
    Ok(source(store, session)?.is_some_and(|(path, _)| acp::takes(&path)))
}

/// What a person types in a terminal to run an agent.
pub fn program(agent: Agent) -> &'static str {
    acp::program(agent).unwrap_or(agent.name())
}

/// Ends the program that AgentMind runs for a session that the person deleted, and removes the transcript that AgentMind wrote
/// itself. Every other transcript belongs to its agent and stays. Can take four seconds.
pub fn delete_ours(data: &Path, session: &str) {
    acp::delete(data, session);
}

/// Ends the programs that AgentMind runs for sessions, when it ends itself. Can take four seconds.
pub fn end_ours() {
    acp::end();
}

/// Whether VS Code runs. Without it a finished session of Copilot cannot go on. Can take ten seconds.
pub fn vscode_runs(homes: &Homes) -> bool {
    vscode::runs(&homes.vscode)
}

/// Such an id can be part of a file name, a web address and a command. It is never read as an option.
fn is_id(session: &str) -> bool {
    session.starts_with(|c: char| c.is_ascii_alphanumeric())
        && session.len() <= 64
        && session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The folder the graph is in. None for a graph in memory.
fn data_folder(store: &Store) -> Option<&Path> {
    store.conn.path().and_then(|p| Path::new(p).parent()).filter(|p| !p.as_os_str().is_empty())
}

/// The models that a follow-up can choose from for one session of this computer, or a sentence that says why it can choose
/// none. Can take ten seconds. Whether it still can is looked at again when the follow-up goes.
pub fn session_models(store: &Store, homes: &Homes, session: &str) -> Res<Vec<Model>> {
    let Some((path, _)) = source(store, session)? else { return Err("That session is not on this computer.".into()) };
    match Agent::of_source(&path) {
        Agent::Claude => {
            claude::can_choose(&homes.data, session, Path::new(&path)).and_then(|()| models(homes, Agent::Claude))
        }
        Agent::Codex => codex::can_choose(&homes.codex, session).and_then(|()| models(homes, Agent::Codex)),
        Agent::OpenCode => opencode::models(&homes.opencode, session),
        Agent::Copilot if vscode::wrote(Path::new(&path)) => vscode::models(&homes.vscode, session),
        agent if acp::takes(&path) => acp::session_models(&homes.data, agent, session),
        _ => Err("The model of this session can only be changed where it runs.".into()),
    }
}

#[cfg(test)]
pub(crate) mod tests;
