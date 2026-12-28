//! The one place that says what a session does and what can be done with it (ADR 0030). It takes in what the programs of
//! AgentMind, the servers and lists of the providers, the transcripts and the other devices say. The window, the tray, the
//! notifications, the command line, the agents and the other devices ask only here.
//!
//! [`best`], [`works`], [`state`] and [`can`] have no side effects. [`Keeper`] remembers what was said.

pub(crate) mod kept;

use crate::graph::{Removed, Session, State};
use agentmind::live::LONGEST_TOOL;
use agentmind::turns::Why;
use agentmind_messaging as messaging;
use agentmind_messaging::facts::Source;
use agentmind_messaging::{ADD_ON_MISSING, ADD_ON_OFF, ADD_ON_RELOAD, ADD_ON_STARTING, CLAUDE_SILENT};
use agentmind_sync::LiveSession;
pub use kept::Keeper;

/// How long the answer of a provider counts, in seconds. It is asked again after 30 at the latest, and takes up to 30.
pub const ASKED: i64 = 60;
/// A list and what the agent writes down are read one after the other, so for so many seconds the newer of the two is
/// right, whichever it is.
const BEHIND: i64 = 10;
/// How long an agent that nobody lists can write nothing between two tools and still count as working, in seconds.
const UNLISTED: i64 = 120;
/// The same while its session is open, but nobody says whether it works: a model can think for minutes.
const SILENT: i64 = 10 * 60;
/// How long a stop may take before the person hears that the session still works, in seconds.
pub const STOPS: u64 = 15;

/// What one source says about one session.
#[derive(Clone, PartialEq, Debug)]
pub struct Fact {
    pub from: Source,
    /// How many seconds ago that was so. What a program of ours says is always of this moment.
    pub age: i64,
    pub says: LiveSession,
}

impl Fact {
    fn counts(&self) -> bool {
        self.from == Source::Own || self.from != Source::Transcript && self.age < ASKED
    }
}

/// The open session as the best source has it that still counts. None when none says that it is open. A transcript never
/// does: it only says what was done.
pub fn best(facts: &[Fact]) -> Option<&LiveSession> {
    facts.iter().filter(|fact| fact.counts()).max_by_key(|fact| (fact.from, -fact.age)).map(|fact| &fact.says)
}

/// Whether a session works, also by its transcript. `gone` is how many seconds ago a list no longer had it, and `tool` says
/// that by its transcript a tool runs, which has no row until it ends. One that a crash cut off never has.
pub fn works(facts: &[Fact], gone: Option<i64>, tool: bool) -> bool {
    let top = facts.iter().filter(|fact| fact.counts()).max_by_key(|fact| (fact.from, -fact.age));
    let wrote = facts.iter().find(|fact| fact.from == Source::Transcript);
    let busy = |fact: &Fact| fact.says.busy == Some(true);
    match (top, wrote) {
        (Some(top), _) if top.from == Source::Own => busy(top),
        (Some(top), Some(wrote)) if wrote.age < top.age + BEHIND => busy(wrote),
        (Some(top), Some(wrote)) if top.says.busy.is_none() => busy(wrote) && wrote.age < SILENT,
        (Some(top), _) => busy(top),
        (None, Some(wrote)) => {
            let silent = if tool { LONGEST_TOOL } else { UNLISTED };
            busy(wrote) && wrote.age < gone.map_or(silent, |gone| gone + BEHIND)
        }
        (None, None) => false,
    }
}

/// Whether those who know a session could be asked.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Asked {
    Yes,
    /// AgentMind has just started.
    NotYet,
    Silent,
    /// It is on another device, and that one cannot be reached.
    Away,
}

/// All that is known about what one session does.
#[derive(Clone, Copy)]
pub struct About<'a> {
    /// What `best` gave, or the other device said.
    pub open: Option<&'a LiveSession>,
    pub asked: Asked,
    /// AgentMind starts its program for a follow-up.
    pub starts: bool,
    /// Why its follow-ups wait.
    pub paused: Option<Why>,
    /// How many of its sub-agents work.
    pub helpers: usize,
}

pub fn state(about: &About) -> State {
    match (about.open, about.asked) {
        (Some(open), _) if open.stopping && open.works() => State::Stopping,
        (Some(open), _) if open.needs_you.is_some() => State::NeedsYou,
        (Some(open), _) if open.busy == Some(true) => State::Working,
        (None, Asked::NotYet) => State::Looking,
        (None, Asked::Silent) => State::Unknown,
        (None, Asked::Away) => State::Elsewhere,
        (None, Asked::Yes) if about.starts => State::Starting,
        // Its agents go on, and so does it when they are done.
        (Some(_), _) if about.helpers > 0 => State::Ready,
        (open, _) => match about.paused {
            Some(Why::Credit) => State::Limit,
            Some(Why::Error) => State::Failed,
            _ if open.is_some() => State::Ready,
            _ => State::Closed,
        },
    }
}

/// Whether something can be done from here.
#[derive(Clone, PartialEq, Debug)]
pub enum Able {
    Yes,
    /// Only where the session runs: in the app of its provider, on its device.
    There,
    /// With the reason, for the person. Empty when there is nothing to do it with, which nobody has to be told.
    No(String),
}

impl Able {
    pub fn yes(&self) -> bool {
        *self == Self::Yes
    }

    fn nothing() -> Self {
        Self::No(String::new())
    }
}

/// What can be done with a session at this moment. The window has a button only for a yes.
#[derive(Clone, PartialEq, Debug)]
pub struct Can {
    /// A follow-up can be written. It may have to wait.
    pub send: Able,
    /// It can go into the turn that runs.
    pub now: Able,
    pub stop: Able,
    pub answer: Able,
    /// Another model or mode can be asked for. Which ones there are, only the provider says.
    pub choose: Able,
    /// The follow-ups that wait can go on.
    pub go_on: Able,
}

/// Whether the page of a session was told the name of the turn that runs, by which a stop reaches it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Turn {
    Named,
    /// Nobody has asked for it, or a moment ago.
    Open,
    /// The page waited for it in vain.
    Nameless,
}

pub fn can(session: &Session, turn: Turn) -> Can {
    let here = session.computer.is_none();
    let runs = matches!(session.state, State::Working | State::NeedsYou);
    let asks = session.state == State::NeedsYou;
    Can {
        send: send(session),
        now: if session.joins && session.state == State::Working { Able::Yes } else { Able::nothing() },
        stop: match () {
            _ if session.state == State::Stopping => Able::No("Stopping".into()),
            _ if !runs => Able::nothing(),
            _ if turn == Turn::Named || turn == Turn::Open && session.stops => Able::Yes,
            // AgentMind asks for the account, and nothing runs yet.
            _ if asks && session.answers => Able::nothing(),
            _ => Able::There,
        },
        answer: match () {
            _ if !asks => Able::nothing(),
            _ if session.answers => Able::Yes,
            _ => Able::There,
        },
        choose: match session.state {
            State::Elsewhere | State::Looking => Able::nothing(),
            _ if takes_nothing(session) => Able::There,
            _ => Able::Yes,
        },
        go_on: match () {
            _ if session.paused.is_none() || session.is_closed() && !session.goes_on => Able::nothing(),
            _ if !here || session.waits_there && !session.is_closed() => Able::There,
            _ => Able::Yes,
        },
    }
}

/// Whether nothing can be sent to it, whatever it does.
pub fn takes_nothing(session: &Session) -> bool {
    session.agent.is_some_and(messaging::facts::takes_nothing)
}

fn send(session: &Session) -> Able {
    let here = session.computer.is_none();
    if takes_nothing(session) {
        return Able::There;
    }
    if session.is_closed() {
        return match &session.blocked {
            _ if session.needs_app || session.goes_on => Able::Yes,
            _ if session.removed == Some(Removed::Nothing) => {
                Able::No("Its worktree was removed, and its branch is gone too. It cannot go on.".into())
            }
            Some(why) => Able::No(why.clone()),
            None => session
                .agent
                .and_then(|agent| messaging::facts::keeps(agent, here))
                .map_or(Able::There, |why| Able::No(why.into())),
        };
    }
    match session.blocked.as_deref() {
        // Without the add-on it goes in when the session is closed. Only the person there can add it.
        Some(ADD_ON_RELOAD | ADD_ON_STARTING | CLAUDE_SILENT) => Able::Yes,
        Some(ADD_ON_MISSING | ADD_ON_OFF) if here => Able::Yes,
        Some(ADD_ON_MISSING) => Able::No(format!(
            "The add-on is missing on {}. It can be added to Claude Code there.",
            session.computer.as_deref().unwrap_or("that device")
        )),
        Some(why) => Able::No(why.into()),
        None => Able::Yes,
    }
}

#[cfg(test)]
mod tests;
