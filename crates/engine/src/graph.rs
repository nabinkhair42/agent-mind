//! What the window shows, read from the graph.

pub use agentmind::live::Doing;
use agentmind::live::LONGEST_TOOL;
use agentmind::models::{self, Choice};
use agentmind::pictures;
use agentmind::secrets::clean;
pub use agentmind::steps::{Kind, Step};
use agentmind::store::{Store, clip, held};
use agentmind::subagents;
use agentmind::team::{from_computer, told_agent};
pub use agentmind::turns::Rights;
use agentmind::turns::Why;
pub use agentmind::worktree::Worktree;
use agentmind::worktree;
pub use agentmind_messaging::Agent;
use agentmind_sync::LiveSession;
use rusqlite::{Connection, InterruptHandle, OptionalExtension, Result, params, params_from_iter};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

pub(crate) const PAGE: usize = 60;

/// Three connections, so neither a slow search nor the sums of 90 days hold up opening a session.
pub struct Graph {
    pub main: Mutex<Store>,
    finder: Mutex<Store>,
    adder: Mutex<Store>,
    stop_search: InterruptHandle,
    latest_search: AtomicU64,
    /// What was read of each session, with the time of its last activity then, because reading it means sorting it.
    latest: Mutex<HashMap<String, (String, Latest)>>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Working,
    Ready,
    /// Open, but the agent does not say whether it is busy.
    Open,
    Finished,
    /// The computer it is on cannot be reached, so this one cannot tell.
    Elsewhere,
    /// AgentMind has just started, and its agent was not asked yet.
    Looking,
    /// Its agent did not answer, so nobody can tell whether it is open. `was_open` says what was known last.
    Unknown,
}

/// Why the queue of a session waits although the session is free. `App::go_on` ends it, and so does an answer of the agent.
#[derive(Clone, PartialEq, Debug)]
pub enum Paused {
    /// The person stopped the agent.
    Stopped,
    /// The last turn ended with an error.
    Error,
    /// The account has no credit left. With a local time, as `2026-01-31 14:05`, the queue goes on by itself then.
    Credit { until: Option<String> },
}

impl Paused {
    pub fn new(conn: &Connection, why: Why, until: Option<i64>) -> Result<Self> {
        Ok(match why {
            Why::Stopped => Self::Stopped,
            Why::Error => Self::Error,
            Why::Credit => {
                let sql = "SELECT strftime('%Y-%m-%d %H:%M', ?1, 'unixepoch', 'localtime')";
                Self::Credit { until: conn.prepare_cached(sql)?.query_row([until], |r| r.get(0))? }
            }
        })
    }
}

/// Open sessions by node id.
pub type LiveMap = HashMap<String, LiveSession>;

#[derive(Clone, PartialEq, Debug)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub project: String,
    /// Last activity, in seconds since 1970.
    pub at: i64,
    /// Not known for a teammate's session that is not open, when an older AgentMind sent it.
    pub agent: Option<Agent>,
    /// The name of the teammate's computer it is on. None for this one.
    pub computer: Option<String>,
    pub state: State,
    pub needs_you: Option<String>,
    pub blocked: Option<String>,
    pub folder: Option<PathBuf>,
    /// The linked worktree that `folder` is in. Never known for a teammate's session.
    pub worktree: Option<Worktree>,
    pub latest: Latest,
    /// How many of its sub-agents work now.
    pub agents_working: usize,
    /// Follow-ups that wait for delivery.
    pub queued: usize,
    /// Why its latest follow-up was not delivered, when it was not.
    pub failed: Option<String>,
    /// The follow-up that failed, or else the next one to be delivered.
    pub followup: Option<String>,
    /// The model it last used, as a person reads it. None when that is not known.
    pub model: Option<String>,
    /// How hard that model thinks, as its agent calls it, such as `high`.
    pub effort: Option<String>,
    /// With `State::Unknown`: it was open when its agent last answered.
    pub was_open: bool,
    /// It is finished, and a follow-up starts it again.
    pub goes_on: bool,
    /// The same, but only VS Code can do it, and it is closed. A follow-up waits until it is open.
    pub needs_app: bool,
    /// `App::send_now` is possible at this moment. Never for a teammate's session.
    pub joinable: bool,
    pub paused: Option<Paused>,
    /// What it goes on with, the same as before. Only with `goes_on`, and only when it is known.
    pub rights: Option<Rights>,
}

/// What a session did last, as far as the graph knows.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Latest {
    /// The first line of its latest message.
    pub line: String,
    /// The last line of its latest message when that came from the agent, because questions come at the end.
    pub ask: Option<String>,
    /// The file it edited, when that came after its latest message.
    pub file: Option<String>,
    pub files: usize,
    pub commits: usize,
}

/// An agent that a session started. Its id also opens its conversation, files and commits.
#[derive(Clone, PartialEq, Debug)]
pub struct SubAgent {
    pub id: String,
    pub task: String,
    /// What it was started as, such as `Explore`. Can be empty.
    pub role: String,
    pub state: SubAgentState,
    /// In seconds since 1970, or 0 when not known.
    pub started: i64,
    /// Last activity, in the same way.
    pub at: i64,
    /// Both again, in local time as `2026-01-31 14:05`, or empty.
    pub started_on: String,
    pub last_on: String,
    /// The sub-agent in the same list that started it. None when the session did.
    pub parent: Option<String>,
    pub files: usize,
    pub commits: usize,
    /// What it does at this moment, when it works and that is known.
    pub doing: Option<Doing>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SubAgentState {
    Working,
    /// It ended, also when it failed or was stopped.
    Finished,
    /// Nothing says that it ended, and nothing says that it still works.
    Unknown,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Commit {
    pub hash: String,
    pub message: String,
    /// When the session made it, in local time as `2026-01-31 14:05`, or empty.
    pub at: String,
}

/// A project's folder, where a new task can run.
#[derive(Clone, PartialEq, Debug)]
pub struct Folder {
    pub project: String,
    pub path: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Message {
    pub key: i64,
    pub who: String,
    pub body: String,
    /// Local time as `2026-01-31 14:05`, or empty.
    pub at: String,
    /// The seconds since the message before it.
    pub after: Option<i64>,
    /// What the session edited and committed since the message before it.
    // shortcut: the graph keeps only the latest edit of a file, so a file shows once, store every edit if that misleads.
    pub files: Vec<String>,
    pub commits: Vec<Commit>,
    /// The agent did more since the message before it, which `App::steps` can read.
    pub worked: bool,
    /// That the agent thought since the message before it. What it thought is read with `App::steps`.
    pub thought: Option<Thought>,
    /// Set for the last thing an agent said in a turn.
    pub ended: Option<Ended>,
}

/// All that an agent thought before one message.
#[derive(Clone, PartialEq, Debug)]
pub struct Thought {
    /// The latest one, or empty.
    pub title: String,
    /// None when that is not known of every thought.
    pub ms: Option<i64>,
    /// There is more to read than the title.
    pub text: bool,
}

/// The end of a turn.
#[derive(Clone, PartialEq, Debug)]
pub struct Ended {
    /// Local time as `2026-01-31 14:05`.
    pub at: String,
    /// How long the turn took, when that is known.
    pub seconds: Option<i64>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Page {
    /// The local date, to leave it out of today's times.
    pub today: String,
    pub messages: Vec<Message>,
    pub older: bool,
    pub newer: bool,
}

/// Which page of a session to read. The numbers are message keys.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Latest,
    Before(i64),
    After(i64),
    /// From this message on, for when it may have changed.
    From(i64),
    Around(i64),
}

/// Something the person asked, and how the answer begins. Both are plain text.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Question {
    /// The key of its message.
    pub key: i64,
    pub ask: String,
    /// Empty until something is said.
    pub answer: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Hit {
    /// "commit", "file", or who said the message.
    pub kind: String,
    pub at: i64,
    /// The message to open at; none for a commit or a file.
    pub message: Option<i64>,
    /// Matches are wrapped in \u{2} and \u{3}.
    pub text: String,
}

/// What a search found in one session.
#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    pub session: String,
    /// The best ones, at most `LINES`.
    pub hits: Vec<Hit>,
    /// How many more there are. None when there are more, but too many matches to count them.
    pub more: Option<usize>,
}

/// How many lines of one session a search gives, so that a long session does not hide the others.
const LINES: usize = 3;

impl Graph {
    pub fn open(path: &Path) -> Result<Self> {
        let (main, finder, adder) = (Store::open(path)?, Store::open(path)?, Store::open(path)?);
        Ok(Self {
            main: Mutex::new(main),
            stop_search: finder.conn.get_interrupt_handle(),
            finder: Mutex::new(finder),
            adder: Mutex::new(adder),
            latest_search: AtomicU64::new(0),
            latest: Mutex::default(),
        })
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        held(&self.main)
    }

    pub fn adder(&self) -> MutexGuard<'_, Store> {
        held(&self.adder)
    }

    /// Every session, latest activity first. Follow-ups are left for the caller to count.
    pub fn sessions(&self, live: &LiveMap) -> Result<Vec<Session>> {
        let store = self.store();
        let sources = sources(&store.conn)?;
        let mut known = held(&self.latest);
        // The projects of every session first, from the few project nodes: a join from each session would look up
        // two rows at random for each of them. The plus keeps SQLite from walking every node in the order of ids.
        let mut projects: HashMap<String, Vec<String>> = HashMap::new();
        let mut stmt = store
            .conn
            .prepare_cached("SELECT e.src, p.label FROM node p JOIN edge e ON e.dst = p.id AND e.rel = 'in' WHERE p.kind = 'project' ORDER BY +p.id")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (session, project) = row?;
            projects.entry(session).or_default().push(project);
        }
        let mut stmt = store.conn.prepare_cached(
            "SELECT id, label, coalesce(unixepoch(at), 0), body, at FROM node INDEXED BY node_session_list
             WHERE kind = 'session' ORDER BY at DESC, id",
        )?;
        let mut rows = stmt.query([])?;
        let mut sessions = Vec::new();
        // Many sessions share a few folders.
        let mut worktrees: HashMap<&Path, Option<Worktree>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let (id, title, at): (String, String, i64) = (row.get(0)?, row.get(1)?, row.get(2)?);
            let (open, source) = (live.get(&id), sources.get(&id));
            let (body, exact): (String, String) = (row.get(3)?, row.get(4)?);
            let used = Choice::from_body(&body);
            let Some(in_projects) = projects.get(&id) else { continue };
            let latest = match known.get(&id) {
                Some((read, latest)) if *read == exact => latest.clone(),
                _ => {
                    let latest = latest(&store.conn, &id)?;
                    known.insert(id.clone(), (exact, latest.clone()));
                    latest
                }
            };
            let folder = source.map(|s| &s.1).filter(|f| !f.as_os_str().is_empty());
            let worktree = folder.and_then(|folder| worktrees.entry(folder).or_insert_with(|| in_worktree(folder)).clone());
            for project in in_projects {
                sessions.push(Session {
                    id: id.clone(),
                    title: title.clone(),
                    project: project.clone(),
                    at,
                    computer: None,
                    agent: open.and_then(|o| Agent::named(&o.agent)).or(source.map(|s| s.0)).or_else(|| told_agent(&body)),
                    state: match open.map(|o| o.busy) {
                        Some(Some(true)) => State::Working,
                        Some(Some(false)) => State::Ready,
                        Some(None) => State::Open,
                        None if source.is_some() => State::Finished,
                        None => State::Elsewhere,
                    },
                    needs_you: open.and_then(|o| o.needs_you.as_deref().map(clean)),
                    blocked: open.and_then(refusal),
                    folder: folder.cloned(),
                    worktree: worktree.clone(),
                    latest: latest.clone(),
                    agents_working: 0,
                    queued: 0,
                    failed: None,
                    followup: None,
                    model: used.model.as_deref().map(models::name),
                    effort: used.effort.clone(),
                    was_open: false,
                    goes_on: false,
                    needs_app: false,
                    joinable: open.is_some_and(|o| o.joins && o.can_send && o.busy == Some(true) && o.needs_you.is_none()),
                    paused: None,
                    rights: None,
                });
            }
        }
        Ok(sessions)
    }

    /// Stops any search still running: only the newest one matters. `apart` has the numbers of the computers whose sessions
    /// are left out.
    pub fn search(&self, query: &str, apart: &HashSet<i64>) -> Result<Vec<Found>> {
        let turn = self.latest_search.fetch_add(1, Ordering::SeqCst) + 1;
        self.stop_search.interrupt();
        let finder = held(&self.finder);
        if turn != self.latest_search.load(Ordering::SeqCst) {
            return Ok(Vec::new());
        }
        search(&finder.conn, query, apart)
    }
}

/// Why an open session takes no follow-ups. None when it does.
pub fn refusal(open: &LiveSession) -> Option<String> {
    let why = || "This session cannot take follow-ups. Type your message in the session itself.".into();
    (!open.can_send).then(|| open.blocked.clone().unwrap_or_else(why))
}

/// How long a model may be silent between two rows of a sub-agent's transcript and still count as working.
pub(crate) const SILENT: i64 = 10 * 60;

/// `open` is the session, when it is open, and `at` the sub-agent's last activity.
// shortcut: a sub-agent that a crash cut off in the last ten minutes still counts as working when its session's agent
// does not say when it was opened, which only Claude Code does.
pub(crate) fn agent_state(body: &str, at: i64, now: i64, open: Option<&LiveSession>) -> SubAgentState {
    let Some(tools) = subagents::state(body).0 else { return SubAgentState::Finished };
    let Some(open) = open else { return SubAgentState::Unknown };
    match open.started_at.map(|opened| at >= opened) {
        Some(false) => SubAgentState::Unknown, // Left over from before the session was closed and opened again.
        // A tool can take hours, as long as the session waits for it.
        Some(true) if tools > 0 && (open.busy != Some(false) || now - at < LONGEST_TOOL) => SubAgentState::Working,
        _ if now - at < SILENT => SubAgentState::Working,
        _ => SubAgentState::Unknown,
    }
}

/// The sub-agents of a session: working ones first, then by when they started, latest first.
pub fn sub_agents(conn: &Connection, session: &str, open: Option<&LiveSession>) -> Result<Vec<SubAgent>> {
    let mut agents = conn
        .prepare_cached(
            "SELECT n.id, n.label, n.body, coalesce(unixepoch(e.at), 0), coalesce(unixepoch(n.at), 0), unixepoch('now'),
               (SELECT p.src FROM edge s JOIN edge p ON p.src = s.dst AND p.rel = 'part_of' AND p.dst = ?1 WHERE s.src = n.id AND s.rel = 'started_by'),
               (SELECT count(*) FROM edge WHERE src = n.id AND rel = 'edited'), (SELECT count(*) FROM edge WHERE src = n.id AND rel = 'committed'),
               coalesce(strftime('%Y-%m-%d %H:%M', e.at, 'localtime'), ''), coalesce(strftime('%Y-%m-%d %H:%M', n.at, 'localtime'), '')
             FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'part_of' ORDER BY e.at DESC, n.id",
        )?
        .query_map([session], |r| {
            let (body, at): (String, i64) = (r.get(2)?, r.get(4)?);
            Ok(SubAgent {
                id: r.get(0)?,
                task: r.get(1)?,
                role: subagents::state(&body).1.into(),
                state: agent_state(&body, at, r.get(5)?, open),
                started: r.get(3)?,
                at,
                started_on: r.get(9)?,
                last_on: r.get(10)?,
                parent: r.get(6)?,
                files: r.get::<_, i64>(7)? as usize,
                commits: r.get::<_, i64>(8)? as usize,
                doing: None,
            })
        })?
        .collect::<Result<Vec<_>>>()?;
    agents.sort_by_key(|agent| agent.state != SubAgentState::Working);
    Ok(agents)
}

/// How many sub-agents work in each open session that has any. One query for all.
pub fn agents_working(conn: &Connection, live: &LiveMap) -> Result<HashMap<String, usize>> {
    let mut working = HashMap::new();
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT e.dst, n.body, coalesce(unixepoch(n.at), 0), unixepoch('now') FROM edge e JOIN node n ON n.id = e.src
         WHERE e.dst IN ({}) AND e.rel = 'part_of'",
        vec!["?"; live.len()].join(", ")
    ))?;
    let mut rows = stmt.query(params_from_iter(live.keys()))?;
    while let Some(row) = rows.next()? {
        let (session, body): (String, String) = (row.get(0)?, row.get(1)?);
        if agent_state(&body, row.get(2)?, row.get(3)?, live.get(&session)) == SubAgentState::Working {
            *working.entry(session).or_default() += 1;
        }
    }
    Ok(working)
}

/// Every project, latest activity first.
pub fn projects(conn: &Connection) -> Result<Vec<String>> {
    conn.prepare_cached("SELECT label FROM node WHERE kind = 'project' ORDER BY at DESC, label")?
        .query_map([], |r| r.get(0))?
        .collect()
}

/// The worktree of a folder, with its branch as it may be shown.
fn in_worktree(folder: &Path) -> Option<Worktree> {
    let found = worktree::of(folder)?;
    Some(Worktree { branch: found.branch.as_deref().map(crate::app::shown_path), ..found })
}

/// Where a session works: in the worktree it moved into, as long as that is there.
fn place(cwd: String, worktree: String) -> PathBuf {
    if !worktree.is_empty() && Path::new(&worktree).is_dir() { worktree.into() } else { cwd.into() }
}

/// The agent and folder of every session whose transcript is on this computer.
/// The graph does not name the agent, but each agent's transcripts are named its own way.
pub fn sources(conn: &Connection) -> Result<HashMap<String, (Agent, PathBuf)>> {
    conn.prepare_cached("SELECT session, path, cwd, worktree FROM source")?
        .query_map([], |r| {
            let (session, path): (String, String) = (r.get(0)?, r.get(1)?);
            Ok((format!("session:{session}"), (Agent::of_source(&path), place(r.get(2)?, r.get(3)?))))
        })?
        .collect()
}

fn latest(conn: &Connection, session: &str) -> Result<Latest> {
    // A message and its edge carry the same time, and the edge index finds the latest time without reading every message.
    let message = conn
        .prepare_cached(
            "SELECT label, substr(body, 1, 600), substr(body, -600), at FROM node WHERE rowid = (
               SELECT n.rowid FROM edge e JOIN node n ON n.id = e.src
               WHERE e.dst = ?1 AND e.rel = 'said_in' AND e.at = (SELECT max(at) FROM edge WHERE dst = ?1 AND rel = 'said_in')
               ORDER BY n.rowid DESC LIMIT 1)",
        )?
        .query_row([session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()?;
    let (who, start, end, said): (String, String, String, String) = message.unwrap_or_default();
    // With `max`, SQLite takes the label from the same row.
    let mut newest = conn.prepare_cached(
        "SELECT count(*), coalesce(n.label, ''), coalesce(max(n.at), '') FROM edge e JOIN node n ON n.id = e.dst
         WHERE e.src = ?1 AND e.rel = ?2",
    )?;
    let mut newest = |rel| newest.query_row([session, rel], |r| Ok((r.get::<_, i64>(0)? as usize, r.get(1)?, r.get(2)?)));
    let (files, file, edited): (usize, String, String) = newest("edited")?;
    let (commits, _, _): (usize, String, String) = newest("committed")?;
    Ok(Latest {
        line: clip(&lines(if who == "user" { pictures::words(&start) } else { &start }).next().unwrap_or_default(), 200),
        ask: lines(&end).last().filter(|_| who == "assistant").map(|line| clip(&ending(line), 200)),
        file: (files > 0 && edited >= said).then_some(file),
        files,
        commits,
    })
}

/// The last sentence of a line too long for a card, so that a question is not cut off.
fn ending(line: String) -> String {
    match line.rsplit_once(". ") {
        Some((_, last)) if line.chars().count() > 100 && !last.is_empty() => last.into(),
        _ => line,
    }
}

/// The lines with words in them, without their Markdown marks.
fn lines(body: &str) -> impl Iterator<Item = String> {
    let marks = |c: char| c.is_whitespace() || "#>*-`_".contains(c);
    body.lines()
        .filter(|l| !l.trim_start().starts_with("```"))
        .map(move |l| l.trim_matches(marks))
        .filter(|l| !l.is_empty())
        .map(|l| l.replace("**", "").replace('`', ""))
}

/// Where each project was last worked on here, latest first. Folders that are gone are left out. A worktree is there for one
/// piece of work, so it stands for its project only when no agent worked anywhere else in it.
pub fn folders(conn: &Connection) -> Result<Vec<Folder>> {
    let mut found: Vec<(Folder, bool)> = Vec::new();
    let mut stmt = conn.prepare_cached(
        "SELECT p.label, src.cwd FROM source src
         JOIN node s ON s.id = 'session:' || src.session
         JOIN edge e ON e.src = s.id AND e.rel = 'in' JOIN node p ON p.id = e.dst
         WHERE src.cwd <> '' ORDER BY s.at DESC",
    )?;
    let rows = stmt.query_map([], |r| Ok(Folder { project: r.get(0)?, path: r.get(1)? }))?;
    let mut looked = HashSet::new();
    for folder in rows {
        let folder = folder?;
        if !looked.insert((folder.project.clone(), folder.path.clone())) || !Path::new(&folder.path).is_dir() {
            continue;
        }
        let passing = worktree::of(Path::new(&folder.path)).is_some();
        match found.iter_mut().find(|(known, _)| known.project == folder.project) {
            None => found.push((folder, passing)),
            Some(known) if known.1 && !passing => *known = (folder, false),
            Some(_) => {}
        }
    }
    Ok(found.into_iter().map(|(folder, _)| folder).collect())
}

/// The newest first.
// shortcut: shows the newest 500 commits, add paging if a session ever has more.
pub fn commits(conn: &Connection, session: &str) -> Result<Vec<Commit>> {
    conn.prepare_cached(
        "SELECT n.label, coalesce(strftime('%Y-%m-%d %H:%M', e.at, 'localtime'), '') FROM edge e JOIN node n ON n.id = e.dst
         WHERE e.src = ?1 AND e.rel = 'committed' ORDER BY e.at DESC, n.label LIMIT 500",
    )?
    .query_map([session], |r| Ok(commit(&r.get::<_, String>(0)?, r.get(1)?)))?
    .collect()
}

fn commit(label: &str, at: String) -> Commit {
    let (hash, message) = label.split_once(' ').unwrap_or((label, ""));
    Commit { hash: hash.into(), message: message.into(), at }
}

/// The local date.
pub fn today(conn: &Connection) -> Result<String> {
    conn.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))
}

/// Where a session on this computer runs. None when its transcript is not here.
pub fn folder(conn: &Connection, session: &str) -> Result<Option<PathBuf>> {
    conn.prepare_cached("SELECT cwd, worktree FROM source WHERE 'session:' || session = ?1 AND cwd <> '' LIMIT 1")?
        .query_row([session], |r| Ok(place(r.get(0)?, r.get(1)?)))
        .optional()
}

// shortcut: shows the newest 500 files, add paging if a session ever has more.
pub fn files(conn: &Connection, session: &str) -> Result<Vec<String>> {
    conn.prepare_cached(
        "SELECT n.label FROM edge e JOIN node n ON n.id = e.dst
         WHERE e.src = ?1 AND e.rel = 'edited' ORDER BY n.at DESC, n.label LIMIT 500",
    )?
    .query_map([session], |r| r.get(0))?
    .collect()
}

/// One page of a session, oldest message first.
pub fn messages(conn: &Connection, session: &str, place: Place) -> Result<Page> {
    let today = today(conn)?;
    let (read, older, newer) = match place {
        Place::Latest => {
            let (messages, older) = read(conn, session, "", None)?;
            (messages, older, false)
        }
        Place::Before(key) => {
            let (messages, older) = read(conn, session, "<", Some(key))?;
            (messages, older, true)
        }
        Place::After(key) => {
            let (messages, newer) = read(conn, session, ">", Some(key))?;
            (messages, true, newer)
        }
        Place::From(key) => {
            let (messages, newer) = read(conn, session, ">=", Some(key))?;
            (messages, true, newer)
        }
        Place::Around(key) => {
            let (mut messages, older) = read(conn, session, "<=", Some(key))?;
            let (after, newer) = read(conn, session, ">", Some(key))?;
            messages.extend(after);
            (messages, older, newer)
        }
    };
    Ok(Page { today, messages: with_work(conn, session, read)?, older, newer })
}

/// A message with its exact time and that of the message before it.
type Timed = (Message, String, String);

/// The message that comes after what the agent did at `at`. The older Kiro gives all of a turn the time of its question,
/// so nothing with that time was done before the question.
fn after<'a>(read: &'a mut [Timed], at: &str) -> Option<&'a mut Message> {
    let next = read.partition_point(|(_, said, _)| said.as_str() < at);
    read[next..].iter_mut().find(|(message, said, _)| message.who != "user" || said != at).map(|(message, ..)| message)
}

/// Gives every message the files, commits and thoughts since the one before it, and the end of the turn after it.
fn with_work(conn: &Connection, session: &str, mut read: Vec<Timed>) -> Result<Vec<Message>> {
    let Some(((_, first, from), (_, to, _))) = read.first().cloned().zip(read.last().cloned()) else { return Ok(Vec::new()) };
    let mut stmt = conn.prepare_cached(
        "SELECT e.rel, n.label, e.at, coalesce(strftime('%Y-%m-%d %H:%M', e.at, 'localtime'), '') FROM edge e JOIN node n ON n.id = e.dst
         WHERE e.src = ?1 AND e.rel IN ('edited', 'committed') AND e.at > ?2 AND e.at <= ?3 ORDER BY e.at, n.label",
    )?;
    let work: Vec<(String, String, String, String)> =
        stmt.query_map([session, &from, &to], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_>>()?;
    for (rel, label, at, local) in work {
        let Some(message) = after(&mut read, &at) else { continue };
        if rel == "edited" { message.files.push(label) } else { message.commits.push(commit(&label, local)) }
    }
    let mut stmt = conn.prepare_cached("SELECT at, title, ms, text FROM thought WHERE owner = ?1 AND at > ?2 AND at <= ?3 ORDER BY at, rowid")?;
    let thoughts: Vec<(String, Thought)> =
        stmt.query_map([session, &from, &to], |r| Ok((r.get(0)?, Thought { title: r.get(1)?, ms: r.get(2)?, text: r.get(3)? })))?.collect::<Result<_>>()?;
    for (at, thought) in thoughts {
        let Some(Message { thought: all, .. }) = after(&mut read, &at) else { continue };
        *all = Some(match all.take() {
            None => thought,
            Some(before) => Thought {
                title: if thought.title.is_empty() { before.title } else { thought.title },
                ms: before.ms.zip(thought.ms).map(|(a, b)| a + b),
                text: before.text || thought.text,
            },
        });
    }
    let mut stmt = conn.prepare_cached("SELECT at FROM worked WHERE owner = ?1 AND at > ?2 AND at <= ?3")?;
    for at in stmt.query_map([session, &from, &to], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>>>()? {
        if let Some(message) = after(&mut read, &at) {
            message.worked = true;
        }
    }
    // What was read before the graph noted this: nothing takes a minute without a step. A teammate's id has `:@` in it.
    for (message, ..) in read.iter_mut().filter(|_| !session.contains(":@")) {
        message.worked |= message.who != "user" && message.after.is_some_and(|after| after >= 60);
    }
    // Until something else was said, which may be on the next page.
    let mut stmt = conn.prepare_cached(
        "SELECT ended, coalesce(strftime('%Y-%m-%d %H:%M', ended, 'localtime'), ''), (ms + 500) / 1000 FROM turn_time WHERE owner = ?1 AND ended >= ?2
           AND ended < coalesce((SELECT min(at) FROM edge WHERE dst = ?1 AND rel = 'said_in' AND at > ?3), '~') ORDER BY ended",
    )?;
    let turns: Vec<(String, Ended)> =
        stmt.query_map([session, &first, &to], |r| Ok((r.get(0)?, Ended { at: r.get(1)?, seconds: r.get(2)? })))?.collect::<Result<_>>()?;
    for (at, ended) in turns {
        let next = read.partition_point(|(_, said, _)| *said <= at);
        let message = &mut read[next.max(1) - 1].0;
        // A turn in which nothing was said does not count for the one before it.
        if message.who != "user" && message.ended.is_none() {
            message.ended = Some(ended);
        }
    }
    Ok(read.into_iter().map(|(message, _, _)| message).collect())
}

/// The session or sub-agent a message belongs to, or nothing when the message is gone.
pub fn owner(conn: &Connection, message: i64) -> Result<String> {
    let sql = "SELECT e.dst FROM edge e JOIN node n ON n.id = e.src WHERE n.rowid = ?1 AND e.rel = 'said_in'";
    Ok(conn.prepare_cached(sql)?.query_row([message], |r| r.get(0)).optional()?.unwrap_or_default())
}

/// The id of the node in a row.
pub fn node_id(conn: &Connection, row: i64) -> Result<String> {
    conn.prepare_cached("SELECT id FROM node WHERE rowid = ?1")?.query_row([row], |r| r.get(0))
}

/// The files and commits that the graph has between a message and the one before it.
pub fn changed(conn: &Connection, message: i64) -> Result<Vec<Step>> {
    conn.prepare_cached(
        "WITH here AS (SELECT e.dst AS owner, e.at AS at FROM edge e JOIN node n ON n.id = e.src WHERE n.rowid = ?1 AND e.rel = 'said_in'),
           before AS (SELECT coalesce(max(e.at), '') AS at FROM edge e, here WHERE e.dst = here.owner AND e.rel = 'said_in' AND e.at < here.at)
         SELECT e.rel, n.label FROM here, before, edge e JOIN node n ON n.id = e.dst
         WHERE e.src = here.owner AND e.rel IN ('edited', 'committed') AND e.at > before.at AND e.at <= here.at ORDER BY e.at, n.label",
    )?
    .query_map([message], |r| {
        let (rel, label): (String, String) = (r.get(0)?, r.get(1)?);
        Ok(if rel == "edited" {
            Step::new(Kind::Changed, &label)
        } else {
            let Commit { hash, message, .. } = commit(&label, String::new());
            Step { more: hash, ..Step::new(Kind::Committed, &message) }
        })
    })?
    .collect()
}

/// What the person asked in a session, oldest first: everything, or from one question on.
pub fn questions(conn: &Connection, session: &str, from: Option<i64>) -> Result<Vec<Question>> {
    // Who spoke first, without the texts: most messages are neither a question nor the start of an answer.
    // The time alone comes first, because only that is in the index: the messages before it are never looked at.
    let said: Vec<(i64, bool)> = conn
        .prepare_cached(
            "SELECT n.rowid, n.label = 'user' FROM edge e JOIN node n ON n.id = e.src
             WHERE e.dst = ?1 AND e.rel = 'said_in' AND e.at >= coalesce((SELECT at FROM node WHERE rowid = ?2), '')
               AND (?2 IS NULL OR (e.at, n.rowid) >= (SELECT at, rowid FROM node WHERE rowid = ?2))
             ORDER BY e.at, n.rowid",
        )?
        .query_map(params![session, from], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_>>()?;
    if said.is_empty() && from.is_some() {
        // That question is gone.
        return questions(conn, session, None);
    }
    let mut body = conn.prepare_cached("SELECT substr(body, 1, 600) FROM node WHERE rowid = ?1")?;
    let mut body = |key: i64| body.query_row([key], |r| r.get::<_, String>(0));
    let asked = said.iter().enumerate().filter(|(_, (_, you))| *you);
    asked
        .map(|(ix, &(key, _))| {
            let ask = body(key)?;
            let ask = pictures::words(&ask);
            let answer = said.get(ix + 1).filter(|(_, you)| !you).map_or(Ok(String::new()), |&(key, _)| body(key))?;
            Ok(Question {
                key,
                ask: clip(&lines(ask).next().unwrap_or_else(|| ask.trim().into()), 200),
                answer: clip(&lines(&answer).collect::<Vec<_>>().join(" "), 300),
            })
        })
        .collect()
}

/// Reads up to a page from `key` in one direction, and says whether there is more that way.
fn read(conn: &Connection, session: &str, from: &str, key: Option<i64>) -> Result<(Vec<Timed>, bool)> {
    let order = if from.starts_with('>') { "ASC" } else { "DESC" };
    let bound = if from.is_empty() {
        "?2 IS NULL".to_string()
    } else {
        format!("(t, r) {from} (SELECT at, rowid FROM node WHERE rowid = ?2)")
    };
    // Picks the rows first, so sorting a long session never carries its message bodies.
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT m.rowid, m.label, m.body, coalesce(strftime('%Y-%m-%d %H:%M', t, 'localtime'), ''), unixepoch(t) - unixepoch(before), t,
           coalesce(before, '')
         FROM (
           SELECT * FROM (
             SELECT n.rowid AS r, n.at AS t, lag(n.at) OVER (ORDER BY n.at, n.rowid) AS before
             FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in')
           WHERE {bound} ORDER BY t {order}, r {order} LIMIT {})
         JOIN node m ON m.rowid = r ORDER BY t {order}, r {order}",
        PAGE + 1
    ))?;
    let mut messages = stmt
        .query_map(params![session, key], |r| {
            let (files, commits, worked, thought, ended) = (Vec::new(), Vec::new(), false, None, None);
            let message = Message { key: r.get(0)?, who: r.get(1)?, body: r.get(2)?, at: r.get(3)?, after: r.get(4)?, files, commits, worked, thought, ended };
            Ok((message, r.get(5)?, r.get(6)?))
        })?
        .collect::<Result<Vec<_>>>()?;
    let more = messages.len() > PAGE;
    messages.truncate(PAGE);
    if order == "DESC" {
        messages.reverse();
    }
    Ok((messages, more))
}

/// Wraps the words of a name in which the query stands, as the messages have it.
fn marked(name: &str, query: &str) -> String {
    // SQLite's `lower` knows only these letters too, and every place stays the same.
    let (low, query) = (name.to_ascii_lowercase(), query.to_ascii_lowercase());
    let (mut text, mut from) = (String::new(), 0);
    for (at, _) in low.match_indices(&query) {
        if at >= from {
            let end = at + query.len();
            let end = name[end..].find(|c: char| !c.is_alphanumeric()).map_or(name.len(), |more| end + more);
            text += &format!("{}\u{2}{}\u{3}", &name[from..at], &name[at..end]);
            from = end;
        }
    }
    text + &name[from..]
}

/// Sessions with matching commits or files, newest first, then those with matching messages, best first.
fn search(conn: &Connection, query: &str, apart: &HashSet<i64>) -> Result<Vec<Found>> {
    // shortcut: past this many matches a session's lines are no longer counted, nor is a session found that has only
    // weaker ones, look up the session of every match if that is ever missed.
    const NAMES: usize = 1_000;
    const MESSAGES: usize = 20_000;
    let words: Vec<&str> = query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // One letter matches nearly everything and helps nobody.
    if words.iter().all(|w| w.chars().count() < 2) {
        return Ok(Vec::new());
    }
    #[derive(Default)]
    struct Matches {
        names: Vec<Hit>,
        messages: usize,
        count: usize,
    }
    let (mut order, mut found): (Vec<String>, HashMap<String, Matches>) = Default::default();
    let left_out = |session: &str| from_computer(session).is_some_and(|n| apart.contains(&n));

    // Each kind is read from its own small index, newest first, until enough match: a common word stops early, and a
    // rare one never reads the table.
    let newest = |kind: &str| {
        format!(
            "SELECT e.src, '{kind}', coalesce(unixepoch(n.at), 0), n.label, n.at
             FROM node n INDEXED BY node_{kind}_scan JOIN edge e ON e.dst = n.id AND e.rel IN ('committed', 'edited')
             WHERE n.kind = '{kind}' AND e.src LIKE 'session:%' AND instr(lower(n.label), lower(?1)) > 0 ORDER BY n.at DESC LIMIT {NAMES}"
        )
    };
    let mut stmt = conn.prepare_cached(&format!("SELECT * FROM ({}) UNION ALL SELECT * FROM ({}) ORDER BY 5 DESC, 1 LIMIT {NAMES}", newest("commit"), newest("file")))?;
    let mut rows = stmt.query([query.trim()])?;
    let mut read = 0;
    while let Some(row) = rows.next()? {
        read += 1;
        let session: String = row.get(0)?;
        if left_out(&session) {
            continue;
        }
        if !found.contains_key(&session) {
            if order.len() == 10 {
                continue;
            }
            order.push(session.clone());
        }
        let matches = found.entry(session).or_default();
        matches.count += 1;
        if matches.names.len() < LINES {
            matches.names.push(Hit { kind: row.get(1)?, at: row.get(2)?, message: None, text: marked(row.get_ref(3)?.as_str()?, query.trim()) });
        }
    }
    let mut cut = read == NAMES;

    // Quoting keeps user text from being read as FTS syntax; `*` finds the word still being typed.
    // shortcut: the best match is only known once every match is ranked, about a second for a word in 700,000 messages,
    // rank only the newest matches if that is too slow, which can miss a better old one.
    let terms: String = words.iter().map(|w| format!("\"{w}\"* ")).collect();
    let terms = format!("body : ({terms})");
    // The time stands on the edge too, where reading it does not touch the text of the message.
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT f.rowid, f.rank, e.dst, e.at FROM node_fts f CROSS JOIN node n ON n.rowid = f.rowid CROSS JOIN edge e ON e.src = n.id AND e.rel = 'said_in'
         WHERE node_fts MATCH ?1 ORDER BY f.rank LIMIT {MESSAGES}"
    ))?;
    let mut rows = stmt.query([&terms])?;
    let (mut read, mut best) = (0, Vec::new());
    while let Some(row) = rows.next()? {
        read += 1;
        let session = row.get_ref(2)?.as_str()?;
        if left_out(session) || best.len() == 50 && !found.contains_key(session) {
            continue;
        }
        let matches = found.entry(session.into()).or_default();
        matches.count += 1;
        if matches.messages < LINES && best.len() < 50 {
            matches.messages += 1;
            best.push((row.get::<_, f64>(1)?, row.get::<_, String>(3)?, row.get::<_, i64>(0)?, session.to_string()));
        }
    }
    cut |= read == MESSAGES;
    // Of equal ones the newest first.
    best.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| b.1.cmp(&a.1)));

    // Only now the text around the words that match, for the few messages that are shown.
    let keys = format!("{:?}", best.iter().map(|b| b.2).collect::<Vec<_>>());
    let mut texts = conn
        .prepare_cached(
            "SELECT f.rowid, n.label, coalesce(unixepoch(n.at), 0), snippet(node_fts, 1, char(2), char(3), '…', 16)
             FROM node_fts f CROSS JOIN node n ON n.rowid = f.rowid WHERE node_fts MATCH ?1 AND +f.rowid IN (SELECT value FROM json_each(?2))",
        )?
        .query_map([&terms, &keys], |r| {
            let key = r.get(0)?;
            // Between the marks when somebody looks for this word.
            let text = r.get::<_, String>(3)?.replace("[\u{2}Picture\u{3}]", "\u{2}Picture\u{3}").replace("[Picture]", "Picture");
            Ok((key, Hit { kind: r.get(1)?, at: r.get(2)?, message: Some(key), text }))
        })?
        .collect::<Result<HashMap<i64, Hit>>>()?;
    let mut messages: HashMap<String, Vec<Hit>> = HashMap::new();
    for (.., key, session) in best {
        if !order.contains(&session) {
            order.push(session.clone());
        }
        messages.entry(session).or_default().extend(texts.remove(&key));
    }
    let gather = |session: String| {
        let Matches { names: mut hits, count, .. } = found.remove(&session).unwrap_or_default();
        let messages = messages.remove(&session).unwrap_or_default();
        // Names of commits and files leave room for what was said.
        hits.truncate(LINES - messages.len().min(LINES - 1));
        hits.extend(messages);
        hits.truncate(LINES);
        let more = count - hits.len();
        Found { session, hits, more: (more == 0 || !cut).then_some(more) }
    };
    Ok(order.into_iter().map(gather).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::store::{put_edge, put_node};

    fn graph(name: &str) -> Graph {
        let path = std::env::temp_dir().join(format!("agentmind-graph-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let graph = Graph::open(&path).unwrap();
        let mut store = graph.store();
        let tx = store.conn.transaction().unwrap();
        for (project, at) in [("me/old", "2026-01-01"), ("me/new", "2026-03-01"), ("me/empty", "2025-01-01")] {
            put_node(&tx, &format!("project:{project}"), "project", project, "", at).unwrap();
        }
        for (id, project, at) in [("a", "me/new", "2026-02-01"), ("b", "me/new", "2026-03-01"), ("c", "me/old", "2026-01-01")] {
            let used = if id == "a" { "gpt-6-sol\nhigh" } else { "" };
            put_node(&tx, &format!("session:{id}"), "session", &format!("Title {id}"), used, at).unwrap();
            put_edge(&tx, &format!("session:{id}"), "in", &format!("project:{project}"), at).unwrap();
        }
        for i in 0..150 {
            // Every ten messages share a time, so paging has to break ties.
            let (id, at) = (format!("message:a:{i}"), format!("2026-02-01T00:{:02}", i / 10));
            put_node(&tx, &id, "message", "user", &format!("note {i} about coupons"), &at).unwrap();
            put_edge(&tx, &id, "said_in", "session:a", &at).unwrap();
        }
        put_node(&tx, "commit:x", "commit", "1a2b3c4 Add coupons", "", "2026-02-01").unwrap();
        put_edge(&tx, "session:a", "committed", "commit:x", "2026-02-01").unwrap();
        for (path, session, cwd) in [("/x/rollout-1.jsonl", "a", "/"), ("/x/b.jsonl", "b", "/no/such/folder")] {
            tx.execute(
                "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)",
                [path, session, cwd],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        drop(store);
        graph
    }

    #[test]
    fn sessions_are_newest_first_with_their_state_and_latest_line() {
        let graph = graph("sessions");
        let live = LiveMap::from([(
            "session:b".into(),
            LiveSession {
                agent: "claude".into(),
                session: "b".into(),
                busy: Some(true),
                started_at: None,
                needs_you: Some("Use password=zebrafish1?".into()),
                can_send: true,
                blocked: None,
                paused: None,
                joins: true,
            },
        )]);
        let sessions = graph.sessions(&live).unwrap();
        let used = |id: &str| sessions.iter().find(|s| s.id == id).map(|s| (s.model.as_deref(), s.effort.as_deref())).unwrap();
        assert_eq!((used("session:a"), used("session:b")), ((Some("GPT 6 Sol"), Some("high")), (None, None)));
        assert!(!sessions[0].joinable, "it waits for the person");
        let got: Vec<_> = sessions.iter().map(|s| (s.id.as_str(), s.project.as_str(), s.state, s.agent)).collect();
        assert_eq!(
            got,
            [
                ("session:b", "me/new", State::Working, Some(Agent::Claude)),
                ("session:a", "me/new", State::Finished, Some(Agent::Codex)),
                ("session:c", "me/old", State::Elsewhere, None),
            ]
        );
        assert_eq!(sessions[0].needs_you.as_deref(), Some("Use password=[secret removed: password]"));
        assert_eq!(sessions[1].latest.line, "note 149 about coupons");
        assert_eq!(projects(&graph.store().conn).unwrap(), ["me/new", "me/old", "me/empty"]);

        // The second one comes within the same second.
        for (at, line) in [("2026-02-02T10:00:00.100Z", "Newer"), ("2026-02-02T10:00:00.900Z", "Newest")] {
            let mut store = graph.store();
            let tx = store.conn.transaction().unwrap();
            put_node(&tx, &format!("message:a:{line}"), "message", "user", &format!("## {line}"), at).unwrap();
            put_edge(&tx, &format!("message:a:{line}"), "said_in", "session:a", at).unwrap();
            put_node(&tx, "session:a", "session", "Title a", "", at).unwrap();
            tx.commit().unwrap();
            drop(store);
            assert_eq!(graph.sessions(&live).unwrap()[1].latest.line, line);
        }
    }

    /// The queries as they were before they were made faster for a large graph.
    #[test]
    fn faster_queries_answer_the_same() {
        let graph = graph("same");
        let mut store = graph.store();
        let tx = store.conn.transaction().unwrap();
        for i in 0..60 {
            let (session, at) = (format!("session:{}{i}", if i % 3 == 0 { "@1/" } else { "" }), format!("2026-04-01T00:{:02}", i / 4));
            put_node(&tx, &session, "session", &format!("Title {i}"), "", &at).unwrap();
            // Some are in two projects, and some in none.
            for project in ["me/old", "me/new"].iter().take(i % 4) {
                put_edge(&tx, &session, "in", &format!("project:{project}"), &at).unwrap();
            }
            for m in 0..i % 7 {
                // Out of order, some at the same time and some without one.
                let (id, at) = (format!("message:{i}:{m}"), if m == 5 { String::new() } else { format!("2026-04-01T00:{:02}", (m * 5) % 4) });
                put_node(&tx, &id, "message", "assistant", &format!("answer {m}"), &at).unwrap();
                put_edge(&tx, &id, "said_in", &session, &at).unwrap();
            }
            for (n, (kind, rel)) in [("commit", "committed"), ("file", "edited")].into_iter().enumerate() {
                let (id, at) = (format!("{kind}:{i}"), format!("2026-04-02T{:02}:{n}{}", (i * 7) % 24, i % 10));
                put_node(&tx, &id, kind, &format!("{kind} Cart{} {i}", i % 5), "", &at).unwrap();
                for session in [&session, "session:a"] {
                    put_edge(&tx, session, rel, &id, &at).unwrap();
                }
            }
        }
        tx.commit().unwrap();
        type Listed = (String, String, String, i64, String);
        let old: Vec<Listed> = store
            .conn
            .prepare(
                "SELECT s.id, s.label, p.label, coalesce(unixepoch(s.at), 0), coalesce((SELECT n.body FROM edge e JOIN node n ON n.id = e.src
                   WHERE e.dst = s.id AND e.rel = 'said_in' ORDER BY n.at DESC, n.rowid DESC LIMIT 1), '')
                 FROM node s JOIN edge e ON e.src = s.id AND e.rel = 'in' JOIN node p ON p.id = e.dst
                 WHERE s.kind = 'session' ORDER BY s.at DESC, s.id, p.id",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
            .unwrap()
            .collect::<Result<_>>()
            .unwrap();
        let found = |label: &str| -> Vec<(String, String)> {
            let sql = "SELECT s.id, n.label FROM node n JOIN edge e ON e.dst = n.id AND e.rel IN ('committed', 'edited') JOIN node s ON s.id = e.src
                 WHERE n.kind IN ('commit', 'file') AND s.kind = 'session' AND instr(lower(n.label), lower(?1)) > 0 ORDER BY n.at DESC, s.id";
            let all: Vec<(String, String)> = store.conn.prepare(sql).unwrap().query_map([label], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_>>().unwrap();
            let mut sessions: Vec<&String> = Vec::new();
            for (session, _) in &all {
                if !sessions.contains(&session) {
                    sessions.push(session);
                }
            }
            sessions.into_iter().take(10).flat_map(|s| all.iter().filter(move |(of, _)| of == s).take(LINES)).cloned().collect()
        };
        let wanted = ["cart", "CART3", "commit cart1", "file", "Cart2 7", "nowhere"].map(|q| (q, found(q)));
        drop(store);
        let new: Vec<Listed> = graph.sessions(&LiveMap::new()).unwrap().into_iter().map(|s| (s.id, s.title, s.project, s.at, s.latest.line)).collect();
        assert!(new.len() > 60);
        assert_eq!(new, old);
        for (query, want) in wanted {
            let hits = graph.search(query, &HashSet::new()).unwrap().into_iter().flat_map(|f| f.hits.into_iter().map(move |h| (f.session.clone(), h)));
            assert_eq!(hits.filter(|(_, h)| h.message.is_none()).map(|(s, h)| (s, h.text.replace(['\u{2}', '\u{3}'], ""))).collect::<Vec<_>>(), want, "{query}");
        }
    }

    #[test]
    fn a_sub_agent_works_only_while_the_facts_say_so() {
        let live = |started_at| LiveSession { started_at, ..LiveSession::default() };
        let now = 100_000;
        for (body, at, open, want) in [
            ("ended\nExplore", now, Some(live(Some(0))), SubAgentState::Finished),
            ("ended", now, None, SubAgentState::Finished),
            ("0", now - 5, Some(live(Some(0))), SubAgentState::Working),
            ("0", now - 5, Some(live(None)), SubAgentState::Working),
            ("0", now - 5, None, SubAgentState::Unknown),
            // Silent for an hour: a tool can take that long, a model cannot.
            ("2", now - 3600, Some(live(Some(0))), SubAgentState::Working),
            ("0", now - 3600, Some(live(Some(0))), SubAgentState::Unknown),
            ("2", now - 3600, Some(live(None)), SubAgentState::Unknown),
            // While the session waits itself, a tool that long was cut off.
            ("2", now - 3599, Some(LiveSession { busy: Some(false), ..live(Some(0)) }), SubAgentState::Working),
            ("2", now - 3600, Some(LiveSession { busy: Some(false), ..live(Some(0)) }), SubAgentState::Unknown),
            // From before the session was opened again.
            ("2", now - 5, Some(live(Some(now - 1))), SubAgentState::Unknown),
            ("nonsense", 0, Some(live(Some(0))), SubAgentState::Unknown),
        ] {
            assert_eq!(agent_state(body, at, now, open.as_ref()), want, "{body} {at} {open:?}");
        }
    }

    #[test]
    fn three_hundred_sub_agents_are_listed_quickly_and_working_ones_first() {
        let graph = graph("agents");
        let mut store = graph.store();
        let now: String = store.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')", [], |r| r.get(0)).unwrap();
        let tx = store.conn.transaction().unwrap();
        for session in ["a", "b"] {
            for i in 0..300 {
                let (id, session) = (format!("subagent:{session}/{i}"), format!("session:{session}"));
                let state = if i % 100 == 7 { "1" } else { "ended" };
                put_node(&tx, &id, "subagent", &format!("Task {i}"), &format!("{state}\nExplore"), &now).unwrap();
                put_edge(&tx, &id, "part_of", &session, &format!("2026-02-01T{:02}:{:02}:00Z", i / 60, i % 60)).unwrap();
                for n in 0..20 {
                    put_node(&tx, &format!("file:p:{n}"), "file", &format!("src/{n}.rs"), "", &now).unwrap();
                    put_edge(&tx, &id, "edited", &format!("file:p:{n}"), &now).unwrap();
                }
                for n in 0..if i == 7 { 70 } else { 2 } {
                    put_node(&tx, &format!("sub{id}:{n}"), "submessage", "assistant", "Text about coupons", &now).unwrap();
                    put_edge(&tx, &format!("sub{id}:{n}"), "said_in", &id, &now).unwrap();
                }
            }
        }
        for parent in ["subagent:a/7", "subagent:b/7", "subagent:a/none"] {
            put_edge(&tx, "subagent:a/8", "started_by", parent, &now).unwrap();
        }
        tx.commit().unwrap();

        let live = LiveMap::from([("session:a".into(), LiveSession::default()), ("session:c".into(), LiveSession::default())]);
        let begun = std::time::Instant::now();
        let agents = sub_agents(&store.conn, "session:a", live.get("session:a")).unwrap();
        let listed = begun.elapsed();
        let working = agents_working(&store.conn, &live).unwrap();
        println!("300 sub-agents: listed in {listed:?}, counted in {:?}", begun.elapsed() - listed);
        assert!(cfg!(debug_assertions) || listed.as_millis() < 30, "{listed:?}");
        assert_eq!(working, HashMap::from([("session:a".into(), 3)]), "not the ones of a closed session");
        assert_eq!(agents.iter().take(4).map(|a| a.task.as_str()).collect::<Vec<_>>(), ["Task 207", "Task 107", "Task 7", "Task 299"]);
        assert_eq!((agents.len(), agents[0].files, agents[0].commits, agents[0].role.as_str()), (300, 20, 0, "Explore"));
        let nested: Vec<_> = agents.iter().filter_map(|a| Some((a.id.as_str(), a.parent.as_deref()?))).collect();
        assert_eq!(nested, [("subagent:a/8", "subagent:a/7")]);

        let page = messages(&store.conn, "subagent:a/7", Place::Latest).unwrap();
        assert_eq!((page.messages.len(), page.older, files(&store.conn, "subagent:a/7").unwrap().len()), (60, true, 20));
        drop(store);
        // Many messages of sub-agents, and still only sessions here.
        assert_eq!(graph.sessions(&live).unwrap().len(), 3);
        assert_eq!(graph.search("coupons", &HashSet::new()).unwrap()[0].more, Some(148));
    }

    #[test]
    fn a_line_is_plain_text() {
        assert_eq!(lines("```rust\n\n## The **cart** uses `cents`\n\n- more?\n").collect::<Vec<_>>(), ["The cart uses cents", "more?"]);
        let long = format!("{}. And the old orders?", "word ".repeat(30));
        assert_eq!(ending(long), "And the old orders?");
        assert_eq!(ending("Done. More?".into()), "Done. More?");
    }

    #[test]
    fn folders_that_are_gone_are_not_offered() {
        let graph = graph("folders");
        let found = folders(&graph.store().conn).unwrap();
        assert_eq!(found, [Folder { project: "me/new".into(), path: "/".into() }]);
    }

    #[test]
    fn a_worktree_does_not_take_the_place_of_its_project() {
        let graph = graph("worktree folders");
        let dir = std::env::temp_dir().join(format!("agentmind-graph-worktree-{}", std::process::id()));
        let (main, side) = (dir.join("shop"), dir.join("side"));
        for folder in [main.join(".git/worktrees/side"), side.clone()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(main.join(".git/worktrees/side/HEAD"), "ref: refs/heads/me/cart\n").unwrap();
        std::fs::write(side.join(".git"), format!("gitdir: {}\n", main.join(".git/worktrees/side").display())).unwrap();
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let place = |session: &str, cwd: &Path, worktree: &str| {
            graph.store().conn.execute("UPDATE source SET cwd = ?2, worktree = ?3 WHERE session = ?1", [session, &text(cwd), worktree]).unwrap();
        };
        place("a", &main, "");
        place("b", &side, "");
        assert_eq!(folders(&graph.store().conn).unwrap(), [Folder { project: "me/new".into(), path: text(&main) }], "although the other one is newer");
        let marks = || -> Vec<_> {
            let sessions = graph.sessions(&LiveMap::new()).unwrap();
            sessions.into_iter().filter(|s| s.project == "me/new").map(|s| (s.id, s.worktree.map(|w| (w.main, w.branch)))).collect()
        };
        let mark = || Some((Some(main.clone()), Some("me/cart".to_string())));
        assert_eq!(marks(), [("session:b".to_string(), mark()), ("session:a".to_string(), None)]);
        place("a", &main, &text(&side));
        assert_eq!((marks()[1].1.clone(), folder(&graph.store().conn, "session:a").unwrap()), (mark(), Some(side.clone())), "it moved there");
        std::fs::remove_dir_all(&side).unwrap();
        assert_eq!((marks()[1].1.clone(), folder(&graph.store().conn, "session:a").unwrap()), (None, Some(main.clone())), "and that is gone");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn paging_reads_every_message_once_and_in_order() {
        let graph = graph("page");
        let store = graph.store();
        let page = |place| messages(&store.conn, "session:a", place).unwrap();
        let mut all = page(Place::Latest);
        assert_eq!(all.messages.last().unwrap().body, "note 149 about coupons");
        while all.older {
            let mut before = page(Place::Before(all.messages[0].key));
            before.messages.append(&mut all.messages);
            all = before;
        }
        let bodies: Vec<_> = all.messages.iter().map(|m| m.body.clone()).collect();
        assert_eq!(bodies, (0..150).map(|i| format!("note {i} about coupons")).collect::<Vec<_>>());

        let middle = page(Place::Around(all.messages[75].key));
        assert!(middle.older && middle.newer);
        assert_eq!(middle.messages[59].body, "note 75 about coupons");
        let end = page(Place::After(all.messages[140].key));
        assert_eq!((end.messages.len(), end.newer), (9, false));
    }

    #[test]
    fn work_with_the_time_of_its_question_stands_above_the_answer() {
        let (graph, at) = (graph("same-time"), "2026-03-01T10:00:00.000Z");
        let mut store = graph.store();
        let tx = store.conn.transaction().unwrap();
        for (key, who) in [("0", "user"), ("1", "assistant")] {
            let id = format!("message:b:{key}");
            put_node(&tx, &id, "message", who, "Text", at).unwrap();
            put_edge(&tx, &id, "said_in", "session:b", at).unwrap();
        }
        put_node(&tx, "file:b", "file", "src/cart.rs", "", at).unwrap();
        put_edge(&tx, "session:b", "edited", "file:b", at).unwrap();
        tx.commit().unwrap();
        let all = messages(&store.conn, "session:b", Place::Latest).unwrap().messages;
        assert_eq!(all.iter().map(|m| m.files.len()).collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn a_message_has_the_work_since_the_one_before_it() {
        let graph = graph("work");
        let mut store = graph.store();
        let tx = store.conn.transaction().unwrap();
        for (key, who, at) in [("0", "user", "10:00:00"), ("1", "assistant", "10:04:10"), ("2", "assistant", "10:05:00")] {
            let (id, at) = (format!("message:b:{key}"), format!("2026-03-01T{at}.000Z"));
            put_node(&tx, &id, "message", who, "Text", &at).unwrap();
            put_edge(&tx, &id, "said_in", "session:b", &at).unwrap();
        }
        for (id, kind, label, rel, at) in [
            ("file:b", "file", "src/cart.rs", "edited", "10:02:00"),
            ("commit:b", "commit", "1a2b3c4 Round once", "committed", "10:04:10"),
            // Nothing was said after it yet.
            ("file:c", "file", "src/late.rs", "edited", "10:06:00"),
        ] {
            let at = format!("2026-03-01T{at}.000Z");
            put_node(&tx, id, kind, label, "", &at).unwrap();
            put_edge(&tx, "session:b", rel, id, &at).unwrap();
        }
        tx.commit().unwrap();
        let read = |place| messages(&store.conn, "session:b", place).unwrap().messages;
        let all = read(Place::Latest);
        assert_eq!(all.iter().map(|m| m.after).collect::<Vec<_>>(), [None, Some(250), Some(50)]);
        assert_eq!(all[1].files, ["src/cart.rs"]);
        assert_eq!(all[1].commits[0].message, "Round once");
        assert!(all[0].files.is_empty() && all[2].files.is_empty() && all[2].commits.is_empty());
        // The same when the page starts there.
        assert_eq!(read(Place::After(all[0].key))[..], all[1..]);
        assert_eq!(read(Place::From(all[1].key))[..], all[1..]);
        assert!(all[1].worked && !all[2].worked, "nothing takes four minutes without a step");
        let made: Vec<_> = changed(&store.conn, all[1].key).unwrap().into_iter().map(|step| (step.kind, step.text, step.more)).collect();
        assert_eq!(made, [(Kind::Changed, "src/cart.rs".into(), String::new()), (Kind::Committed, "Round once".into(), "1a2b3c4".into())]);
        assert_eq!(owner(&store.conn, all[1].key).unwrap(), "session:b");

        // What the reader notes about thoughts, steps and turns.
        store
            .conn
            .execute_batch(
                "INSERT INTO thought(owner, key, at, title, ms, text) VALUES
                   ('session:b', '1', '2026-03-01T10:01:00.000Z', 'Counting', 2000, 1), ('session:b', '2', '2026-03-01T10:02:00.000Z', '', 1500, 0),
                   ('session:b', '3', '2026-03-01T10:05:00.000Z', '', NULL, 0);
                 INSERT INTO worked VALUES ('session:b', '2026-03-01T10:04:30.000Z');
                 INSERT INTO turn_time VALUES ('session:b', '2026-03-01T10:05:01.000Z', 301000, 1);",
            )
            .unwrap();
        let read = |place| messages(&store.conn, "session:b", place).unwrap().messages;
        let all = read(Place::Latest);
        let thought = |title: &str, ms, text| Some(Thought { title: title.into(), ms, text });
        assert_eq!(all.iter().map(|m| m.thought.clone()).collect::<Vec<_>>(), [None, thought("Counting", Some(3500), true), thought("", None, false)]);
        assert!(all[2].worked);
        assert_eq!(all.iter().map(|m| m.ended.as_ref().and_then(|ended| ended.seconds)).collect::<Vec<_>>(), [None, None, Some(301)]);
    }

    #[test]
    fn questions_come_with_the_start_of_their_answer() {
        let graph = graph("questions");
        let say = |key: &str, who: &str, body: &str, at: &str| {
            let mut store = graph.store();
            let tx = store.conn.transaction().unwrap();
            let (id, at) = (format!("message:b:{key}"), format!("2026-03-01T{at}Z"));
            put_node(&tx, &id, "message", who, body, &at).unwrap();
            put_edge(&tx, &id, "said_in", "session:b", &at).unwrap();
            tx.commit().unwrap();
        };
        say("0", "assistant", "Hello", "10:00:00");
        // Stored before the message that came first.
        say("3", "user", "Also\nmore", "10:03:00");
        say("1", "user", "\n## Fix the **cart**\nplease", "10:01:00");
        say("2", "assistant", "It is `fixed`.\n\n- Once\n- [secret removed: password]", "10:02:00");
        say("2b", "assistant", "Anything else?", "10:02:30");
        let read = |from| questions(&graph.store().conn, "session:b", from).unwrap();
        let text = |q: &[Question]| q.iter().map(|q| (q.ask.clone(), q.answer.clone())).collect::<Vec<_>>();
        let pair = |ask: &str, answer: &str| (ask.to_string(), answer.to_string());
        let first = read(None);
        assert_eq!(text(&first), [pair("Fix the cart", "It is fixed. Once [secret removed: password]"), pair("Also", "")]);

        say("4", "assistant", "Next", "10:04:00");
        say("5", "user", "Next", "10:05:00");
        // From the last one known, because its answer may have come since.
        let next = read(Some(first[1].key));
        assert_eq!((next[0].key, text(&next)), (first[1].key, vec![pair("Also", "Next"), pair("Next", "")]));
        assert_eq!(read(None)[1..], next[..]);
        assert_eq!(read(Some(-1)), read(None));
        assert_eq!(questions(&graph.store().conn, "session:a", None).unwrap().len(), 150);
    }

    #[test]
    fn search_finds_messages_commits_and_half_typed_words() {
        let graph = graph("search");
        let found = graph.search("coup", &HashSet::new()).unwrap();
        // The commit, and two of the 150 messages.
        assert_eq!((found.len(), found[0].session.as_str(), found[0].more), (1, "session:a", Some(148)));
        let hits = &found[0].hits;
        assert_eq!((hits.len(), hits[0].kind.as_str(), hits[0].message), (3, "commit", None));
        assert!(hits[1].message.is_some() && hits[1].text.contains("\u{2}coupons\u{3}"), "{}", hits[1].text);
        assert!(hits[0].text.ends_with("Add \u{2}coupons\u{3}"), "{}", hits[0].text);
        assert_eq!(marked("src/Cart.rs, cartons and Übercart", "cart"), "src/\u{2}Cart\u{3}.rs, \u{2}cartons\u{3} and Über\u{2}cart\u{3}");
        // Number 7, and 70 to 79.
        assert_eq!(graph.search("note 7 coupons", &HashSet::new()).unwrap()[0].more, Some(8));
        for nothing in ["", "c", "\" OR *", "user", "zebra"] {
            assert!(graph.search(nothing, &HashSet::new()).unwrap().is_empty(), "{nothing}");
        }
    }

    #[test]
    fn a_long_session_does_not_hide_the_others() {
        let graph = graph("others");
        let mut store = graph.store();
        let tx = store.conn.transaction().unwrap();
        // Much weaker than each of the 150 in the long session.
        for (session, at) in [("b", "2026-01-02"), ("c", "2026-01-03")] {
            let id = format!("message:{session}:0");
            put_node(&tx, &id, "message", "assistant", &format!("coupons {}", "and more ".repeat(200)), at).unwrap();
            put_edge(&tx, &id, "said_in", &format!("session:{session}"), at).unwrap();
        }
        for i in 0..5 {
            put_node(&tx, &format!("file:p:{i}"), "file", &format!("src/basket{i}.rs"), "", "2026-02-01").unwrap();
            put_edge(&tx, "session:b", "edited", &format!("file:p:{i}"), "2026-02-01").unwrap();
        }
        tx.commit().unwrap();
        drop(store);
        let found = |query: &str| graph.search(query, &HashSet::new()).unwrap().iter().map(|f| format!("{} {} {:?}", f.session, f.hits.len(), f.more)).collect::<Vec<_>>();
        // Of two equal ones the newer comes first.
        assert_eq!(found("coupons"), ["session:a 3 Some(148)", "session:c 1 Some(0)", "session:b 1 Some(0)"]);
        assert_eq!(found("basket"), ["session:b 3 Some(2)"]);
    }

    #[test]
    fn commits_are_split_into_hash_and_message() {
        let graph = graph("commits");
        let store = graph.store();
        let commits = commits(&store.conn, "session:a").unwrap();
        assert_eq!((commits[0].hash.as_str(), commits[0].message.as_str()), ("1a2b3c4", "Add coupons"));
        assert!(commits[0].at.starts_with("2026-0"), "{}", commits[0].at);
        assert!(files(&store.conn, "session:a").unwrap().is_empty());
    }
}
