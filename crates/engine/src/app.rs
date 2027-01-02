//! All calls but `open` and `start` touch the disk or wait for a program, so never make them on the window's thread.

mod accounts;
mod archive;
mod aside;
mod background;
mod begin;
mod delete;
mod devices;
mod files;
mod finished;
mod log;
mod overview;
mod pictured;
mod queue;
mod subscriptions;
mod suggested;
mod talk;
mod wishes;
mod work;
mod wrote;

use accounts::Accounts;
pub use accounts::{Login, OUT, Who, Whose};
pub(crate) use accounts::{go_on_as, moving, terminal_of};
pub use background::{BackgroundTask, TaskState};
pub(crate) use background::{behind, end_behind};
pub use begin::STILL_WORKS;
pub(crate) use begin::{edit, fork, their_models, their_modes};
pub use delete::Removal;
pub(crate) use delete::delete;
use devices::{not_shown, too_old};
pub(crate) use files::there;
pub use log::Log;
pub(crate) use log::happened;
pub use overview::Overview;
use overview::{apart, own_id};
pub use pictured::Pictured;
pub(crate) use queue::{
    commands, goes_on, is_command, session_skill, session_skills, task_commands, task_skill, told, told_as, told_task,
};
pub use subscriptions::{Allowance, Other, Span};
pub use suggested::{InConversation, Suggested};
pub use talk::Talk;
pub(crate) use talk::{no_steps, note_old_work, set_lead};
pub use wishes::{Wish, Wishes, wisher};
pub use work::{GONE, shown_path, whole};
pub(crate) use work::{around, branches, changed_files, folder};

pub use crate::agents::sender;
use crate::agents::{Agents, Folders};
use crate::choices::Choices;
use crate::graph::{self, Agent, Commit, Graph, LiveMap, SubAgent, SubAgentState};
use crate::import::{self, Import};
pub use crate::marks::SessionMarks;
use crate::shell;
use crate::team::Others;
use agentmind::background::Tasks;
pub use agentmind::mcp::QUOTES;
pub use agentmind::models::{Choice, Model, Pick, is_surely, is_used, same};
pub use agentmind::modes::{Mode, Modes, always_checks, is_less, known, unchecked};

/// The mode that goes along when a session goes on with `to`: what it has, as it is called there (issue 100). None
/// where nobody knows, and then the agent decides.
pub fn mode_for(from: Option<Agent>, has: Option<&Mode>, to: Agent) -> Option<Mode> {
    agentmind::modes::like(from?, &has?.id, to)
}
pub use crate::files::change::{LARGEST_EDIT, TRASH};
use agentmind::pictures::{self, Picture};
pub use agentmind::secrets::{clean as hide, outside};
pub use agentmind::skill_note::cut as cut_skill_note;
pub use agentmind::steps::Output;
use agentmind::store::Store;
pub use agentmind::store::{Done, Exchange, Lead, Marked, Party, Said};
pub use agentmind::store::{FILLERS, GOES_ON, QUOTED, clip, own_words};
pub use agentmind::suggested::{Stage, Suggestion};
pub use agentmind::team::from_computer;
pub use agentmind::team::{Mark, sent_by, teller, writer};
use agentmind::usage;
pub use agentmind::usage::{Bar, Breakdown, Cost, Part, Spent, Tokens, Usage, Window};
use agentmind::usage_by_time;
pub use agentmind::usage_by_time::{Past, Sums, Used, belongs};
/// Which changes to show. `Session` leaves only the files this session edited, also after a push or a merge.
pub use agentmind_changes::Scope as Compare;
pub use agentmind_changes::{Around, FileChange, Kind, Went};
pub use agentmind_changes::{is_full, visible};
pub use agentmind_messaging::facts::is_elsewhere;
pub use agentmind_messaging::{
    ADD_ON_MISSING, ADD_ON_OFF, ADD_ON_RELOAD, ADD_ON_STARTING, ANSWERS, AgentState, Approval, Blocked, CLAUDE_NEEDED,
    behind_newest, can_answer, CLAUDE_SILENT, codex_update, Command, CONTINUE, COPY, Event, FollowUps, Given, HowToUpdate, known_version, loads_alone, MAX_BYTES, no_answer, OLD_CODEX, Plan, program, REFUSED, RUNNING, speaker, Stopped, unsure, UpdateFailed, UpdateRan, UpdateStep, VSCODE_OFF, Wants, What as Happened, without_agents,
};
use agentmind_sync::{self as sync, Deed, Near, Network};
pub use agentmind_sync::{
    Answered, Found, INVITE_LIFE, Invited, Link, Looking, MAX_NAME, Nearby, Over, Reach, Step, Why, only_nearby,
};
pub use agentmind_sync::{Counted, Edit, LARGEST_EDIT_THERE, MOST_COUNTED, Opened, Saved, Shown, Stamp, Typed, What};
use std::collections::{HashMap, HashSet};
use std::fs::{File, TryLockError};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

pub type Reply<T> = Result<T, String>;

pub struct App {
    pub(crate) folders: Folders,
    graph: OnceLock<Graph>,
    pub(crate) agents: Arc<Agents>,
    pub(crate) team: Arc<Others>,
    /// What teammates' computers told about their messages, by the key here, and whether that is all there will be. Its
    /// `message` is the time of the message, because the key of a deleted one can go to another one.
    work: Mutex<HashMap<i64, (sync::Work, bool)>>,
    /// The last pictures of teammates' messages, by their ids.
    shown: Mutex<Vec<(String, Vec<Picture>)>>,
    /// The session whose changes were last listed, where they are and what was compared.
    known: Mutex<Option<(String, PathBuf, Compare)>>,
    seen: Mutex<Option<Overview>>,
    /// Taken while the first one is read.
    opening: Mutex<()>,
    background: Mutex<Tasks>,
    /// By the computer and the agent. Only for agents that have to be asked for them.
    task_modes: Mutex<HashMap<(String, &'static str), Vec<Mode>>>,
    choices: Arc<Choices>,
    /// Also those from before the last start.
    skills: Mutex<Arc<HashSet<String>>>,
    numbers: Mutex<HashMap<i64, String>>,
    /// Only this engine changes them.
    accounts: Mutex<Accounts>,
    /// What is left, for `others`: by the computer, and `HERE` for this one.
    left: Mutex<HashMap<String, Vec<Allowance>>>,
    /// Finished tasks by their id, see `finished::Clock`. Only in memory, so a restart begins the time anew.
    finished: Mutex<finished::Clock>,
    /// See `note_in_hand`. None until the window said it since the start.
    in_hand: Mutex<Option<Vec<String>>>,
    /// How many sessions whose folder is gone went to the archive since the window asked last.
    gone_news: Mutex<usize>,
    /// The system frees it when the program ends, also after a crash.
    _lock: File,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Followup {
    pub id: i64,
    /// The agent gets it as it was written.
    pub text: String,
    /// The teammate or the other agent session.
    pub from: Option<String>,
    /// The agent session that wrote it, as the name stands above the message in the record, so that the window reads the
    /// title and the id from it with `team::teller` and the exchange with `team::Mark::of`. None when this person or a
    /// teammate wrote it. What AgentMind itself writes to an agent has it too (ADR 0036).
    pub by: Option<String>,
    /// Why it was not delivered; none while it waits.
    pub failed: Option<String>,
    /// It may have arrived all the same, so the person looks into the session before sending it again.
    pub unsure: bool,
    /// It is too late to change or remove it.
    pub sending: bool,
    /// Its own record does not show it yet. `sending` is true as well.
    pub given: Option<Given>,
    /// `text` leaves out a secret, so it cannot be edited here.
    pub hidden: bool,
    /// This person wrote it, it waits here, and nothing in it is hidden.
    pub editable: bool,
    /// The model and the mode that it starts with, where one was chosen for it.
    pub choice: Choice,
    /// The computer it is for, when that is not this one.
    pub to: Option<(String, Way)>,
    /// When it was written, in seconds since 1970. None when nobody noted it.
    pub at: Option<i64>,
    /// While it waits on this computer: the local time at which it is given up, as `2026-01-31 14:05`.
    pub until: Option<String>,
    /// The one that the window gave it at Enter, by which it finds it in the queue.
    pub key: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    /// Until that computer can be reached, for 7 days at most. It can be reworded and removed.
    Here,
    /// It is being sent, or was sent and the answer was lost. It may have arrived, so it is too late to change it.
    Leaving,
    /// That computer has it, and it waits there until the session is free.
    There,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Detail {
    /// In local time.
    pub today: String,
    pub commits: Vec<Commit>,
    /// It has older ones than those.
    pub more_commits: bool,
    /// Paths relative to the session's folder.
    pub files: Vec<String>,
    pub queue: Vec<Followup>,
    /// Those that left the queue because their agent has them. One that is in neither was removed.
    pub sent: Vec<i64>,
    /// None when its agent writes down no tokens, or not yet.
    pub usage: Option<Usage>,
    /// Of the device with the session.
    pub left: Vec<Allowance>,
    /// None for this one.
    pub computer: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Steps {
    pub steps: Vec<graph::Step>,
    /// As a sentence.
    pub note: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct SubAgents {
    pub agents: Vec<SubAgent>,
    /// In local time.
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

/// A computer on the page Usage.
#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    /// As in `usage_by_time::Part`.
    pub n: i64,
    pub name: String,
    /// In seconds since 1970, when its numbers came the last time while it is offline. Else None, also for this one.
    pub heard: Option<i64>,
    /// Those that can start a task there, as far as is known: AgentMind reads no login.
    pub agents: Vec<Agent>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Computer {
    pub id: String,
    pub name: String,
    /// As `2026-01-31T14:05:00.000Z`. Empty if never, and for this computer.
    pub synced_at: String,
    /// It answered just now, so a task can start there.
    pub online: bool,
}

fn lock_file(folders: &Folders) -> Reply<File> {
    // Not emptied, in case Windows refuses that while another process holds the lock.
    File::options().write(true).create(true).truncate(false).open(folders.data.join("engine.lock")).map_err(text)
}

pub const HERE: &str = "here";

/// It stands beside every way to connect, because nothing asks again later (ADR 0045).
/// Where a person connects a device. What it gets is chosen once it is connected (ADR 0055).
pub const WHOLE: &str = "You choose what it gets once it is connected. In that it can do everything: open a terminal, run agents, delete sessions.";

pub const THIS_COMPUTER: &str = if cfg!(target_os = "macos") {
    "This Mac"
} else if cfg!(windows) {
    "This PC"
} else {
    "This device"
};

#[derive(Clone, PartialEq, Debug)]
pub struct Diff {
    pub text: String,
    pub cut: bool,
}

impl App {
    pub fn open(folders: Folders) -> Reply<Self> {
        Self::open_on(folders, sync::internet())
    }

    /// Nothing is connected without a team.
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
            left: Mutex::default(),
            work: Mutex::default(),
            shown: Mutex::default(),
            known: Mutex::default(),
            finished: Mutex::default(),
            in_hand: Mutex::default(),
            gone_news: Mutex::default(),
            seen: Mutex::default(),
            opening: Mutex::default(),
            background: Mutex::default(),
            task_modes: Mutex::default(),
            skills: Mutex::default(),
            _lock: lock,
        }
    }

    /// `changed` is called from background threads whenever a new `overview` is worth reading.
    pub fn start(&self, changed: impl Fn() + Clone + Send + 'static) {
        self.agents.start(&self.folders, &self.team, changed);
        let folders = self.folders.clone();
        std::thread::spawn(move || {
            match Store::open(&folders.graph()).and_then(|store| store.keep_files_of_wishes(&folders.data)) {
                Ok(()) => pictures::clean_up(&folders.data),
                Err(e) => eprintln!("agentmind: old pictures were not cleaned up: {e}"),
            }
        });
    }

    /// Where AgentMind keeps what is its own.
    pub fn data(&self) -> PathBuf {
        self.folders.data.clone()
    }

    /// A terminal in the folder of a session on another device. What this returns takes what is typed, and only `Typed::End` ends
    /// it. It says itself when that device has an older AgentMind. `mark` is as in `Start`.
    pub fn shell_there(
        &self,
        session: &str,
        mark: &str,
        size: shell::Size,
        tell: impl FnMut(Shown) + Send + 'static,
    ) -> Reply<Box<dyn Fn(Typed) + Send + Sync>> {
        let to = self.elsewhere(session)?.ok_or("That session is on this device.")?;
        self.team.shell(to, mark, size.into(), tell)
    }

    /// False when something still goes on after a while.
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

    /// With the id it has there. None for this computer.
    fn elsewhere(&self, session: &str) -> Reply<Option<(String, String)>> {
        let owner = self.graph()?.store().owner(session).map_err(text)?;
        Ok(owner.map(|(computer, _, there)| (computer, there)))
    }

    /// The open sessions of the whole team.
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

    /// Of all sessions of the chat. `messages` and `detail` take their ids too.
    pub fn sub_agents(&self, session: &str) -> Reply<SubAgents> {
        // Asked before the list, which would else miss what was read between the two.
        let complete = from_computer(session).is_some() || self.agents.caught_up();
        let (live, _) = self.live()?;
        let store = self.graph()?.store();
        let mut agents = Vec::new();
        for session in graph::chain(&store.conn, session).map_err(text)? {
            let open = live.get(&session);
            let mut own = graph::sub_agents(&store.conn, &session, open).map_err(text)?;
            for agent in own.iter_mut().filter(|agent| agent.state == SubAgentState::Working) {
                let told = open.and_then(|open| open.helpers.iter().find(|(id, _)| id == own_id(&agent.id)));
                agent.doing = self.agents.doing(&agent.id).or(told.map(|(_, doing)| doing.clone().checked()));
            }
            agents.extend(own);
        }
        agents.sort_by_key(|agent| agent.state != SubAgentState::Working);
        Ok(SubAgents { today: graph::today(&store.conn).map_err(text)?, complete, agents })
    }

    pub fn import(&self) -> Reply<Import> {
        let graph = self.graph()?;
        // Asked before the counts, which would else miss what was read between the two.
        let import = self.agents.import();
        let conn = &graph.store().conn;
        let mut agents = import::agents(conn).map_err(text)?;
        let found = self.agents.found();
        for agent in &mut agents {
            agent.found = found.iter().find(|(one, _)| *one == agent.agent).map(|(_, found)| found.clone());
        }
        Ok(Import { agents, ask: import::asks(conn).map_err(text)?, ..import })
    }

    /// How many files the import has checked, and how many there are, while one runs. Only looks at what is in memory.
    pub fn importing(&self) -> Option<(usize, usize)> {
        let import = self.agents.import();
        import.progress.filter(|_| import.reading)
    }

    /// In the background. Stores nothing twice and removes nothing.
    pub fn import_again(&self) {
        self.agents.import_again();
    }

    /// The agents that the person said yes to, here. Nothing else is asked about them.
    pub(crate) fn may_read(&self) -> Vec<Agent> {
        let found: Vec<Agent> = self.agents.found().into_iter().map(|(agent, _)| agent).collect();
        let allowed = self.graph().ok().map(|graph| import::allowed(&graph.store().conn, &found));
        allowed.and_then(Result::ok).unwrap_or_default()
    }

    /// The answer to the question about the import: of the agents found here, `on` may be read.
    pub fn answer_import(&self, on: &[Agent]) -> Reply<()> {
        let found: Vec<Agent> = self.agents.found().into_iter().map(|(agent, _)| agent).collect();
        import::answer(&self.graph()?.adder().conn, &found, on).map_err(text)?;
        self.import_again();
        Ok(())
    }

    /// On reads it at once, as Import again does. Off reads nothing new of it, and what was imported stays.
    /// A switch in Settings answers the question too, as it stands.
    pub fn import_agent(&self, agent: Agent, on: bool) -> Reply<()> {
        let found: Vec<Agent> = self.agents.found().into_iter().map(|(agent, _)| agent).collect();
        let graph = self.graph()?;
        let store = graph.adder();
        let conn = &store.conn;
        if import::asks(conn).map_err(text)?.is_some() {
            import::answer(conn, &found, &import::allowed(conn, &found).map_err(text)?).map_err(text)?;
        }
        import::choose(conn, agent, on).map_err(text)?;
        drop(store);
        if on {
            self.import_again();
        }
        Ok(())
    }

    pub fn stay_awake(&self, on: bool) {
        self.agents.stay_awake(on);
    }

    /// AgentMind keeps this computer awake now.
    pub fn holds_awake(&self) -> bool {
        self.agents.holds_awake()
    }

    /// Since when the person wants that sessions go on by themselves when they have credit again, in seconds since
    /// 1970.
    pub fn go_on_after_reset(&self, since: Option<i64>) {
        self.agents.go_on_after_reset(since);
    }

    /// How many sessions that one began may work at the same time. Writes the graph.
    pub fn start_at_once(&self, most: u8) -> Reply<()> {
        agentmind_messaging::start_at_once(&self.graph()?.store(), most).map_err(text)
    }

    /// Whether they skip the question whose account is signed in. An answer of the person to it sets that.
    pub fn any_claude_account(&self) -> bool {
        agentmind_messaging::any_claude_account(&self.folders.data)
    }

    pub fn set_any_claude_account(&self, on: bool) -> Reply<()> {
        agentmind_messaging::set_any_claude_account(&self.folders.data, on).map_err(text)
    }

    pub fn detail(&self, session: &str) -> Reply<Detail> {
        let computer = self.elsewhere(session)?.map(|(computer, _)| computer);
        let store = self.graph()?.store();
        let (queue, sent) = self.agents.queue_and_sent(&store, session).map_err(text)?;
        Ok(Detail {
            today: graph::today(&store.conn).map_err(text)?,
            commits: graph::commits(&store.conn, session).map_err(text)?,
            more_commits: graph::more_commits(&store.conn, session).map_err(text)?,
            files: graph::files(&store.conn, session).map_err(text)?,
            queue,
            sent,
            usage: usage::of(&store.conn, session).map_err(text)?,
            left: self.subscriptions_on(&store.conn, computer.as_deref())?,
            computer,
        })
    }

    /// This computer first.
    pub fn usage(&self, past: Past) -> Reply<(Used, Vec<Device>)> {
        let store = self.graph()?.adder();
        let all = store.computers().map_err(text)?;
        let apart = apart(&all, &store.removed().map_err(text)?, &self.team.near());
        let used = usage_by_time::used(&store.conn, past, |n| apart.contains(&n)).map_err(text)?;
        let sql = "SELECT n, unixepoch(synced_at) FROM computer WHERE synced_at <> ''";
        let heard: HashMap<i64, Option<i64>> = store
            .conn
            .prepare(sql)
            .and_then(|mut rows| rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .map_err(text)?;
        let agents = |id: &str| Agent::ALL.into_iter().filter(|agent| self.can_start(id, *agent)).collect();
        let others = all.into_iter().filter(|(n, _)| !apart.contains(n)).map(|(n, (id, name))| {
            let online = self.team.one(&id).is_some_and(|near| near.link.online());
            let heard = heard.get(&n).copied().flatten().filter(|_| !online);
            Device { n, name, heard, agents: agents(&id) }
        });
        let here = Device { n: usage_by_time::HERE, name: THIS_COMPUTER.into(), heard: None, agents: agents(HERE) };
        let mut devices: Vec<_> = std::iter::once(here).chain(others).collect();
        devices.sort_by_key(|device| device.n);
        Ok((used, devices))
    }

    /// None when its folder has nothing to compare.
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

    /// Refuses at once what an older AgentMind does not show.
    fn shows(&self, computer: &str) -> Reply<()> {
        self.team.one(computer).as_ref().and_then(not_shown).map_or(Ok(()), Err)
    }

    /// Whether that device does for this one all that it does for itself, so far as it is known. Only an older AgentMind does not.
    pub(crate) fn does_all(&self, computer: &str) -> Reply<()> {
        let near = self.team.one(computer).ok_or("That device is not connected.")?;
        match near.link.problem(&near.peer.name) {
            Some(why) => Err(why),
            None if near.live.does_all => Ok(()),
            None => Err(devices::cannot(&near.peer.name)),
        }
    }

    /// Its session changes there, and comes here with what that device tells next.
    fn act(&self, computer: &str, deed: Deed) -> Reply<()> {
        self.team.ask(computer, async |team| team.act(computer, deed).await)
    }

    /// An older AgentMind on that computer would only hang up.
    fn newer(&self, computer: &str) -> Reply<()> {
        self.team.one(computer).as_ref().and_then(too_old).map_or(Ok(()), Err)
    }
}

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
