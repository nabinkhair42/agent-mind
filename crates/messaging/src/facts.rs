//! Who says what the sessions of an agent do, and what of that can be changed from here (ADR 0030). The keeper of the engine
//! weighs it. Whatever differs from one provider to the next for this is asked here, so nobody else asks for a provider.

use crate::{
    Agent, Blocked, CLAUDE_KEEPS, Error, Homes, LiveSession, Res, claude, codex, cut_off, line, live_sessions,
    mod_is_new, mod_says, opencode, vscode,
};
use agentmind::store::Store;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Source {
    Transcript,
    List,
    /// The provider's own server, or the add-on in the session.
    Server,
    Own,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::Transcript => "the transcript",
            Self::List => "the list of sessions",
            Self::Server => "its server",
            Self::Own => "its program",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Fact {
    pub from: Source,
    pub live: LiveSession,
    pub stops: bool,
    pub answers: bool,
    /// Another program has it open, and says when it lets go. Then the session can go on here, see `continue_here`.
    pub moves: bool,
    /// Each in a few words. Kiro, Cursor, Cline and Copilot in a terminal do not say it.
    pub behind: Vec<String>,
}

#[derive(Default)]
pub struct Heard {
    pub facts: Vec<Fact>,
    /// The provider gave no answer. What the programs of AgentMind say counts all the same.
    pub error: Option<Error>,
}

/// Takes as long as `live_sessions`.
pub fn facts(store: &Store, homes: &Homes, agent: Agent) -> Heard {
    match agent {
        Agent::Claude => claude::facts(store, &homes.data),
        Agent::Copilot => {
            // The editor and the terminal know nothing of each other.
            let said = vscode::with_behind(&homes.vscode);
            notes_turns(store, homes, agent, &said);
            let mut heard = heard(homes, said);
            match line::sessions(store, agent) {
                Ok(own) => heard.facts.extend(own.into_iter().map(own_fact)),
                Err(error) => heard.error = Some(error),
            }
            heard
        }
        Agent::OpenCode => {
            let said = opencode::with_behind(&homes.opencode);
            notes_turns(store, homes, agent, &said);
            heard(homes, said)
        }
        _ => {
            let said = live_sessions(store, homes, agent);
            heard(homes, said.map(|all| all.into_iter().map(|live| (live, Vec::new())).collect()))
        }
    }
}

/// For `cut_off`, when that server ends.
fn notes_turns(store: &Store, homes: &Homes, agent: Agent, said: &Res<Vec<(LiveSession, Vec<String>)>>) {
    let all = || said.iter().flatten().map(|(live, _)| live);
    for live in all() {
        match live.busy {
            Some(true) => cut_off::works(store, &homes.data, agent, &live.session),
            // Two editors can list the same session, and only one of them runs it.
            Some(false) if all().all(|other| other.session != live.session || other.busy == Some(false)) => {
                cut_off::over(&homes.data, agent, &live.session)
            }
            _ => {}
        }
    }
}

/// Each with what it runs in the background, where its provider says that apart from the program.
fn heard(homes: &Homes, said: Res<Vec<(LiveSession, Vec<String>)>>) -> Heard {
    let known = |(live, behind)| {
        let fact = fact(homes, live);
        if fact.from == Source::Own { fact } else { Fact { behind, ..fact } }
    };
    match said {
        Ok(all) => Heard { facts: all.into_iter().map(known).collect(), error: None },
        Err(error) => Heard { facts: Vec::new(), error: Some(error) },
    }
}

/// Asks nobody, so it can be called at any time.
pub fn own_facts() -> Vec<Fact> {
    let asks = claude::account::sessions().into_iter().map(account_fact);
    line::lives().into_iter().map(own_fact).chain(asks).collect()
}

pub use line::has as ours;

pub(crate) fn own_fact(live: LiveSession) -> Fact {
    let behind = line::behind(&live.session);
    Fact { from: Source::Own, live, stops: true, answers: true, moves: false, behind }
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
            // Nobody has a window of one in the background, and a follow-up reaches it.
            let moves = claude::job_turn(id).is_none();
            return Fact { from, stops, answers: live.can_send, moves, behind, live };
        }
        // Its open sessions are files with a lock, and only one that its server has loaded can be reached.
        Agent::Codex => (if live.joins { Source::Server } else { Source::List }, live.joins),
        Agent::OpenCode => (Source::Server, true),
        // Of an editor that does not answer now, only the list from before is there.
        Agent::Copilot => (Source::Server, live.joins),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok | Agent::Cline => (Source::List, false),
    };
    // Codex's shared server is made for several programs, so nobody has to close anything there.
    let moves = live.agent == Agent::Codex && codex::is_apart(id);
    Fact { from, stops: reached, answers: reached, moves, behind: Vec::new(), live }
}

/// For a stop, when nobody else gave the turn a name: what a session in the background does.
pub use claude::job_turn as turn_of;

/// After its person stopped an open session there, it can take nothing until they write in it.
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

/// The same as in `keeps`, for a finished session of the terminal on another device, which says it.
pub const NO_COPILOT: &str = "Its copilot command is not on that device, so this session cannot go on there.";

/// Where its provider keeps some sessions to itself. None when it only has to be opened again.
pub fn keeps(agent: Agent, here: bool) -> Option<&'static str> {
    Some(match agent {
        Agent::Cursor if here => {
            "Only Cursor sessions that began in AgentMind go on here. Cursor opens those of its own window for nobody else. Go on there, or continue in another agent."
        }
        Agent::Antigravity if here => {
            "Only sessions of Antigravity's agy command go on here. Go on in Antigravity, or continue in another agent."
        }
        Agent::Kiro if here => {
            "Only sessions of Kiro 3 go on here, with its kiro-cli command. Go on in Kiro, or continue in another agent."
        }
        Agent::Grok if here => "Its grok command is not on this device, so this session cannot go on here.",
        Agent::Copilot if here => "Its copilot command is not on this device, so this session cannot go on here.",
        Agent::Copilot => {
            "Open it in VS Code first. GitHub Copilot takes follow-ups only while the session is open in VS Code there."
        }
        _ => return None,
    })
}

/// An agent whose list has no open sessions finds one that is open elsewhere only when a message goes. These are the reasons
/// of such a message, and of one with a model or a mode that the other program keeps. Of another device its name comes first.
pub fn is_elsewhere(why: &str) -> bool {
    let open = Blocked::OpenElsewhere.to_string();
    [&*open, CLAUDE_KEEPS, codex::ELSEWHERE].iter().any(|known| why.ends_with(known))
}

/// Whether the program that has it open is Claude's own app, as far as its transcript says. Reads the end of it.
pub fn in_app(store: &Store, session: &str) -> bool {
    let path = crate::source(store, session).ok().flatten().map(|(path, _)| path);
    path.is_some_and(|path| Agent::of_source(&path) == Agent::Claude && claude::in_app(Path::new(&path)))
}

/// Why a message waits there for the end of the turn.
pub fn waits_for_turn(agent: Agent) -> Option<&'static str> {
    (agent == Agent::Cursor).then_some("Cursor takes nothing into a running turn")
}

pub fn takes_nothing(agent: Agent) -> bool {
    agent == Agent::Cline
}

/// The agents that every AgentMind can start tasks and go on with. An older one speaks of these two in lists of their own.
pub const FIRST: [Agent; 2] = [Agent::Claude, Agent::Codex];

/// The agent whose ids of sessions begin with the time.
pub const NUMBERS: Agent = Agent::Codex;

pub const IN_VSCODE: Agent = Agent::Copilot;

/// Asking what its sessions do starts a program each time, which takes a quarter of a second of the processor.
pub fn asks_a_program(agent: Agent) -> bool {
    agent == Agent::Claude
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GoesOn {
    /// As `goes_on` says for all sessions of the agent. True when its transcript has to be there.
    Together(bool),
    /// Each has its own answer, see `starts_again`. True when VS Code has to be open.
    Alone(bool),
}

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

/// None when only its own device can tell.
pub fn copies_there(agent: Agent, open: bool) -> Option<bool> {
    match agent {
        Agent::Claude | Agent::Codex => Some(true),
        // Its background server makes the copy, and an open session shows that it runs.
        Agent::OpenCode => Some(open),
        _ => None,
    }
}

/// None says that they can while it does not work. `open` is whether the session is.
pub fn keeps_messages(transcript: &str, open: bool) -> Option<&'static str> {
    match Agent::of_source(transcript) {
        Agent::Copilot if !vscode::wrote(Path::new(transcript)) => Some("Not in Copilot in a terminal"),
        // The editor makes the copy.
        Agent::Copilot => (!open).then_some("Open the session in VS Code first"),
        agent => keeps_messages_there(agent),
    }
}

/// The same for a session of another device, whose transcript is not here.
pub fn keeps_messages_there(agent: Agent) -> Option<&'static str> {
    match agent {
        Agent::Claude | Agent::Codex | Agent::OpenCode => None,
        Agent::Copilot => Some("Only at its own device"),
        Agent::Antigravity => Some("Not in Antigravity"),
        Agent::Kiro => Some("Not in Kiro"),
        Agent::Cursor => Some("Not in Cursor"),
        Agent::Grok => Some("Not in Grok Build"),
        Agent::Cline => Some("Not in Cline"),
    }
}

/// And not at any message.
pub fn cuts_between_turns(agent: Agent) -> bool {
    matches!(agent, Agent::Codex | Agent::Copilot)
}

/// Asking takes long, so the queue does it before a follow-up goes.
pub fn commands_later(agent: Agent) -> bool {
    matches!(agent, Agent::OpenCode | Agent::Copilot)
}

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
