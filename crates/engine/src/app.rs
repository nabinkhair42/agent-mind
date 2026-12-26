//! Everything the engine can be asked for. All calls but `open` and `start` touch the disk or wait for a program,
//! so never make them on the window's thread.

mod begin;
mod delete;
mod devices;
mod queue;
mod subscriptions;
mod talk;
mod work;
mod wrote;

use devices::too_old;
pub use subscriptions::{Allowance, Span};
pub(crate) use talk::{no_steps, note_old_work};
pub use work::{GONE, shown_path, whole};
pub(crate) use work::{changed_files, folder};

use crate::agents::{Agents, Folders};
use crate::import::{self, Import};
use crate::graph::{self, Agent, Commit, Folder, Graph, LiveMap, Paused, Session, State, SubAgent, SubAgentState, Worktree};
pub use agentmind::secrets::clean as hide;
pub use agentmind_changes::is_full;
use crate::states::note_blocked;
use crate::team::{Others, last_open_on, worktrees_on};
use agentmind::pictures::{self, Picture};
pub use agentmind::mcp::QUOTES;
pub use agentmind::steps::Output;
pub use agentmind::store::{FILLERS, GOES_ON, QUOTED, clip, own_words};
pub use agentmind::team::from_computer;
pub use agentmind::team::sent_by;
pub use crate::agents::sender;
use agentmind::turns;
use agentmind::usage;
pub use agentmind::usage::{Bar, Breakdown, Cost, Part, Spent, Tokens, Usage, Window};
use agentmind::usage_by_time;
pub use agentmind::usage_by_time::{Past, Used, Sums};
use agentmind::worktree;
use agentmind_changes as changes;
/// Which changes to show. `Session` leaves only the files this session edited, also after a push or a merge.
pub use agentmind_changes::Scope as Compare;
pub use agentmind_changes::{FileChange, Kind};
pub use agentmind::models::{Choice, Model};
pub use agentmind::modes::{Mode, Modes, unchecked};
use agentmind_messaging as messaging;
pub use agentmind_messaging::{ANSWERS, COPY, ADD_ON_MISSING, ADD_ON_OFF, ADD_ON_RELOAD, ADD_ON_STARTING, AgentState, Blocked, CLAUDE_NEEDED, CLAUDE_SILENT, Command, FollowUps, Given, MAX_BYTES, REFUSED, RUNNING, VSCODE_OFF, loads_alone, program, unsure};
use agentmind_sync::{self as sync, Near, Network};
pub use agentmind_sync::{Opened, What};
pub use agentmind_sync::{Found, INVITE_LIFE, Invited, Link, Looking, MAX_NAME, Nearby, Over, Reach, Step, Why, only_nearby};
use std::collections::{HashMap, HashSet};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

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
    /// The changes that its transcript told of the session that was last looked at.
    known: Mutex<Option<(String, Compare)>>,
    /// By the computer and the agent, the modes for a new task of an agent that has to be asked for them.
    task_modes: Mutex<HashMap<(String, &'static str), Vec<Mode>>>,
    /// The system frees it when the program ends, also after a crash.
    _lock: File,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Overview {
    /// Latest activity first.
    pub sessions: Vec<Arc<Session>>,
    /// Sessions of computers that this one is not connected to any more. No list has them, but one can be open on the page.
    pub apart: Vec<Arc<Session>>,
    pub projects: Vec<String>,
    /// The local date, to leave it out of today's times.
    pub today: String,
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
            TryLockError::WouldBlock => "AgentMind is already running on this computer. Close it first, then try again.".into(),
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
        Self { folders, graph: OnceLock::new(), agents: Arc::default(), team: Arc::new(Others::new(network)), work: Mutex::default(), shown: Mutex::default(), known: Mutex::default(), task_modes: Mutex::default(), _lock: lock }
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
        let mut live = self.agents.live();
        let near = self.team.near();
        for Near { peer, live: open, .. } in near.iter().filter(|near| near.link.online()) {
            // Without an id here, it was removed from the team a moment ago.
            let store = graph.store();
            live.extend(open.sessions.iter().filter_map(|s| Some((store.theirs(&peer.id, &s.session).ok()?, s.clone()))));
        }
        Ok((live, near))
    }

    pub fn overview(&self) -> Reply<Overview> {
        let graph = self.graph()?;
        let silent = self.agents.silent();
        let (live, near) = self.live()?;
        let mut sessions = graph.sessions(&live).map_err(text)?;
        let store = graph.list();
        let agents_working = graph::agents_working(&store.conn, &live).map_err(text)?;
        let computers = store.computers().map_err(text)?;
        let mut queues = self.agents.queues(&store).map_err(text)?;
        let rights = turns::rights(&store.conn).map_err(text)?;
        let (paused, resumes) = (self.agents.paused(&store, &live).map_err(text)?, self.agents.resumes());
        let (removed, mut last_open) = (store.removed().map_err(text)?, HashMap::new());
        let mut worktrees = HashMap::new();
        // Many sessions share a few folders.
        let mut there: HashMap<PathBuf, bool> = HashMap::new();
        let homes = self.folders.homes();
        for session in &mut sessions {
            if let Some(tree) = &mut session.worktree {
                tree.ours = self.made(&tree.root);
            }
            let theirs = live.get(&session.id).and_then(|open| open.paused.as_ref()).and_then(|p| Some((turns::Why::named(&p.why)?, p.until)));
            let pause = paused.get(&session.id).map(|p| (p.why, p.until)).or(theirs);
            session.paused = pause.map(|(why, until)| Paused::new(&store.conn, why, until)).transpose().map_err(text)?;
            session.resumes = resumes.contains_key(session.id.trim_start_matches("session:"));
            session.agents_working = agents_working.get(&session.id).copied().unwrap_or(0);
            if let Some((computer, name)) = from_computer(&session.id).and_then(|n| computers.get(&n)) {
                let near = near.iter().find(|near| near.peer.id == *computer);
                let link = near.map(|near| &near.link);
                let own = session.id.split_once('/').map_or("", |(_, there)| there);
                let branch = worktrees.entry(computer).or_insert_with(|| worktrees_on(&store, computer)).get(own);
                session.worktree = branch.map(|branch| Worktree { root: PathBuf::new(), main: None, branch: branch.as_deref().map(shown_path), ours: false });
                if session.state == State::Elsewhere && link.is_some_and(Link::online) {
                    session.state = State::Finished;
                    let agent = session.agent.or(numbered(&session.id));
                    session.goes_on = near.zip(agent).is_some_and(|(near, agent)| near.live.goes_on.iter().any(|name| name == agent.name()));
                    if session.goes_on && near.is_some_and(|near| near.live.refuses.iter().any(|refused| refused == own)) {
                        (session.goes_on, session.blocked) = (false, Some(messaging::REFUSED.into()));
                    }
                    let stuck = near.and_then(|near| near.live.stuck.iter().find(|(_, stuck)| stuck.iter().any(|stuck| stuck == own)));
                    if let Some(why) = stuck.and_then(|(why, _)| Blocked::named(why)).filter(|_| session.goes_on) {
                        (session.goes_on, session.blocked) = (false, Some(why.to_string()));
                    }
                    session.goes_on |= near.is_some_and(|near| near.mine && near.live.again.iter().any(|again| again == own));
                } else if session.state == State::Elsewhere {
                    session.blocked = match link {
                        _ if removed.contains(computer) => Some(format!("{name} is no longer in the team.")),
                        Some(link) if link.apart() || matches!(link, Link::Stopped(_)) => link.problem(name),
                        // What is not known does not keep anybody from writing.
                        _ => match last_open.entry(computer).or_insert_with(|| last_open_on(&store, computer)) {
                            None => None,
                            Some(open) => open.get(own).cloned().unwrap_or_else(|| {
                                Some(format!("Closed there. This session was finished when {name} was last online. Open it again there to send a follow-up."))
                            }),
                        },
                    };
                }
                session.computer = Some(name.clone());
            } else if session.state == State::Finished
                && let Some(last) = session.agent.and_then(|agent| silent.get(agent.name()))
            {
                session.state = if last.is_some() { State::Unknown } else { State::Looking };
                session.was_open = last.as_ref().is_some_and(|last| last.contains_key(&session.id));
            } else if let (State::Finished, Some(agent)) = (session.state, session.agent) {
                let id = session.id.trim_start_matches("session:");
                let itself = messaging::runs_itself(&store, id).map_err(text)?;
                if !itself && !matches!(agent, Agent::Claude | Agent::Codex) {
                    session.goes_on = messaging::starts_again(&store, id).map_err(text)?;
                    session.needs_app = session.goes_on && agent == Agent::Copilot && !self.agents.vscode_runs();
                } else {
                    match self.agents.goes_on(agent) {
                        Ok(true) if session.folder.as_ref().is_some_and(|folder| !*there.entry(folder.clone()).or_insert_with(|| folder.is_dir())) => {
                            session.blocked = Some(Blocked::FolderGone.to_string());
                        }
                        Ok(true) if agent == Agent::Claude && !messaging::has_transcript(&store, id).map_err(text)? => {
                            session.blocked = Some(Blocked::TranscriptGone.to_string());
                        }
                        Ok(goes_on) => session.goes_on = goes_on,
                        Err(why) => session.blocked = Some(why.to_string()),
                    }
                    session.rights = rights.get(id).copied().filter(|_| session.goes_on);
                }
            }
            if session.computer.is_none() && let Some(agent) = session.agent.filter(|agent| !matches!(agent, Agent::Claude | Agent::Codex | Agent::OpenCode)) {
                let open = live.contains_key(&session.id);
                session.copies = messaging::copies(&store, &homes, agent, session.id.trim_start_matches("session:"), open).map_err(text)?;
            }
            let queue = queues.remove(&session.id).unwrap_or_default();
            session.queued = queue.iter().filter(|q| q.failed.is_none()).count();
            session.failed = queue.last().and_then(|q| q.failed.clone());
            let shown = if session.failed.is_some() { queue.last() } else { queue.iter().find(|q| q.failed.is_none()) };
            session.followup = shown.map(|q| pictures::words(&pictures::noted(&q.text)).into());
        }
        if let Err(e) = note_blocked(&store, &sessions) {
            eprintln!("agentmind: why sessions cannot go on was not noted: {e}");
        }
        let sessions = graph.chats(&store.conn, sessions).map_err(text)?;
        let projects = graph::projects(&store.conn).map_err(text)?;
        let today = graph::today(&store.conn).map_err(text)?;
        let apart = apart(&computers, &removed, &near);
        let (apart, sessions) = sessions.into_iter().map(Arc::new).partition(|s| from_computer(&s.id).is_some_and(|n| apart.contains(&n)));
        Ok(Overview { sessions, apart, projects, today })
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
        Ok(SubAgents {
            today: graph::today(&store.conn).map_err(text)?,
            complete,
            agents,
        })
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
        let mut names: Vec<_> = all.into_iter().filter(|(n, _)| !apart.contains(n)).map(|(n, (_, name))| (n, name)).collect();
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

    /// Where a new task can run on a computer.
    pub fn folders(&self, computer: &str) -> Reply<Vec<Folder>> {
        if computer == HERE {
            let mut folders = graph::folders(&self.graph()?.list().conn).map_err(text)?;
            for folder in &mut folders {
                // Agents worked only in worktrees of it, which are there for one piece of work.
                if let Some(main) = worktree::of(Path::new(&folder.path)).and_then(|tree| tree.main) {
                    folder.path = main.to_string_lossy().into_owned();
                }
            }
            return Ok(folders);
        }
        let live = self.team.ask(computer, async |team| team.live(computer).await)?;
        Ok(their_folders(live))
    }

    /// The files in a project's folder on a computer, for the list after `@`: paths relative to it, with `/`. `folder` is
    /// a path that `folders` gave for that computer. Not more than 50,000.
    pub fn files(&self, computer: &str, folder: &str) -> Reply<Vec<String>> {
        if computer == HERE {
            return changes::files(Path::new(folder)).map(showable).map_err(text);
        }
        self.newer(computer)?;
        self.team.ask(computer, async |team| team.files(computer, folder).await).map(showable)
    }

    /// The files below the folder of a session, which can be on another computer of the same person. Like `files`.
    pub fn session_files(&self, session: &str) -> Reply<Vec<String>> {
        match self.elsewhere(session)? {
            Some((computer, there)) => {
                self.takes_files(&computer)?;
                self.team.ask(&computer, async |team| team.session_files(&computer, &there).await).map(showable).map_err(|why| self.only_mine(&computer, why))
            }
            None => self.files(HERE, &folder(&self.graph()?.main, session)?.to_string_lossy()),
        }
    }

    /// What a text in the file `from` of a session on another computer names, as the path of a file below its folder.
    pub fn find_file(&self, session: &str, from: &str, path: &str) -> Reply<Option<String>> {
        let (computer, there) = self.elsewhere(session)?.ok_or("That session is on this computer.")?;
        self.takes_files(&computer)?;
        self.team.ask(&computer, async |team| team.find_file(&computer, &there, from, path).await).map_err(|why| self.only_mine(&computer, why))
    }

    /// A file below the folder of a session on another computer. `known` is the stamp of what is here already.
    pub fn open_file(&self, session: &str, path: &str, known: Option<(SystemTime, u64)>) -> Reply<Opened> {
        let (computer, there) = self.elsewhere(session)?.ok_or("That session is on this computer.")?;
        self.takes_files(&computer)?;
        self.team.ask(&computer, async |team| team.open_file(&computer, &there, path, known).await).map_err(|why| self.only_mine(&computer, why))
    }

    /// A teammate's device gives only what a session changed. The words say what a person can do when it is their own.
    fn only_mine(&self, computer: &str, why: String) -> String {
        if !why.contains(sync::ONLY_MINE) {
            return why;
        }
        let name = self.team.near().into_iter().find(|near| near.peer.id == computer).map_or("this".into(), |near| near.peer.name);
        format!("Only the files that this session changed open here. If {name} is your own device, choose “My device” for this one there, in Settings under Devices.")
    }

    /// Refuses at once what an older AgentMind on a teammate's computer does not know, and would only hang up on.
    fn newer(&self, computer: &str) -> Reply<()> {
        self.team.near().iter().find(|near| near.peer.id == computer).and_then(too_old).map_or(Ok(()), Err)
    }

}

impl Drop for App {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn there(folder: &str) -> Reply<&Path> {
    Some(Path::new(folder)).filter(|folder| folder.is_dir()).ok_or("That folder is no longer there. Choose another one.".into())
}

/// The numbers of the computers that were removed or disconnected, here or there.
fn apart(computers: &HashMap<i64, (String, String)>, removed: &[String], near: &[Near]) -> HashSet<i64> {
    let apart = |id: &String| removed.contains(id) || near.iter().any(|near| near.peer.id == *id && near.link.apart());
    computers.iter().filter(|(_, (id, _))| apart(id)).map(|(n, _)| *n).collect()
}

/// The agent of a teammate's finished session, which its computer does not name: only Codex numbers its sessions by time.
// shortcut: this tells Codex from all others and no more, have the computers send the agent when others go on too.
fn numbered(session: &str) -> Option<Agent> {
    let id = session.rsplit('/').next().unwrap_or_default().as_bytes();
    (id.len() == 36 && id[14] == b'7').then_some(Agent::Codex)
}

/// The names of the projects come from the other computer, so they are only shown, and never long.
fn their_folders(live: sync::Live) -> Vec<Folder> {
    let known = live.projects.len() == live.folders.len();
    let names = live.projects.into_iter().filter(|_| known).map(Some).chain(std::iter::repeat(None));
    let folder = |(path, name): (String, Option<String>)| {
        let name: String = name.map(|name| shown_path(name.trim())).unwrap_or_default().chars().take(100).collect();
        let last = path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(&path);
        Folder { project: if name.is_empty() { last.to_string() } else { name }, path }
    };
    live.folders.into_iter().zip(names).map(folder).collect()
}

/// Names of files that stay in their folder and can be shown as they are. They may come from another computer.
fn showable(mut files: Vec<String>) -> Vec<String> {
    files.retain(|path| changes::is_inside(path) && changes::visible(path) == *path);
    // All at once, because the filter is slow for each of 50,000.
    if hide(&files.join("\n")) != files.join("\n") {
        files.retain(|path| hide(path) == *path);
    }
    files
}

pub(crate) fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests;
