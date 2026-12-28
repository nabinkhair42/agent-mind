//! Everything the engine can be asked for. All calls but `open` and `start` touch the disk or wait for a program,
//! so never make them on the window's thread.

mod accounts;
mod background;
mod begin;
mod delete;
mod devices;
mod files;
mod log;
mod overview;
mod pictured;
mod queue;
mod subscriptions;
mod talk;
mod work;
mod wrote;

use accounts::Accounts;
pub use accounts::{Login, Who};
pub use background::{BackgroundTask, TaskState};
pub(crate) use begin::{their_models, their_modes};
use devices::too_old;
pub(crate) use files::there;
pub use log::Log;
pub use overview::Overview;
use overview::apart;
pub use pictured::Pictured;
pub use subscriptions::{Allowance, Span};
pub(crate) use talk::{no_steps, note_old_work};
pub use work::{GONE, shown_path, whole};
pub(crate) use work::{changed_files, folder};

pub use crate::agents::sender;
use crate::agents::{Agents, Folders};
use crate::choices::Choices;
use crate::graph::{self, Commit, Graph, LiveMap, SubAgent, SubAgentState};
use crate::import::{self, Import};
use crate::team::Others;
use agentmind::background::Tasks;
pub use agentmind::mcp::QUOTES;
pub use agentmind::models::{Choice, Model, Pick, is_used, same};
pub use agentmind::modes::{Mode, Modes, unchecked};
use agentmind::pictures::{self, Picture};
pub use agentmind::secrets::clean as hide;
pub use agentmind::steps::Output;
pub use agentmind::store::{FILLERS, GOES_ON, QUOTED, clip, own_words};
pub use agentmind::team::from_computer;
pub use agentmind::team::{sent_by, teller, writer};
use agentmind::usage;
pub use agentmind::usage::{Bar, Breakdown, Cost, Part, Spent, Tokens, Usage, Window};
use agentmind::usage_by_time;
pub use agentmind::usage_by_time::{Past, Sums, Used};
/// Which changes to show. `Session` leaves only the files this session edited, also after a push or a merge.
pub use agentmind_changes::Scope as Compare;
pub use agentmind_changes::is_full;
pub use agentmind_changes::{FileChange, Kind};
pub use agentmind_messaging::{
    ADD_ON_MISSING, ADD_ON_OFF, ADD_ON_RELOAD, ADD_ON_STARTING, ANSWERS, AgentState, Blocked, CLAUDE_NEEDED,
    CLAUDE_SILENT, COPY, Command, Event, FollowUps, Given, MAX_BYTES, REFUSED, RUNNING, VSCODE_OFF, What as Happened,
    loads_alone, no_answer, program, speaker, unsure,
};
use agentmind_sync::{self as sync, Near, Network};
pub use agentmind_sync::{
    Found, INVITE_LIFE, Invited, Link, Looking, MAX_NAME, Nearby, Over, Reach, Step, Why, only_nearby,
};
pub use agentmind_sync::{Opened, What};
use std::collections::HashMap;
use std::fs::{File, TryLockError};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

pub type Reply<T> = Result<T, String>;

pub struct App {
    pub(crate) folders: Folders,
    graph: OnceLock<Graph>,
    pub(crate) agents: Arc<Agents>,
    pub(crate) team: Arc<Others>,
    /// What teammates' computers told about their messages, by the key here, and whether that is all there will be. It is
    /// in memory only.
    work: Mutex<HashMap<i64, (sync::Work, bool)>>,
    /// The pictures of teammates' messages that were looked at last, by their ids. Also in memory only.
    shown: Mutex<Vec<(String, Vec<Picture>)>>,
    /// The session whose changes were last listed, where they are and what was compared. Its diffs need the same.
    known: Mutex<Option<(String, PathBuf, Compare)>>,
    /// What `overview` read last.
    seen: Mutex<Option<Overview>>,
    /// Taken while the first one is read.
    opening: Mutex<()>,
    /// The commands in the background of the session that was looked at last.
    background: Mutex<Tasks>,
    /// By the computer and the agent, the modes for a new task of an agent that has to be asked for them.
    task_modes: Mutex<HashMap<(String, &'static str), Vec<Mode>>>,
    /// What is chosen for the next messages.
    choices: Arc<Choices>,
    /// The ids of the other computers by their numbers, as they were last read.
    numbers: Mutex<HashMap<i64, String>>,
    /// Those that the person added. Only this engine changes them.
    accounts: Mutex<Accounts>,
    /// The system frees it when the program ends, also after a crash.
    _lock: File,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Followup {
    pub id: i64,
    /// As it may be shown. The agent gets it as it was written.
    pub text: String,
    /// The teammate or the other agent session that sent it.
    pub from: Option<String>,
    /// Why it was not delivered; none while it waits.
    pub failed: Option<String>,
    /// It failed, but may have arrived all the same, so the person looks into the session before sending it again.
    pub unsure: bool,
    /// An agent is taking it, so it is too late to change or remove it.
    pub sending: bool,
    /// Its agent has it, but its own record does not show it yet. `sending` is true as well.
    pub given: Option<Given>,
    /// `text` leaves out a secret, so it cannot be edited here. The agent still gets it as it was written.
    pub hidden: bool,
    /// This person wrote it, it waits here, and nothing in it is hidden.
    pub editable: bool,
    /// The computer it is for, when that is not this one, and how far it got.
    pub to: Option<(String, Way)>,
    /// When it was written, in seconds since 1970. None when nobody noted it.
    pub at: Option<i64>,
    /// While it waits on this computer: the local time at which it is given up, as `2026-01-31 14:05`.
    pub until: Option<String>,
}

/// How far a follow-up for another computer got.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    /// It waits here until that computer can be reached, for 7 days at most. It can be reworded and removed.
    Here,
    /// It is being sent, or was sent and the answer was lost. It may have arrived, so it is too late to change it.
    Leaving,
    /// That computer has it, and it waits there until the session is free.
    There,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Detail {
    /// The local date, to leave it out of today's times.
    pub today: String,
    pub commits: Vec<Commit>,
    /// Paths relative to the session's folder.
    pub files: Vec<String>,
    pub queue: Vec<Followup>,
    /// None when its agent writes down no tokens, or not yet.
    pub usage: Option<Usage>,
    /// What is left of the subscriptions on its computer. Empty for a teammate's.
    pub left: Vec<Allowance>,
    /// The id of the teammate's computer it is on. None for this one.
    pub computer: Option<String>,
}

/// What an agent did between a message and the one before it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Steps {
    pub steps: Vec<graph::Step>,
    /// Why there may be more than that, as a sentence.
    pub note: Option<String>,
}

/// The agents a session started.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SubAgents {
    /// Working ones first, then the latest.
    pub agents: Vec<SubAgent>,
    /// The local date, to leave it out of today's times.
    pub today: String,
    /// False while this computer still reads old transcripts, so there may be more.
    pub complete: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Size {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

/// A computer of the team, or this one.
#[derive(Clone, PartialEq, Debug)]
pub struct Computer {
    pub id: String,
    pub name: String,
    /// When everything it had was last received, as `2026-01-31T14:05:00.000Z`. Empty if never, and for this one.
    pub synced_at: String,
    /// It answered just now, so a task can start there.
    pub online: bool,
    /// This one, or one that the person said is theirs too.
    pub mine: bool,
}

fn lock_file(folders: &Folders) -> Reply<File> {
    // Not emptied, in case Windows refuses that while another process holds the lock.
    File::options().write(true).create(true).truncate(false).open(folders.data.join("engine.lock")).map_err(text)
}

/// The id of this computer among `computers`.
pub const HERE: &str = "here";

pub const THIS_COMPUTER: &str = if cfg!(target_os = "macos") {
    "This Mac"
} else if cfg!(windows) {
    "This PC"
} else {
    "This device"
};

/// One file's changes as text the diff view can read.
#[derive(Clone, PartialEq, Debug)]
pub struct Diff {
    pub text: String,
    /// The file was too large to show completely.
    pub cut: bool,
}

impl App {
    /// Only one engine can have a data folder.
    pub fn open(folders: Folders) -> Reply<Self> {
        Self::open_on(folders, sync::internet())
    }

    /// `network` is how to reach the team. Nothing is connected without one.
    pub fn open_on(folders: Folders, network: Network) -> Reply<Self> {
        let lock = lock_file(&folders)?;
        sync::lock(&lock).map_err(|e| match e {
            TryLockError::WouldBlock => {
                "AgentMind is already running on this computer. Close it first, then try again.".into()
            }
            TryLockError::Error(e) => text(e),
        })?;
        Ok(Self::with(folders, network, lock))
    }

    /// None while another engine has the data folder.
    pub(crate) fn try_open_on(folders: Folders, network: Network) -> Reply<Option<Self>> {
        let lock = lock_file(&folders)?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self::with(folders, network, lock))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(text(e)),
        }
    }

    fn with(folders: Folders, network: Network, lock: File) -> Self {
        let choices = Arc::<Choices>::default();
        Self {
            accounts: Mutex::new(Accounts::read(&folders.data)),
            folders,
            graph: OnceLock::new(),
            agents: Arc::default(),
            team: Arc::new(Others::new(network, choices.clone())),
            choices,
            numbers: Mutex::default(),
            work: Mutex::default(),
            shown: Mutex::default(),
            known: Mutex::default(),
            seen: Mutex::default(),
            opening: Mutex::default(),
            background: Mutex::default(),
            task_modes: Mutex::default(),
            _lock: lock,
        }
    }

    /// Starts the background work. `changed` is called from its threads whenever a new `overview` is worth reading.
    pub fn start(&self, changed: impl Fn() + Clone + Send + 'static) {
        self.agents.start(&self.folders, &self.team, changed);
        let data = self.folders.data.clone();
        std::thread::spawn(move || pictures::clean_up(&data));
    }

    /// Finishes what is being read or sent, and starts nothing new. False when something still goes on after a while.
    pub fn stop(&self) -> bool {
        self.agents.stop()
    }

    /// Opened by the first call that works rather than at launch, so a locked file cannot freeze the window.
    pub(crate) fn graph(&self) -> Reply<&Graph> {
        if self.graph.get().is_none() {
            let _ = self.graph.set(Graph::open(&self.folders.graph()).map_err(text)?);
        }
        Ok(self.graph.get().expect("it was just set"))
    }

    /// The teammate's computer that has a session, with the id it has there. None for this computer.
    fn elsewhere(&self, session: &str) -> Reply<Option<(String, String)>> {
        let owner = self.graph()?.store().owner(session).map_err(text)?;
        Ok(owner.map(|(computer, _, there)| (computer, there)))
    }

    /// The open sessions of the whole team, and what is known about each computer.
    pub(crate) fn live(&self) -> Reply<(LiveMap, Vec<Near>)> {
        let graph = self.graph()?;
        let mut live = self.agents.keeper.live();
        let near = self.team.near();
        for Near { peer, live: open, .. } in near.iter().filter(|near| near.link.online()) {
            // Without an id here, it was removed from the team a moment ago.
            let store = graph.store();
            live.extend(
                open.sessions.iter().filter_map(|s| Some((store.theirs(&peer.id, &s.session).ok()?, s.clone()))),
            );
        }
        self.agents.keeper.note_stops_there(&mut live);
        Ok((live, near))
    }

    /// The agents that the sessions of a chat started, also those of a teammate's. `messages` and `detail` take their ids too.
    pub fn sub_agents(&self, session: &str) -> Reply<SubAgents> {
        // Asked before the list, which would else miss what was read between the two.
        let complete = from_computer(session).is_some() || self.agents.caught_up();
        let (live, _) = self.live()?;
        let store = self.graph()?.store();
        let mut agents = Vec::new();
        for session in graph::chain(&store.conn, session).map_err(text)? {
            agents.extend(graph::sub_agents(&store.conn, &session, live.get(&session)).map_err(text)?);
        }
        agents.sort_by_key(|agent| agent.state != SubAgentState::Working);
        for agent in agents.iter_mut().filter(|agent| agent.state == SubAgentState::Working) {
            agent.doing = self.agents.doing(&agent.id);
        }
        Ok(SubAgents { today: graph::today(&store.conn).map_err(text)?, complete, agents })
    }

    /// What was imported from the agents on this computer, how far the reading is, and what could not be read.
    pub fn import(&self) -> Reply<Import> {
        let graph = self.graph()?;
        // Asked before the counts, which would else miss what was read between the two.
        let import = self.agents.import();
        let agents = import::agents(&graph.store().conn).map_err(text)?;
        Ok(Import { agents, ..import })
    }

    /// Looks at every file once more, in the background. Stores nothing twice and removes nothing.
    pub fn import_again(&self) {
        self.agents.import_again();
    }

    /// Whether this computer goes to sleep by itself while an agent works on it.
    pub fn stay_awake(&self, on: bool) {
        self.agents.stay_awake(on);
    }

    /// Whether sessions here that run out of credit go on by themselves when they have some again: since when the person
    /// wants that, in seconds since 1970.
    pub fn go_on_after_reset(&self, since: Option<i64>) {
        self.agents.go_on_after_reset(since);
    }

    /// Whether sessions of Claude Code here go on with the account that is signed in without a question. The person says so in
    /// answer to that question.
    pub fn any_claude_account(&self) -> bool {
        agentmind_messaging::any_claude_account(&self.folders.data)
    }

    pub fn set_any_claude_account(&self, on: bool) -> Reply<()> {
        agentmind_messaging::set_any_claude_account(&self.folders.data, on).map_err(text)
    }

    pub fn detail(&self, session: &str) -> Reply<Detail> {
        let computer = self.elsewhere(session)?.map(|(computer, _)| computer);
        let store = self.graph()?.store();
        Ok(Detail {
            today: graph::today(&store.conn).map_err(text)?,
            commits: graph::commits(&store.conn, session).map_err(text)?,
            files: graph::files(&store.conn, session).map_err(text)?,
            queue: self.agents.queue(&store, session).map_err(text)?,
            usage: usage::of(&store.conn, session).map_err(text)?,
            left: self.subscriptions_on(&store.conn, computer.as_deref())?,
            computer,
        })
    }

    /// The tokens of all sessions by hour or by day, and the names of the computers they are from. This one comes first.
    pub fn usage(&self, past: Past) -> Reply<(Used, Vec<(i64, String)>)> {
        let store = self.graph()?.adder();
        let all = store.computers().map_err(text)?;
        let apart = apart(&all, &store.removed().map_err(text)?, &self.team.near());
        let used = usage_by_time::used(&store.conn, past, |n| apart.contains(&n)).map_err(text)?;
        let mut names: Vec<_> =
            all.into_iter().filter(|(n, _)| !apart.contains(n)).map(|(n, (_, name))| (n, name)).collect();
        names.push((usage_by_time::HERE, THIS_COMPUTER.into()));
        names.sort();
        Ok((used, names))
    }

    /// How much a session changed. None when its folder has nothing to compare.
    pub fn size(&self, session: &str) -> Option<Size> {
        let files = match self.elsewhere(session).ok()? {
            Some(_) => self.changed_files(session, &Compare::Session).ok(),
            // Not from its transcript: a board asks this for many sessions.
            None => work::in_git(&self.graph().ok()?.main, session, &Compare::Session).ok().map(|found| found.files),
        };
        let files = files.filter(|files| !files.is_empty())?;
        let sum = |count: fn(&FileChange) -> u32| files.iter().map(|f| count(f) as usize).sum();
        Some(Size { files: files.len(), added: sum(|f| f.added), removed: sum(|f| f.removed) })
    }

    pub fn search(&self, query: &str) -> Reply<Vec<graph::Found>> {
        let graph = self.graph()?;
        let apart = {
            let store = graph.store();
            apart(&store.computers().map_err(text)?, &store.removed().map_err(text)?, &self.team.near())
        };
        graph.search(query, &apart).map_err(text)
    }

    /// A teammate's device with an older AgentMind gives only what a session changed. The words say what a person can do when
    /// it is their own.
    fn only_mine(&self, computer: &str, why: String) -> String {
        if !why.contains(sync::ONLY_MINE) {
            return why;
        }
        let name = self
            .team
            .near()
            .into_iter()
            .find(|near| near.peer.id == computer)
            .map_or("this".into(), |near| near.peer.name);
        format!(
            "{CHANGED_ONLY} If {name} is your own device, choose “My device” for this one there, in Settings under Devices."
        )
    }

    /// Refuses at once what an older AgentMind on a teammate's computer does not know, and would only hang up on.
    fn newer(&self, computer: &str) -> Reply<()> {
        self.team.near().iter().find(|near| near.peer.id == computer).and_then(too_old).map_or(Ok(()), Err)
    }
}

/// How the answer begins when a device gives only what a session changed.
pub const CHANGED_ONLY: &str = "Only the files that this session changed open here.";

impl Drop for App {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests;
