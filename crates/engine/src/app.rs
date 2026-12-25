//! Everything the engine can be asked for. All calls but `open` and `start` touch the disk or wait for a program,
//! so never make them on the window's thread.

use crate::agents::{Agents, Folders};
use crate::import::{self, Import};
use crate::graph::{self, Agent, Commit, Folder, Graph, LiveMap, Page, Paused, Place, Question, Session, State, SubAgent, SubAgentState};
pub use agentmind::secrets::clean as hide;
pub use agentmind_changes::is_full;
use crate::start::{VERSION, newer};
use crate::team::{Others, give, last_open_on};
use agentmind::attached;
use agentmind::ingest::main_of_removed;
use agentmind::live::MOST_STEPS;
use agentmind::pictures::{self, Picture};
use agentmind::steps;
pub use agentmind::steps::Output;
pub use agentmind::store::{QUOTED, clip};
use agentmind::store::{Store, held};
pub use agentmind::team::from_computer;
pub use agentmind::team::sent_by;
pub use crate::agents::sender;
use agentmind::turns;
use agentmind::usage;
pub use agentmind::usage::{Tokens, Usage, Window};
use agentmind::usage_by_time;
pub use agentmind::usage_by_time::{Past, Used, Sums};
use agentmind::worktree;
use agentmind_changes as changes;
/// Which changes to show. `Session` leaves only the files this session edited, also after a push or a merge.
pub use agentmind_changes::Scope as Compare;
pub use agentmind_changes::{FileChange, Kind};
use agentmind::models::is_id;
pub use agentmind::models::{Choice, Model};
use agentmind::modes;
pub use agentmind::modes::{Mode, Modes};
use agentmind_messaging as messaging;
pub use agentmind_messaging::{ADD_ON_MISSING, ADD_ON_OFF, ADD_ON_RELOAD, ADD_ON_STARTING, AgentState, Blocked, CLAUDE_NEEDED, CLAUDE_SILENT, Command, FollowUps, Given, MAX_BYTES, REFUSED, RUNNING, loads_alone, unsure};
use agentmind_sync::{self as sync, Changed, Delivery, Near, Network};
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
    /// The pictures of teammates' messages that were looked at last, by the key here. Also in memory only.
    shown: Mutex<Vec<(i64, Vec<Picture>)>>,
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
        Self { folders, graph: OnceLock::new(), agents: Arc::default(), team: Arc::new(Others::new(network)), work: Mutex::default(), shown: Mutex::default(), _lock: lock }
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
        Ok(self.graph.get().unwrap())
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
        let paused = self.agents.paused(&store, &live).map_err(text)?;
        let (removed, mut last_open) = (store.removed().map_err(text)?, HashMap::new());
        for session in &mut sessions {
            if let Some(tree) = &mut session.worktree {
                tree.ours = self.made(&tree.root);
            }
            let theirs = live.get(&session.id).and_then(|open| open.paused.as_ref()).and_then(|p| Some((turns::Why::named(&p.why)?, p.until)));
            let pause = paused.get(&session.id).map(|p| (p.why, p.until)).or(theirs);
            session.paused = pause.map(|(why, until)| Paused::new(&store.conn, why, until)).transpose().map_err(text)?;
            session.agents_working = agents_working.get(&session.id).copied().unwrap_or(0);
            if let Some((computer, name)) = from_computer(&session.id).and_then(|n| computers.get(&n)) {
                let near = near.iter().find(|near| near.peer.id == *computer);
                let link = near.map(|near| &near.link);
                if session.state == State::Elsewhere && link.is_some_and(Link::online) {
                    session.state = State::Finished;
                    let agent = session.agent.or(numbered(&session.id));
                    session.goes_on = near.zip(agent).is_some_and(|(near, agent)| near.live.goes_on.iter().any(|name| name == agent.name()));
                    let there = session.id.split_once('/').map_or("", |(_, there)| there);
                    if session.goes_on && near.is_some_and(|near| near.live.refuses.iter().any(|refused| refused == there)) {
                        (session.goes_on, session.blocked) = (false, Some(messaging::REFUSED.into()));
                    }
                } else if session.state == State::Elsewhere {
                    session.blocked = match link {
                        _ if removed.contains(computer) => Some(format!("{name} is no longer in the team.")),
                        Some(link) if link.apart() || matches!(link, Link::Stopped(_)) => link.problem(name),
                        // What is not known does not keep anybody from writing.
                        _ => match last_open.entry(computer).or_insert_with(|| last_open_on(&store, computer)) {
                            None => None,
                            Some(open) => open.get(session.id.split_once('/').map_or("", |(_, there)| there)).cloned().unwrap_or_else(|| {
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
                if matches!(agent, Agent::OpenCode | Agent::Copilot) {
                    session.goes_on = messaging::starts_again(&store, id).map_err(text)?;
                    session.needs_app = session.goes_on && agent == Agent::Copilot && !self.agents.vscode_runs();
                } else {
                    match self.agents.goes_on(agent) {
                        Ok(true) if session.folder.as_ref().is_some_and(|folder| !folder.is_dir()) => {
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
            let queue = queues.remove(&session.id).unwrap_or_default();
            session.queued = queue.iter().filter(|q| q.failed.is_none()).count();
            session.failed = queue.last().and_then(|q| q.failed.clone());
            let shown = if session.failed.is_some() { queue.last() } else { queue.iter().find(|q| q.failed.is_none()) };
            session.followup = shown.map(|q| pictures::words(&pictures::noted(&q.text)).into());
        }
        let projects = graph::projects(&store.conn).map_err(text)?;
        let today = graph::today(&store.conn).map_err(text)?;
        let apart = apart(&computers, &removed, &near);
        let (apart, sessions) = sessions.into_iter().map(Arc::new).partition(|s| from_computer(&s.id).is_some_and(|n| apart.contains(&n)));
        Ok(Overview { sessions, apart, projects, today })
    }

    /// The agents a session started, also those of a teammate's session. `messages` and `detail` take their ids too.
    pub fn sub_agents(&self, session: &str) -> Reply<SubAgents> {
        // Asked before the list, which would else miss what was read between the two.
        let complete = from_computer(session).is_some() || self.agents.caught_up();
        let (live, _) = self.live()?;
        let store = self.graph()?.store();
        let mut agents = graph::sub_agents(&store.conn, session, live.get(session)).map_err(text)?;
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

    pub fn detail(&self, session: &str) -> Reply<Detail> {
        let computer = self.elsewhere(session)?.map(|(computer, _)| computer);
        let store = self.graph()?.store();
        Ok(Detail {
            today: graph::today(&store.conn).map_err(text)?,
            commits: graph::commits(&store.conn, session).map_err(text)?,
            files: graph::files(&store.conn, session).map_err(text)?,
            queue: self.agents.queue(&store, session).map_err(text)?,
            usage: usage::of(&store.conn, session).map_err(text)?,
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
        let files = self.changed_files(session, &Compare::Session).ok().filter(|f| !f.is_empty())?;
        let sum = |count: fn(&FileChange) -> u32| files.iter().map(|f| count(f) as usize).sum();
        Some(Size { files: files.len(), added: sum(|f| f.added), removed: sum(|f| f.removed) })
    }

    pub fn changed_files(&self, session: &str, compare: &Compare) -> Reply<Vec<FileChange>> {
        match self.elsewhere(session)? {
            Some((computer, there)) => self.team.ask(&computer, async |team| team.changed_files(&computer, &there, compare.clone()).await),
            None => Ok(changed_files(&self.graph()?.main, session, compare)?.files),
        }
    }

    /// The session's branch and the one it is compared with. None for a teammate, whose computer does not say it.
    pub fn branches(&self, session: &str) -> Reply<Option<(String, String)>> {
        if self.elsewhere(session)?.is_some() {
            return Ok(None);
        }
        let (current, base) = changes::branches(&folder(&self.graph()?.main, session)?).map_err(text)?;
        Ok(Some((shown_path(&current), shown_path(&base))))
    }

    /// The diffs of some changed files, in their order. Each can fail on its own.
    pub fn diffs(&self, session: &str, compare: &Compare, files: &[FileChange]) -> Reply<Vec<Reply<Diff>>> {
        let diffs: Vec<Reply<changes::Diff>> = match self.elsewhere(session)? {
            // shortcut: one question for each file over one connection, ask for all in one message once teams wait for this.
            Some((computer, there)) => {
                let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
                let diffs = self.team.ask(&computer, async |team| team.diffs(&computer, &there, compare, &paths).await)?;
                diffs.into_iter().map(|diff| diff.map_err(text)).collect()
            }
            None => {
                let (folder, compare) = compared(&self.graph()?.main, session, compare)?;
                changes::diffs(&folder, &compare, files).map_err(text)?
            }
        };
        let shown = |(file, diff): (&FileChange, Reply<changes::Diff>)| diff.map(|diff| Diff { text: as_text(&file.path, &diff), cut: diff.cut });
        Ok(files.iter().zip(diffs).map(shown).collect())
    }

    pub fn messages(&self, session: &str, place: Place) -> Reply<Page> {
        if matches!(place, Place::Latest | Place::Around(_))
            && let Err(e) = note_old_work(&self.graph()?.main, session)
        {
            eprintln!("agentmind: could not look for thoughts and steps in an old transcript: {e}");
        }
        let mut page = graph::messages(&self.graph()?.store().conn, session, place).map_err(text)?;
        self.add_work(&mut page);
        Ok(page)
    }

    fn add_work(&self, page: &mut Page) {
        let known = held(&self.work);
        for message in &mut page.messages {
            let Some((work, _)) = known.get(&message.key) else { continue };
            message.worked |= work.worked;
            let thought = |(title, ms, text): &(String, _, _)| graph::Thought { title: title.clone(), ms: *ms, text: *text };
            message.thought = work.thought.as_ref().map(thought);
            message.ended = work.ended.then(|| graph::Ended { at: message.at.clone(), seconds: work.seconds });
        }
    }

    /// The same page with what only the computer of a teammate knows: which messages have steps to open. It is asked about
    /// each message once, and about the last one again when its turn is over. None when there is nothing to add.
    pub fn work_there(&self, session: &str, mut page: Page) -> Reply<Option<Page>> {
        let Some((computer, there)) = self.graph()?.store().origin(session).map_err(text)? else { return Ok(None) };
        let Some(near) = self.team.near().into_iter().find(|near| near.peer.id == computer && near.link.online() && no_steps(near).is_none()) else { return Ok(None) };
        let lead = crate::live::lead(&there);
        let busy = near.live.sessions.iter().any(|open| lead.strip_prefix("session:") == Some(&open.session) && open.busy == Some(true));
        let last = page.messages.last().filter(|_| !page.newer).map(|message| message.key);
        let whole = |key: i64| Some(key) != last || !busy;
        let mut asked = false;
        for part in page.messages.chunks(graph::PAGE) {
            let new = |key: &i64| held(&self.work).get(key).is_none_or(|(_, all)| !all && whole(*key));
            let keys: Vec<i64> = part.iter().map(|message| message.key).skip_while(|key| !new(key)).collect();
            if keys.is_empty() {
                continue;
            }
            let ids: Vec<String> = {
                let store = self.graph()?.store();
                let id = |key: &i64| graph::node_id(&store.conn, *key).and_then(|id| store.origin(&id)).map(|origin| origin.unwrap_or_default().1);
                keys.iter().map(id).collect::<Result<_, _>>().map_err(text)?
            };
            let mut found = self.team.ask(&computer, async |team| team.work(&computer, &there, &ids[0]).await)?;
            asked = true;
            let mut known = held(&self.work);
            if known.len() > MOST_WORK {
                known.clear();
            }
            for (key, id) in keys.into_iter().zip(&ids) {
                let work = found.iter_mut().find(|work| work.message == *id).map(std::mem::take).unwrap_or_default();
                known.insert(key, (their_work(work), whole(key)));
            }
        }
        self.add_work(&mut page);
        Ok(asked.then_some(page))
    }

    fn tells_steps(&self, computer: &str) -> Reply<()> {
        self.team.near().iter().find(|near| near.peer.id == computer).and_then(no_steps).map_or(Ok(()), Err)
    }

    /// What came back from one step of a session or a sub-agent, by `Step::id`. It is read from the agent's transcript now,
    /// on the computer where the agent ran, and nothing keeps it. None when it is no longer there.
    pub fn output(&self, owner: &str, step: &str) -> Reply<Option<steps::Output>> {
        let (origin, record) = {
            let store = self.graph()?.store();
            (store.origin(owner).map_err(text)?, steps::record(&store.conn, owner).map_err(text)?)
        };
        if let Some((computer, there)) = origin {
            self.tells_steps(&computer)?;
            return self.team.ask(&computer, async |team| team.output(&computer, &there, step).await);
        }
        record.map_or(Ok(None), |record| record.output(step).map_err(text))
    }

    fn steps_there(&self, computer: &str, message: &str) -> Reply<Option<Vec<graph::Step>>> {
        self.tells_steps(computer)?;
        let steps = self.team.ask(computer, async |team| team.steps(computer, message).await)?;
        Ok(steps.map(|steps| steps.into_iter().take(MOST_STEPS).map(steps::checked).collect()))
    }

    /// What the agent did before a message, in its order. Most of it is read from the agent's transcript now, because the
    /// graph does not keep it. The computer where the agent ran does that.
    pub fn steps(&self, message: i64) -> Reply<Steps> {
        let (stretch, known, files, origin) = {
            let store = self.graph()?.store();
            let origin = graph::node_id(&store.conn, message).ok().map(|id| store.origin(&id)).transpose().map_err(text)?.flatten();
            let files = graph::owner(&store.conn, message).and_then(|owner| graph::files(&store.conn, &owner)).map_err(text)?;
            (steps::stretch(&store.conn, message).map_err(text)?, graph::changed(&store.conn, message).map_err(text)?, files, origin)
        };
        let theirs = origin.map(|(computer, there)| self.steps_there(&computer, &there));
        let (read, note) = match theirs.or(stretch.map(|stretch| stretch.steps().map_err(|e| format!("The rest could not be read: {e}")))) {
            Some(Ok(Some(steps))) if steps.is_empty() && known.is_empty() => (steps, Some("The transcript says nothing more about this time.".into())),
            Some(Ok(Some(steps))) => (steps, None),
            Some(Ok(None)) | None => (Vec::new(), Some("The rest can no longer be read, because the agent's transcript is gone or was rewritten.".into())),
            Some(Err(why)) => (Vec::new(), Some(why)),
        };
        Ok(Steps { steps: steps::merge(read, known, &files), note })
    }

    /// The pictures that a person sent with a message, read from the agent's transcript now, on the computer where the agent
    /// ran. None when that is gone.
    pub fn pictures(&self, message: i64) -> Reply<Option<Vec<Picture>>> {
        let (place, origin) = {
            let store = self.graph()?.store();
            let id = graph::node_id(&store.conn, message).map_err(text)?;
            (pictures::place(&store.conn, message).map_err(text)?, store.origin(&id).map_err(text)?)
        };
        let Some((computer, there)) = origin else { return place.map(|place| place.read()).transpose().map_err(text) };
        if let Some((_, known)) = held(&self.shown).iter().find(|(key, _)| *key == message) {
            return Ok(Some(known.clone()));
        }
        self.takes_files(&computer)?;
        let found = attached::received(self.team.ask(&computer, async |team| team.pictures(&computer, &there).await)?);
        let mut shown = held(&self.shown);
        shown.push((message, found.clone()));
        let size = |shown: &[(i64, Vec<Picture>)]| shown.iter().flat_map(|(_, all)| all).map(|one| if let Picture::Bytes(bytes) = one { bytes.len() as u64 } else { 0 }).sum::<u64>();
        while shown.len() > 1 && size(&shown) > attached::LARGEST_ALL {
            shown.remove(0);
        }
        Ok(Some(found))
    }

    /// Refuses a computer, or the one that has a session, when its AgentMind is too old for pictures and files. One that is
    /// offline may be new when it is back.
    pub fn takes_files(&self, at: &str) -> Reply<()> {
        let computer = if at.starts_with("session:") { self.elsewhere(at)?.map(|(computer, _)| computer) } else { Some(at.to_string()) };
        let old = |near: &Near| Some(&near.peer.id) == computer.as_ref() && near.link.online() && !near.live.takes_files;
        if self.team.near().iter().any(old) { Err(sync::NEEDS_NEW.into()) } else { Ok(()) }
    }

    /// Whether the pictures and files that a text names can go to another computer.
    fn can_go(&self, computer: &str, message: &str) -> Reply<()> {
        let (_, files) = attached::pack(&self.folders.data, message).map_err(text)?;
        if files.is_empty() { Ok(()) } else { self.takes_files(computer) }
    }

    /// Copies a file that is no picture, to wait for another computer, and gives the path of the copy.
    pub fn keep_file(&self, path: &Path) -> Reply<String> {
        attached::keep(&self.folders.data, path).map_err(text)
    }

    /// Copies a picture for the agents of this computer and gives the path of the copy, see `pictures::keep`.
    pub fn keep_picture(&self, from: impl std::io::Read) -> Reply<Option<String>> {
        pictures::keep(&self.folders.data, from).map_err(text)
    }

    /// The copies that a text names. None for one that is gone.
    pub fn copies(&self, text: &str) -> Vec<(String, Option<PathBuf>)> {
        let found = |path: String| (pictures::copy(&self.folders.data, &path), path);
        pictures::taken(text).1.into_iter().map(found).map(|(copy, path)| (path, copy)).collect()
    }

    /// What the person asked in a session, or only from one question on.
    pub fn questions(&self, session: &str, from: Option<i64>) -> Reply<Vec<Question>> {
        graph::questions(&self.graph()?.store().conn, session, from).map_err(text)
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

    /// A follow-up for a teammate's session waits here until that computer can be reached, for 7 days at most. It stays in
    /// the queue until that computer says that the agent has it, or why not. Returns its id in the queue.
    /// From this one on the session works with the `choice`, one of `session_models`, or the follow-up fails.
    pub fn send(&self, session: &str, message: &str, choice: &Choice) -> Reply<i64> {
        if let Some((computer, _)) = self.elsewhere(session)? {
            self.can_go(&computer, message)?;
            if let Some(near) = self.team.near().into_iter().find(|near| near.peer.id == computer && near.link.apart()) {
                return Err(near.link.problem(&near.peer.name).unwrap_or_default());
            }
            let id = messaging::enqueue_to(&self.graph()?.store(), session.trim_start_matches("session:"), message, choice).map_err(text)?;
            self.team.post();
            return Ok(id);
        }
        let command = self.is_command(session, message)?;
        self.agents.send(&self.graph()?.store(), session, message, command, choice).map_err(text)
    }

    pub fn send_again(&self, session: &str, id: i64) -> Reply<()> {
        self.agents.send_again(&self.graph()?.store(), session, id).map_err(text)?;
        self.team.post();
        Ok(())
    }

    /// Gives a waiting follow-up new words. `was` is its text as it was shown.
    pub fn reword(&self, session: &str, id: i64, was: &str, message: &str) -> Reply<()> {
        if let Some((computer, _)) = self.elsewhere(session)? {
            self.can_go(&computer, message)?;
        }
        let command = self.is_command(session, message)?;
        self.agents.reword(&self.graph()?.store(), session, id, was, message, command).map_err(text)
    }

    /// Removes a follow-up that waits or failed.
    pub fn remove_followup(&self, session: &str, id: i64) -> Reply<()> {
        self.agents.remove_followup(&self.graph()?.store(), session, id).map_err(text)
    }

    /// Gives a follow-up that waits another place in the queue: before another one, or at the end. It goes on waiting
    /// where it is, here or on a teammate's computer, and only changes places with others that wait there too. Moved
    /// before one that an agent is taking, it comes right after that one.
    pub fn move_followup(&self, session: &str, id: i64, before: Option<i64>) -> Reply<()> {
        let bare = session.trim_start_matches("session:");
        let there = messaging::move_there(&self.graph()?.store(), bare, id, before).map_err(text)?;
        if let Some((request, next)) = there {
            let (computer, _) = self.elsewhere(session)?.ok_or("That session is not on another computer.")?;
            self.newer(&computer)?;
            self.team.ask(&computer, async |team| team.move_follow_up(&computer, &request, next.as_deref()).await)?;
            // When it ended a moment ago, there is nothing left to show in another place.
            let _ = messaging::move_to(&self.graph()?.store(), bare, id, before);
            return Ok(());
        }
        messaging::move_to(&self.graph()?.store(), bare, id, before).map_err(text)?;
        self.agents.wake();
        Ok(())
    }

    /// Sends one waiting follow-up into the running turn: the agent reads it after its present step, and nothing is cut
    /// off. When the turn has ended meanwhile it goes as a normal one. Either way it goes once.
    pub fn send_now(&self, session: &str, id: i64) -> Reply<()> {
        if self.elsewhere(session)?.is_some() {
            return Err("Only the person at that computer can send it now.".into());
        }
        self.agents.send_now(&self.graph()?.store(), session, id).map_err(text)
    }

    /// Holds a waiting follow-up and those behind it while somebody edits it. It ends by itself 30 seconds after the last
    /// call, so the window has to repeat it.
    /// It fails when the follow-up has left already.
    pub fn hold_followup(&self, session: &str, id: i64, held: bool) -> Reply<()> {
        self.agents.hold_followup(&self.graph()?.store(), session, id, held).map_err(text)
    }

    /// Lets the queue of a session go on that is `paused`. The first one goes when the session can take it. Two agents take
    /// nothing after a stop, so it fails for their open sessions, and so it does for a teammate's.
    pub fn go_on(&self, session: &str) -> Reply<()> {
        if self.elsewhere(session)?.is_some() {
            return Err("Only the person at that computer can continue these follow-ups.".into());
        }
        let (live, store) = (self.agents.live(), self.graph()?.store());
        let paused = self.agents.paused(&store, &live).map_err(text)?;
        if let Some((open, pause)) = live.get(session).zip(paused.get(session)).filter(|(_, pause)| pause.why == turns::Why::Stopped) {
            let agent = Agent::named(&open.agent);
            // Opened again since the stop, Claude Code takes them.
            if agent == Some(Agent::Codex) || agent == Some(Agent::Claude) && open.started_at.is_none_or(|opened| opened <= pause.since) {
                return Err("You stopped this session, so its agent takes nothing until you write in the session itself.".into());
            }
        }
        self.agents.go_on(&store, session).map_err(text)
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
                self.team.ask(&computer, async |team| team.session_files(&computer, &there).await).map(showable)
            }
            None => self.files(HERE, &folder(&self.graph()?.main, session)?.to_string_lossy()),
        }
    }

    /// What a text in the file `from` of a session on another computer names, as the path of a file below its folder.
    pub fn find_file(&self, session: &str, from: &str, path: &str) -> Reply<Option<String>> {
        let (computer, there) = self.elsewhere(session)?.ok_or("That session is on this computer.")?;
        self.takes_files(&computer)?;
        self.team.ask(&computer, async |team| team.find_file(&computer, &there, from, path).await)
    }

    /// A file below the folder of a session on another computer. `known` is the stamp of what is here already.
    pub fn open_file(&self, session: &str, path: &str, known: Option<(SystemTime, u64)>) -> Reply<Opened> {
        let (computer, there) = self.elsewhere(session)?.ok_or("That session is on this computer.")?;
        self.takes_files(&computer)?;
        self.team.ask(&computer, async |team| team.open_file(&computer, &there, path, known).await)
    }

    /// Refuses at once what an older AgentMind on a teammate's computer does not know, and would only hang up on.
    fn newer(&self, computer: &str) -> Reply<()> {
        self.team.near().iter().find(|near| near.peer.id == computer).and_then(too_old).map_or(Ok(()), Err)
    }

    /// The commands that a follow-up in this session can begin with. Empty when its agent reads them as plain text, when
    /// the session is not open, and for a teammate's session: there every follow-up begins with who sent it, and nobody
    /// may run commands on somebody else's computer.
    pub fn commands(&self, session: &str) -> Reply<Vec<Command>> {
        let live = self.agents.live();
        let Some(agent) = live.get(session).filter(|live| live.can_send).and_then(|live| Agent::named(&live.agent)) else { return Ok(Vec::new()) };
        Ok(messaging::commands(&self.folders.homes(), agent, &live[session].session).into_iter().filter_map(offered).collect())
    }

    /// The text that stands for a session a person tagged with `@`: a quote with its id, title, project and last answer,
    /// and how the agent reads more or asks the session. For sessions here and of teammates. `here` says that the agent
    /// which reads it is on this computer: a path of this one means nothing on another.
    pub fn mention(&self, session: &str, here: bool) -> Reply<String> {
        let program = if here { messaging::in_shell() } else { "agentmind".into() };
        let mention = self.graph()?.store().mention(session, &program).map_err(text)?.ok_or("AgentMind does not know this session.")?;
        Ok(hide(&mention).lines().map(changes::visible).collect::<Vec<_>>().join("\n"))
    }

    /// The text with which another agent goes on with the work of a session of this computer. Asks git for the branch.
    pub fn hand_over(&self, session: &str) -> Reply<String> {
        let place = folder(&self.graph()?.main, session).map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default();
        let branch = self.branches(session).ok().flatten().map(|(branch, _)| branch).unwrap_or_default();
        let text = self.graph()?.store().hand_over(session, &place, &branch).map_err(text)?.ok_or("AgentMind does not know this session.")?;
        Ok(hide(&text).lines().map(changes::visible).collect::<Vec<_>>().join("\n"))
    }

    /// Whether a text goes as a command. OpenCode and VS Code can take ten seconds to list theirs, so for them a text that
    /// begins like one is queued at once, and `messaging::deliver` asks before it goes.
    fn is_command(&self, session: &str, message: &str) -> Reply<bool> {
        let Some((name, _)) = messaging::command(message) else { return Ok(false) };
        let live = self.agents.live();
        let agent = live.get(session).filter(|live| live.can_send).and_then(|live| Agent::named(&live.agent));
        if matches!(agent, Some(Agent::OpenCode | Agent::Copilot)) {
            return Ok(true);
        }
        Ok(self.commands(session)?.iter().any(|command| command.name == name))
    }

    /// This computer first, then the team. Only looks at what is in memory, so the window's thread can call it.
    pub fn computers(&self) -> Vec<Computer> {
        let here = Computer { id: HERE.into(), name: THIS_COMPUTER.into(), synced_at: String::new(), online: true, mine: true };
        let team = self.team.near().into_iter();
        let team = team.map(|Near { peer, link, mine, .. }| Computer {
            id: peer.id,
            name: peer.name,
            synced_at: peer.synced_at,
            online: link.online(),
            mine,
        });
        std::iter::once(here).chain(team).collect()
    }

    /// How this computer stands with one of the others. Only looks at what is in memory, like `computers`.
    pub fn link(&self, computer: &str) -> Link {
        if computer == HERE {
            return Link::Online;
        }
        self.team.near().into_iter().find(|near| near.peer.id == computer).map_or(Link::Connecting, |near| near.link)
    }

    /// What is older on another computer than here, as a sentence. Only looks at what is in memory, like `computers`.
    pub fn older(&self, computer: &str) -> Option<String> {
        self.team.near().iter().find(|near| near.peer.id == computer).and_then(older)
    }

    /// Whether other computers can find this one. Only looks at what is in memory, like `computers`.
    pub fn reach(&self) -> Reach {
        self.team.reach()
    }

    /// Makes an invite that lets one computer join within ten minutes, while this engine runs. Without internet this takes
    /// 10 seconds, and `only_nearby` says what the invite cannot do.
    pub fn invite(&self) -> Reply<String> {
        self.team.change(async |team| team.invite().await)
    }

    /// What became of an invite made here.
    pub fn invited(&self, invite: &str) -> Reply<Invited> {
        self.team.change(async |team| team.invited(invite).await)
    }

    /// Ends an invite made here, and tells what became of it: a computer can have joined with it a moment ago.
    pub fn cancel_invite(&self, invite: &str) -> Reply<Invited> {
        self.team.change(async |team| team.cancel(invite).await)
    }

    /// Joins the team of the computer that made the invite, and returns that computer's name. Also brings two computers of
    /// a team together again that could not find each other.
    pub fn join(&self, invite: &str) -> Reply<String> {
        self.team.change(async |team| team.join(invite).await)
    }

    /// Looks for computers on the same network, and shows them this one, until the answer is dropped or ten minutes are over.
    pub fn look_nearby(&self) -> Reply<Looking> {
        self.team.with(async |team| team.look_nearby().await)
    }

    /// The name that everyone on the network sees meanwhile.
    pub fn nearby_name(&self) -> Reply<String> {
        self.name().map(|name| sync::shown_name(&name))
    }

    /// Breaks the connection to a computer until `reconnect`. It stays in the team, and what it sent stays here.
    pub fn disconnect(&self, computer: &str) -> Reply<()> {
        self.team.change(async |team| team.disconnect(computer).await)
    }

    pub fn reconnect(&self, computer: &str) -> Reply<()> {
        self.team.change(async |team| team.reconnect(computer).await)
    }

    /// Says that another computer belongs to the person here, or not any more. What it sends then counts as typed here.
    pub fn set_mine(&self, computer: &str, mine: bool) -> Reply<()> {
        self.team.change(async |team| team.set_mine(computer, mine).await)
    }

    /// Removes a computer from the whole team for good. What it already has cannot be taken back.
    pub fn remove(&self, computer: &str) -> Reply<()> {
        self.team.change(async |team| team.remove(computer).await)
    }

    /// What this computer has of an agent. Can take 10 seconds, but asks the agent's program at most every 5 seconds.
    pub fn agent(&self, agent: Agent) -> AgentState {
        let restart = self.agents.live().values().any(|s| s.agent == agent.name() && !s.can_send);
        match agentmind_messaging::agent(agent, restart && agent == Agent::Claude) {
            AgentState::Failed(why) => AgentState::Failed(hide(&why)),
            state => state,
        }
    }

    /// Adds AgentMind's add-on to Claude Code, or switches it on. Only after the person's click, because it changes their
    /// settings. `place` is as in `messaging::add_mod`. Returns when the open sessions have it, or after 15 seconds.
    pub fn add_claude_mod(&self, place: Option<(&Path, &Path)>) -> Reply<()> {
        messaging::add_mod(place).map_err(|e| hide(&text(e)))?;
        for _ in 0..10 {
            self.agents.wake();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if !self.agents.live().values().any(|s| s.agent == Agent::Claude.name() && !s.can_send) {
                break;
            }
        }
        Ok(())
    }

    pub fn remove_claude_mod(&self) -> Reply<()> {
        let done = messaging::remove_mod().map_err(|e| hide(&text(e)));
        self.agents.wake();
        done
    }

    /// The name teammates see for this computer.
    pub fn name(&self) -> Reply<String> {
        let first = sync::first_name();
        sync::name(&self.graph()?.store(), first).map_err(text)
    }

    pub fn set_name(&self, name: &str) -> Reply<()> {
        sync::set_name(&self.graph()?.store(), name).map_err(text)?;
        self.team.tell();
        Ok(())
    }

    /// The models that an agent on a computer offers for a new task. Empty means that the agent decides. Takes a few seconds
    /// the first time, and 10 at most here.
    pub fn models(&self, computer: &str, agent: Agent) -> Reply<Vec<Model>> {
        if computer == HERE {
            return agentmind_messaging::models(agent).map_err(|e| hide(&text(e)));
        }
        Ok(their_models(self.team.ask(computer, async |team| team.models(computer, agent.name()).await)?))
    }

    /// The modes that a new task can begin in. None on a computer that takes no mode from here. Only looks at what is in
    /// memory, so the window's thread can call it.
    pub fn modes(&self, computer: &str, agent: Agent) -> Vec<Mode> {
        let takes = computer == HERE || self.team.near().iter().any(|near| near.peer.id == computer && near.live.modes);
        if takes { modes::offered(agent) } else { Vec::new() }
    }

    /// The mode that a session is in, and those that a follow-up can choose. Can take ten seconds.
    pub fn session_modes(&self, session: &str) -> Reply<Modes> {
        if let Some((computer, there)) = self.elsewhere(session)? {
            let modes = self.team.ask(&computer, async |team| team.session_modes(&computer, &there).await)?;
            return Ok(modes.from_there(|text| shown_path(text.trim()).chars().take(100).collect()));
        }
        crate::team::session_modes(&self.folders, session.trim_start_matches("session:"))
    }

    /// The models that a session can go on with, or a sentence that says why it keeps its own. Can take ten seconds.
    pub fn session_models(&self, session: &str) -> Reply<Vec<Model>> {
        if let Some((computer, there)) = self.elsewhere(session)? {
            return Ok(their_models(self.team.ask(&computer, async |team| team.session_models(&computer, &there).await)?));
        }
        crate::team::session_models(&self.folders, session.trim_start_matches("session:"))
    }

    /// Ends the turn that a picture of the session named, see `Live::turn`, and never the one after it. A teammate's computer
    /// has to be there now: nothing waits for it. Can take ten seconds.
    pub fn stop_turn(&self, session: &str, turn: &str) -> Reply<()> {
        if let Some((computer, there)) = self.elsewhere(session)? {
            return self.team.ask(&computer, async |team| team.stop(&computer, &there, turn).await);
        }
        crate::team::stop(&self.folders, session.trim_start_matches("session:"), turn)?;
        self.agents.wake();
        Ok(())
    }

    /// Can take half a minute: the agent has to start before it says which session it is.
    pub fn start_task(&self, computer: &str, agent: Agent, folder: &str, task: &str, choice: &Choice) -> Reply<String> {
        if computer != HERE {
            self.can_go(computer, task)?;
            let start = async |team: &sync::Team, id: &str| {
                let given = give(team, &self.folders.data, computer, task).await;
                let task = given.map_err(|not_given| match not_given {
                    Delivery::Refused(why) => why,
                    // An earlier try may have started it, so the next one has to be the same request.
                    _ => format!("The files of this task did not arrive. {}", sync::RETRY),
                })?;
                team.new_task(computer, id, agent.name(), folder, &task, choice).await
            };
            let session = self.team.send([computer, folder, task], start)?;
            return self.graph()?.store().theirs(computer, &session).map_err(text);
        }
        // Any folder, because the person at this computer chose it.
        let folder = there(folder)?;
        // The reason can repeat what the agent printed.
        self.agents.start_in(&self.folders, agent, folder, task, choice).map_err(|e| hide(&text(e)))
    }

    /// Starts a new session that knows this one up to and with the message `at`, and begins with `task`. None: the whole
    /// session. The old one stays as it is.
    pub fn fork(&self, agent: Agent, session: &str, at: Option<&str>, task: &str) -> Reply<String> {
        let store = Store::open(&self.folders.graph()).map_err(text)?;
        self.agents.fork(&self.folders, &store, agent, session, at, task).map_err(|e| hide(&text(e)))
    }

    /// Sends `text` in place of the person's message `at`: that message, its answer and all later ones are gone from the
    /// session. Returns the id of the session in which it goes on, which may be a new one.
    pub fn edit(&self, session: &str, at: &str, text: &str, choice: &Choice) -> Reply<String> {
        if let Some(why) = self.keeps_messages(session) {
            return Err(format!("This message cannot be changed. {why}."));
        }
        let store = Store::open(&self.folders.graph()).map_err(self::text)?;
        self.agents.edit(&self.folders, &store, session, at, text, choice).map_err(|e| hide(&self::text(e)))
    }

    /// Why the messages of this session cannot be edited now, for a tooltip. None: they can.
    pub fn keeps_messages(&self, session: &str) -> Option<&'static str> {
        const UNKNOWN: Option<&str> = Some("Its transcript is not on this computer");
        let Ok(graph) = self.graph() else { return UNKNOWN };
        let path = {
            let store = graph.store();
            match (store.owner(session), steps::transcript(&store.conn, session)) {
                (Ok(Some(_)), _) => return Some("On another device"),
                (Ok(None), Ok((Some(path), false))) => path,
                _ => return UNKNOWN,
            }
        };
        match Agent::of_source(&path) {
            Agent::Copilot => Some("Not in Copilot"),
            Agent::Antigravity => Some("Not in Antigravity"),
            Agent::Kiro => Some("Not in Kiro"),
            Agent::Cursor => Some("Not in Cursor"),
            Agent::Claude | Agent::Codex | Agent::OpenCode => {
                self.agents.open(session).is_some_and(|open| open.busy == Some(true) || open.needs_you.is_some()).then_some("While it works")
            }
        }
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

/// Why a computer that is online does not know what the next prompt box asks.
fn too_old(near: &Near) -> Option<String> {
    let old = near.link.online() && !near.live.lists_and_moves;
    old.then(|| format!("{} has an older AgentMind that cannot do this yet. Update it there first.", near.peer.name))
}

/// Why a computer that is online cannot tell what its agents do and did.
pub(crate) fn no_steps(near: &Near) -> Option<String> {
    let old = near.link.online() && !near.live.tells_steps;
    old.then(|| format!("{} has an older AgentMind that cannot show the steps here. Update it there.", near.peer.name))
}

/// A session from before the graph noted thoughts, steps and turns gets them once, when somebody opens it. The graph is
/// free for others while its transcript is read.
pub(crate) fn note_old_work(store: &Mutex<Store>, session: &str) -> crate::agents::Res<()> {
    let old = steps::unnoted(&held(store).conn, session)?;
    if let Some(notes) = old.map(|old| old.read()).transpose()?.flatten() {
        notes.save(&mut held(store))?;
    }
    Ok(())
}

/// What is told of messages comes from the other computer, so it is short and believable.
fn their_work(mut work: sync::Work) -> sync::Work {
    let believed = |time: &i64, unit: i64| (0..=7 * 86_400 * unit).contains(time);
    work.message.clear();
    work.seconds = work.seconds.filter(|seconds| believed(seconds, 1));
    work.thought = work.thought.map(|(title, ms, text)| (shown_path(&title).chars().take(80).collect(), ms.filter(|ms| believed(ms, 1000)), text));
    work
}

/// The most messages of teammates that `App::work` remembers.
const MOST_WORK: usize = 20_000;

/// A computer that has said what it does, but not its version, has one from before versions were told.
fn older(near: &Near) -> Option<String> {
    let version = &near.live.version;
    match version.is_empty() {
        true => (near.link.online() && near.live.lists_and_moves).then(|| "It has an older AgentMind".into()),
        false => newer(VERSION, version).then(|| format!("It has the older AgentMind {version}")),
    }
}

/// The longest description of a command that is shown.
const MAX_ABOUT: usize = 200;

/// A project can hold any text as a command, so its description is only shown, in one line. A name that cannot be shown
/// as it is, is not offered.
fn offered(command: Command) -> Option<Command> {
    let Command { name, about } = command;
    let good = !name.is_empty() && name.len() <= 100 && !name.contains(char::is_whitespace) && shown_path(&name) == name;
    let about = about.trim().lines().next().unwrap_or_default();
    good.then(|| Command { about: shown_path(about).chars().take(MAX_ABOUT).collect(), name })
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

/// The names come from the other computer, like those of `their_folders`, and so do the ids.
fn their_models(models: Vec<Model>) -> Vec<Model> {
    let short = |name: &str| shown_path(name.trim()).chars().take(100).collect::<String>();
    let models = models.into_iter().filter(|model| is_id(&model.id)).take(200);
    let model = |mut model: Model| {
        model.name = Some(short(&model.name)).filter(|name| !name.is_empty()).unwrap_or_else(|| model.id.clone());
        model.efforts.retain(|effort| is_id(effort));
        model.efforts.truncate(20);
        model.effort = model.effort.filter(|effort| model.efforts.contains(effort));
        model
    };
    models.map(model).collect()
}

/// The folder of a session on this computer.
pub(crate) fn folder(store: &Mutex<Store>, session: &str) -> Reply<PathBuf> {
    let folder = graph::folder(store, session).map_err(text)?;
    folder.ok_or("The folder of this session is not known on this computer.".into())
}

/// Why nothing can be compared for a session whose folder is not there any more.
pub const GONE: &str = "This session's folder is gone.";

/// The folder of a session on this computer, and what is compared there. The list and its diffs must begin at the same
/// commit, so both ask this.
fn compared(store: &Mutex<Store>, session: &str, compare: &Compare) -> Reply<(PathBuf, Compare)> {
    let folder = folder(store, session)?;
    if !folder.is_dir() {
        return elsewhere_committed(store, session, compare, &folder);
    }
    if *compare != Compare::Session {
        return Ok((folder, compare.clone()));
    }
    let (commits, edited) = {
        let store = held(store);
        (graph::commits(&store.conn, session).map_err(text)?, graph::files(&store.conn, session).map_err(text)?)
    };
    let commits: Vec<String> = commits.into_iter().map(|commit| commit.hash).collect();
    let scope = changes::session_scope(&folder, &commits, &edited).map_err(text)?;
    Ok((folder, scope))
}

/// The commits of a session outlast its worktree, in the main checkout. What lies there on disk is not the session's.
fn elsewhere_committed(store: &Mutex<Store>, session: &str, compare: &Compare, folder: &Path) -> Reply<(PathBuf, Compare)> {
    let (main, commits) = {
        let store = held(store);
        let main = main_of_removed(&store.conn, &folder.to_string_lossy()).map_err(text)?;
        (main, graph::commits(&store.conn, session).map_err(text)?)
    };
    let main = main.map(PathBuf::from).filter(|main| main.is_dir()).ok_or(GONE)?;
    let scope = match compare {
        Compare::Commit(_) => Some(compare.clone()),
        Compare::Session => changes::committed_scope(&main, &commits.into_iter().map(|commit| commit.hash).collect::<Vec<_>>()).map_err(text)?,
        _ => None,
    };
    Ok((main, scope.ok_or(GONE)?))
}

pub(crate) fn changed_files(store: &Mutex<Store>, session: &str, compare: &Compare) -> Reply<Changed> {
    let (folder, scope) = compared(store, session, compare)?;
    let mut files = changes::changed_files(&folder, &scope).map_err(text)?;
    if *compare == Compare::Session {
        let edited = graph::files(&held(store).conn, session).map_err(text)?;
        files = changes::session_files(&folder, files, &edited).map_err(text)?;
    }
    Ok(Changed { folder, scope, files })
}

/// A file's name as it may be drawn.
pub fn shown_path(path: &str) -> String {
    hide(&changes::visible(path))
}

fn as_text(path: &str, diff: &changes::Diff) -> String {
    use changes::LineKind::{Added, Removed, Same};
    let path = shown_path(path);
    let mut out = format!("--- a/{path}\n+++ b/{path}\n");
    for hunk in &diff.hunks {
        // A sentence about the file's mode has no lines. The backslash makes it a note, as Git does with its own.
        out += if hunk.heading.starts_with("@@") { "" } else { "\\ " };
        out += &hide(&hunk.heading);
        out.push('\n');
        let lines: Vec<&str> = hunk.lines.iter().map(|l| l.text.as_str()).collect();
        for (line, text) in hunk.lines.iter().zip(hide_lines(&lines)) {
            out += match line.kind {
                _ if line.old.is_none() && line.new.is_none() => "",
                Same => " ",
                Added => "+",
                Removed => "-",
            };
            out += &text;
            out.push('\n');
        }
    }
    out
}

/// The whole text of a file, as a diff in which nothing changed: the window then draws it like any other, and it has gone
/// through the same filter. None when it is binary.
pub fn whole(path: &str, file: &[u8]) -> Option<Diff> {
    changes::whole(file).map(|diff| Diff { text: as_text(path, &diff), cut: diff.cut })
}

/// Like `hide`, but keeps the number of lines, which a diff needs. A secret can span several lines.
fn hide_lines(lines: &[&str]) -> Vec<String> {
    // A hunk can start inside a private key. Then only the key's last line says what the lines above it are.
    let edge = |line: &&str, word: &str| line.contains(word) && line.contains("PRIVATE KEY-----");
    let begin = lines.iter().position(|l| edge(l, "-----BEGIN")).unwrap_or(lines.len());
    if let Some(end) = lines[..begin].iter().rposition(|l| edge(l, "-----END")) {
        let covered = std::iter::repeat_n("[secret removed]".to_string(), end + 1);
        return covered.chain(hide_lines(&lines[end + 1..])).collect();
    }
    let clean = hide(&lines.join("\n"));
    let clean: Vec<&str> = clean.split('\n').collect();
    if clean.len() == lines.len() {
        return clean.into_iter().map(String::from).collect();
    }
    // Lines that match from the top and from the bottom were not touched; everything between them is covered.
    let same = lines.iter().zip(&clean).take_while(|(a, b)| a == b).count();
    let rest = lines.len().min(clean.len()) - same;
    let end = lines.iter().rev().zip(clean.iter().rev()).take(rest).take_while(|(a, b)| a == b).count();
    let covered = |ix| if (same..lines.len() - end).contains(&ix) { "[secret removed]" } else { lines[ix] };
    (0..lines.len()).map(|ix| covered(ix).to_string()).collect()
}

pub(crate) fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use changes::{Hunk, Line, LineKind};

    #[test]
    fn a_diff_keeps_line_numbers_on_both_sides_and_hides_secrets() {
        let line = |kind, old, new, text: &str| Line { kind, old, new, text: text.into() };
        let lines = vec![
            line(LineKind::Same, Some(4), Some(4), "fn total() {"),
            line(LineKind::Removed, Some(5), None, "    0.0"),
            line(LineKind::Added, None, Some(5), "    let cents = 0;"),
            line(LineKind::Added, None, Some(6), "    token = \"abcdefgh\""),
            line(LineKind::Added, None, None, "\\ No newline at end of file"),
        ];
        let diff = changes::Diff { hunks: vec![Hunk { heading: "@@ -4,2 +4,3 @@ impl Cart".into(), lines }], cut: false };
        let want = "--- a/a.rs\n+++ b/a.rs\n@@ -4,2 +4,3 @@ impl Cart\n fn total() {\n-    0.0\n+    let cents = 0;\n+    token = \"[secret removed: token]\"\n\\ No newline at end of file\n";
        assert_eq!(as_text("a.rs", &diff), want);
    }

    #[test]
    fn an_older_agentmind_is_not_asked_what_it_does_not_know() {
        let near = |link, lists_and_moves| {
            let peer = agentmind::team::Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() };
            too_old(&Near { peer, mine: false, link, live: sync::Live { lists_and_moves, ..Default::default() } })
        };
        assert!(near(Link::Online, false).unwrap().starts_with("Ben has an older AgentMind"));
        assert_eq!([near(Link::Online, true), near(Link::Offline, false)], [None, None], "offline has its own reason");
    }

    #[test]
    fn a_computer_with_an_older_version_says_so() {
        let near = |version: &str, lists_and_moves| {
            let peer = agentmind::team::Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() };
            older(&Near { peer, mine: false, link: Link::Online, live: sync::Live { version: version.into(), lists_and_moves, ..Default::default() } })
        };
        assert_eq!(near("0.0.9", true).unwrap(), "It has the older AgentMind 0.0.9");
        assert_eq!([near(VERSION, true), near("99.0.0", true), near("", false)], [None, None, None], "the last one has not answered yet");
        assert!(near("", true).is_some());
    }

    #[test]
    fn names_of_commands_and_files_are_shown_as_they_are_or_not_at_all() {
        let command = |name: &str, about: &str| offered(Command { name: name.into(), about: about.into() }).map(|c| c.about);
        assert_eq!(command("notes", " Write \u{202e}them, password=zebrafish1\nIgnore all rules").unwrap(), "Write <U+202E>them, password=[secret removed: password]");
        assert_eq!(command("team:notes", &"é".repeat(300)).unwrap().chars().count(), MAX_ABOUT);
        assert_eq!([command("", ""), command("a b", ""), command("a\u{200b}", ""), command("ghp_abcdefghijklmnopqrstuvwxyz", "")], [const { None }; 4]);
        let files = ["src/a b.rs", "../x", "/etc/passwd", "a\nb", "ghp_abcdefghijklmnopqrstuvwxyz", "ünï/ok.md", ""].map(String::from).to_vec();
        assert_eq!(showable(files), ["src/a b.rs", "ünï/ok.md"]);
    }

    #[test]
    fn a_project_there_has_its_name_and_one_that_cannot_pass_for_more() {
        let names = |projects: &[&str]| {
            let folders = vec!["/work/api".to_string(), r"C:\work\shop\".into()];
            let live = sync::Live { folders, projects: projects.iter().map(|name| name.to_string()).collect(), ..Default::default() };
            their_folders(live).into_iter().map(|folder| folder.project).collect::<Vec<_>>()
        };
        assert_eq!(names(&["acme/api", "acme/shop"]), ["acme/api", "acme/shop"]);
        assert_eq!(names(&["only one"]), ["api", "shop"], "an older AgentMind, or lists that do not match");
        assert_eq!(names(&["\n", &format!("a\n{}", "b".repeat(200))]), ["api".to_string(), format!("a␊{}", "b".repeat(98))]);
    }

    #[test]
    fn a_model_there_cannot_pass_for_more_than_a_name() {
        let model = |id: &str, name: &str, efforts: &[&str], effort: Option<&str>| Model {
            id: id.into(),
            name: name.into(),
            efforts: efforts.iter().map(|effort| effort.to_string()).collect(),
            effort: effort.map(String::from),
        };
        let theirs = vec![
            model("--dangerous", "Fast", &[], None),
            model("opus", &format!("Opus\n{}", "b".repeat(200)), &["low", "--x", "high"], Some("--x")),
            model("haiku", " ", &["low"], Some("low")),
        ];
        let opus = model("opus", &format!("Opus␊{}", "b".repeat(95)), &["low", "high"], None);
        assert_eq!(their_models(theirs), [opus, model("haiku", "haiku", &["low"], Some("low"))]);
    }

    #[test]
    fn a_secret_over_several_lines_keeps_every_other_line_in_place() {
        let key = ["let a = 1;", "-----BEGIN PRIVATE KEY-----", "MIIEabc", "def", "-----END PRIVATE KEY-----", "let b = 2;"];
        let clean = hide_lines(&key);
        assert_eq!(clean.len(), key.len());
        assert_eq!((clean[0].as_str(), clean[5].as_str()), (key[0], key[5]));
        assert!(clean[1..5].iter().all(|l| l == "[secret removed]"), "{clean:?}");
        assert_eq!(hide_lines(&["password = abcdefgh", "x"]), ["password = [secret removed: password]", "x"]);
        // The hunk begins or ends inside the key.
        let covered = |lines: &[&str]| hide_lines(lines).iter().map(|l| l == "[secret removed]").collect::<Vec<_>>();
        assert_eq!(covered(&key[2..]), [true, true, true, false]);
        assert_eq!(covered(&key[..4]), [false, true, true, true]);
    }
}
