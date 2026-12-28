//! Who says what the sessions of an agent do, and what of that can be changed from here (ADR 0030). The keeper of the engine
//! weighs it. Whatever differs from one provider to the next for this is asked here, so nobody else asks for a provider.

use crate::{Agent, Error, Homes, LiveSession, Res, claude, line, live_sessions, mod_is_new, mod_says, vscode};
use agentmind::store::Store;
use std::path::Path;

/// Who says it. The later one knows it better.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Source {
    /// What the agent wrote down.
    Transcript,
    /// The provider's list of its open sessions.
    List,
    /// The provider's own server, or the add-on in the session.
    Server,
    /// The program that AgentMind runs for the session.
    Own,
}

impl Source {
    /// For the activity log.
    pub fn name(self) -> &'static str {
        match self {
            Self::Transcript => "the transcript",
            Self::List => "the list of sessions",
            Self::Server => "its server",
            Self::Own => "its program",
        }
    }
}

/// What one of them says about one session.
#[derive(Clone, PartialEq, Debug)]
pub struct Fact {
    pub from: Source,
    pub live: LiveSession,
    /// Its turn can be stopped from here, and its questions answered.
    pub stops: bool,
    pub answers: bool,
    /// The commands that go on in the background, each in a few words. Claude Code, Grok Build and Antigravity say it.
    pub behind: Vec<String>,
}

/// What was said about the sessions of one agent.
#[derive(Default)]
pub struct Heard {
    pub facts: Vec<Fact>,
    /// The provider gave no answer. What the programs of AgentMind say counts all the same.
    pub error: Option<Error>,
}

/// Asks one agent about its open sessions. Takes as long as `live_sessions`.
pub fn facts(store: &Store, homes: &Homes, agent: Agent) -> Heard {
    match agent {
        Agent::Claude => claude::facts(store, &homes.data),
        Agent::Copilot => {
            // The editor and the terminal know nothing of each other.
            let mut heard = heard(homes, vscode::sessions(&homes.vscode, &[]));
            match line::sessions(store, agent) {
                Ok(own) => heard.facts.extend(own.into_iter().map(own_fact)),
                Err(error) => heard.error = Some(error),
            }
            heard
        }
        _ => heard(homes, live_sessions(store, homes, agent)),
    }
}

fn heard(homes: &Homes, said: Res<Vec<LiveSession>>) -> Heard {
    match said {
        Ok(all) => Heard { facts: all.into_iter().map(|live| fact(homes, live)).collect(), error: None },
        Err(error) => Heard { facts: Vec::new(), error: Some(error) },
    }
}

/// What the programs of AgentMind say at this moment. Asks nobody, so it can be called at any time.
pub fn own_facts() -> Vec<Fact> {
    let asks = claude::account::sessions().into_iter().map(account_fact);
    line::lives().into_iter().map(own_fact).chain(asks).collect()
}

/// Whether a program of AgentMind runs this session.
pub fn ours(session: &str) -> bool {
    line::has(session)
}

pub(crate) fn own_fact(live: LiveSession) -> Fact {
    let behind = line::behind(&live.session);
    Fact { from: Source::Own, live, stops: true, answers: true, behind }
}

/// AgentMind itself asks for the account before anything runs.
pub(crate) fn account_fact(live: LiveSession) -> Fact {
    Fact { stops: false, ..own_fact(live) }
}

pub(crate) fn fact(homes: &Homes, live: LiveSession) -> Fact {
    let id = live.session.as_str();
    let (from, reached) = match live.agent {
        _ if line::has(id) => return own_fact(live),
        // What the session waits for stands only in the list, and with an older add-on also what it does.
        Agent::Claude => {
            let new = mod_is_new(&homes.data, id);
            let stops = new || claude::job_turn(id).is_some();
            let from = if mod_says(&homes.data, id).is_some() { Source::Server } else { Source::List };
            let behind = crate::delivery::behind(&homes.data, id);
            return Fact { from, stops, answers: live.can_send, behind, live };
        }
        // Its open sessions are files with a lock, and only one that its server has loaded can be reached.
        Agent::Codex => (if live.joins { Source::Server } else { Source::List }, live.joins),
        Agent::OpenCode => (Source::Server, true),
        // Of an editor that does not answer now, only the list from before is there.
        Agent::Copilot => (Source::Server, live.joins),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok | Agent::Cline => (Source::List, false),
    };
    Fact { from, stops: reached, answers: reached, behind: Vec::new(), live }
}

/// The name of a turn for a stop, when nobody else gave it one: what a session in the background does.
pub fn turn_of(session: &str) -> Option<String> {
    claude::job_turn(session)
}

/// Whether an open session takes nothing after its person stopped it there, until they write in it. `opened` is when it
/// was opened, and `stopped` when that was.
pub fn waits_there(agent: Agent, session: &str, opened: Option<i64>, stopped: i64) -> bool {
    match agent {
        _ if line::has(session) => false,
        Agent::Codex => true,
        // Opened again since, it takes them.
        Agent::Claude => opened.is_none_or(|opened| opened <= stopped),
        _ => false,
    }
}

/// Whether that holds also after the person let its follow-ups go on.
pub fn stays_stopped(agent: &str) -> bool {
    agent == Agent::Codex.name()
}

/// Why nobody can go on with a closed session from here, where its provider keeps some of them to itself. None when it only
/// has to be opened again.
pub fn keeps(agent: Agent, here: bool) -> Option<&'static str> {
    Some(match agent {
        Agent::Cursor if here => {
            "Only Cursor sessions that began in AgentMind go on here, with its cursor-agent command."
        }
        Agent::Antigravity if here => "Only sessions of Antigravity's agy command go on here. Type it in Antigravity.",
        Agent::Kiro if here => "Only sessions of Kiro 3 go on here, with its kiro-cli command. Type it in Kiro.",
        Agent::Grok if here => "Its grok command is not on this device, so this session cannot go on here.",
        Agent::Copilot if here => "Its copilot command is not on this device, so this session cannot go on here.",
        Agent::Copilot => {
            "Open it in VS Code first. GitHub Copilot takes follow-ups only while the session is open in VS Code there."
        }
        _ => return None,
    })
}

/// Nothing can be sent to its sessions, whatever they do.
pub fn takes_nothing(agent: Agent) -> bool {
    agent == Agent::Cline
}

/// The agents that every AgentMind can start tasks and go on with. An older one speaks of these two in lists of their own.
pub const FIRST: [Agent; 2] = [Agent::Claude, Agent::Codex];

/// The agent whose ids of sessions begin with the time.
pub const NUMBERS: Agent = Agent::Codex;

/// The agent whose sessions can live in VS Code, which is looked for with them.
pub const IN_VSCODE: Agent = Agent::Copilot;

/// How a finished session goes on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GoesOn {
    /// As `goes_on` says for all sessions of the agent. True when its transcript has to be there.
    Together(bool),
    /// Each has its own answer, see `starts_again`. True when VS Code has to be open.
    Alone(bool),
}

/// `itself` is what `runs_itself` says.
pub fn way_on(agent: Agent, itself: bool) -> GoesOn {
    match agent {
        Agent::Claude => GoesOn::Together(true),
        Agent::Codex => GoesOn::Together(false),
        _ if itself => GoesOn::Together(false),
        _ => GoesOn::Alone(agent == Agent::Copilot),
    }
}

/// Whether a finished session goes on for another device while tasks can start with the agent.
pub fn goes_on_by_start(agent: Agent) -> bool {
    agent == Agent::OpenCode
}

/// Whether a new session can begin as a copy, for a session on any device. None when only its own device can tell.
pub fn copies_there(agent: Agent, open: bool) -> Option<bool> {
    match agent {
        Agent::Claude | Agent::Codex => Some(true),
        // Its background server makes the copy, and an open session shows that it runs.
        Agent::OpenCode => Some(open),
        _ => None,
    }
}

/// Why the messages of a session here cannot be changed. None says that they can while it does not work. `open` is
/// whether the session is.
pub fn keeps_messages(transcript: &str, open: bool) -> Option<&'static str> {
    match Agent::of_source(transcript) {
        Agent::Claude | Agent::Codex | Agent::OpenCode => None,
        Agent::Copilot if !vscode::wrote(Path::new(transcript)) => Some("Not in Copilot in a terminal"),
        // The editor makes the copy.
        Agent::Copilot => (!open).then_some("Open the session in VS Code first"),
        Agent::Antigravity => Some("Not in Antigravity"),
        Agent::Kiro => Some("Not in Kiro"),
        Agent::Cursor => Some("Not in Cursor"),
        Agent::Grok => Some("Not in Grok Build"),
        Agent::Cline => Some("Not in Cline"),
    }
}

/// Whether a session can be cut only between two turns, and not at any message.
pub fn cuts_between_turns(agent: Agent) -> bool {
    matches!(agent, Agent::Codex | Agent::Copilot)
}

/// Whether it takes long to ask for the commands of its sessions, so that the queue does it before a follow-up goes.
pub fn commands_later(agent: Agent) -> bool {
    matches!(agent, Agent::OpenCode | Agent::Copilot)
}

/// What the page of a session has to know of the way in which its agent tells and writes.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Tells {
    /// Its stream says all of a running turn again to a page that opens.
    pub again: bool,
    /// Its stream names a step as its transcript does.
    pub same_names: bool,
    /// It lists its open sessions, so that one which is not there is closed.
    pub listed: bool,
    /// A sub-agent has no stream of its own.
    pub one_stream: bool,
    /// One transcript has the rows of its sub-agents too.
    pub one_file: bool,
    /// It has a database in place of transcripts.
    pub database: bool,
}

pub fn tells(transcript: &str) -> Tells {
    let agent = Agent::of_source(transcript);
    Tells {
        again: agent == Agent::Codex,
        // Those of version 2 of Grok Build lack the rest of a step.
        same_names: match agent {
            Agent::Antigravity | Agent::Kiro => false,
            Agent::Grok => transcript.ends_with("updates.jsonl"),
            _ => true,
        },
        listed: !matches!(agent, Agent::Copilot | Agent::Antigravity),
        one_stream: matches!(agent, Agent::Copilot | Agent::Kiro | Agent::Cursor | Agent::Grok),
        one_file: agent == Agent::Copilot,
        database: agent == Agent::OpenCode,
    }
}
