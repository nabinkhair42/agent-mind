//! The list of sessions, with the state and the latest line of each, and the projects and folders they work in.

use super::{Agent, Graph, Known, Rights, Worktree};
use agentmind::accounts::{self, Login};
use agentmind::models::{self, Choice};
use agentmind::pictures;
use agentmind::secrets::clean;
use agentmind::store::{self, Store, clip, held};
use agentmind::team::{told_agent, writer};
use agentmind::turns::Why;
use agentmind::worktree;
use agentmind_sync::LiveSession;
use rusqlite::{Connection, OptionalExtension, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What a session does. Only the `keeper` decides it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum State {
    /// AgentMind starts its program again for a follow-up.
    Starting,
    Working,
    /// The person stopped it, and nothing says yet that the turn is over.
    Stopping,
    /// `needs_you` says for what.
    NeedsYou,
    Ready,
    /// Its account has no credit left. `paused` says until when, and `closed` whether it is open.
    Limit,
    /// Its last turn ended with an error. `closed` says whether it is open.
    Failed,
    Closed,
    /// The computer it is on cannot be reached, so this one cannot tell.
    Elsewhere,
    /// AgentMind has just started, and its agent was not asked yet whether it is open, or whether it can go on.
    Looking,
    /// Its agent did not answer, so nobody can tell what it does. `was` says what was known last.
    #[default]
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

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub project: String,
    /// Last activity, in seconds since 1970.
    pub at: i64,
    /// Not known for a teammate's session that is not open, when an older AgentMind sent it.
    pub agent: Option<Agent>,
    /// Which of the accounts of its agent it has. None when there is only one, when it was removed, and on another computer.
    pub account: Option<Login>,
    /// The name of the teammate's computer it is on. None for this one.
    pub computer: Option<String>,
    pub state: State,
    /// Nobody has it open. Only `State::Limit` and `State::Failed` need it, see `is_closed`.
    pub closed: bool,
    pub needs_you: Option<String>,
    pub blocked: Option<String>,
    pub folder: Option<PathBuf>,
    /// The linked worktree that `folder` is in. Of a teammate's session only the branch is known.
    pub worktree: Option<Worktree>,
    /// Set when AgentMind removed the worktree that `folder` was in.
    pub removed: Option<Removed>,
    pub latest: Latest,
    /// How many of its sub-agents work now.
    pub agents_working: usize,
    /// The commands that go on in the background, each in a few words.
    pub behind: Vec<String>,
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
    /// With `State::Unknown`: what it did when its agent last answered. None when it was not open.
    pub was: Option<State>,
    /// It works on after a stop, and why, which can be empty.
    pub still: Option<String>,
    /// It is finished, and a follow-up starts it again.
    pub goes_on: bool,
    /// The same, but only VS Code can do it, and it is closed. A follow-up waits until it is open.
    pub needs_app: bool,
    /// A new session can begin as a copy of it. Not said for Claude Code, Codex and OpenCode, and never for a teammate's session.
    pub copies: bool,
    /// The agents that can go on with its work on the person's own other device, while that is online. Empty for all others.
    pub others: Vec<Agent>,
    /// Its agent takes a follow-up into a running turn. Never for a teammate's session. What can be done at this moment, only
    /// `keeper::can` says, also with these two: a stop reaches it from here, and so does an answer.
    pub joins: bool,
    pub stops: bool,
    pub answers: bool,
    /// It is on a computer that does not call this one "My device", so what is sent there never goes into a running turn.
    pub foreign: bool,
    /// Its person stopped it, and it takes nothing until they write where it is open.
    pub waits_there: bool,
    /// The command that opens it in a terminal. Only while it waits for the person in the background of this computer, where
    /// nobody sees what it asks.
    pub attach: Option<String>,
    pub paused: Option<Paused>,
    /// It goes on by itself when it has credit again, because the person wants that.
    pub resumes: bool,
    /// What it goes on with, the same as before. Only with `goes_on`, and only when it is known.
    pub rights: Option<Rights>,
    /// The sessions of other agents that this one goes on with, the latest first. The window shows all of them as one chat.
    pub earlier: Vec<String>,
    /// Set when the state is that of an earlier session, because it still works, waits for the person or has follow-ups, and
    /// the newest one does not.
    pub speaks: Option<Arc<Speaks>>,
}

/// What is left of a worktree that AgentMind removed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Removed {
    /// Its branch, so the worktree can come back.
    Branch,
    Nothing,
}

/// The two sessions behind a chat whose state is that of an earlier one.
#[derive(Clone, PartialEq, Debug)]
pub struct Speaks {
    pub newest: Session,
    pub earlier: Arc<Session>,
}

impl Session {
    /// Whether nobody has it open. False while nobody knows it.
    pub fn is_closed(&self) -> bool {
        self.state == State::Closed || self.closed && matches!(self.state, State::Limit | State::Failed)
    }

    /// Whether it is certain that it is open.
    pub fn is_open(&self) -> bool {
        !self.is_closed() && !matches!(self.state, State::Elsewhere | State::Looking | State::Unknown)
    }

    /// Whether a turn runs, also one that waits for the person or was asked to stop.
    pub fn works(&self) -> bool {
        matches!(self.state, State::Starting | State::Working | State::Stopping | State::NeedsYou)
    }

    /// Whether it could take something at once.
    pub fn rests(&self) -> bool {
        matches!(self.state, State::Ready | State::Limit | State::Failed) && !self.is_closed()
    }

    /// Whether this id is one of the chat.
    pub fn is(&self, id: &str) -> bool {
        self.id == id || self.earlier.iter().any(|earlier| earlier == id)
    }

    /// The earlier session that the chat has its state from. Only on its own page can the person answer it or stop it.
    pub fn earlier_one(&self) -> Option<Arc<Self>> {
        self.speaks.as_ref().map(|speaks| Arc::new(Self { title: self.title.clone(), ..Self::clone(&speaks.earlier) }))
    }

    /// The newest session of the chat with its own state. Follow-ups go to that one.
    pub fn itself(self: &Arc<Self>) -> Arc<Self> {
        self.speaks.as_ref().map_or_else(
            || self.clone(),
            |speaks| {
                Arc::new(Self {
                    title: self.title.clone(),
                    earlier: self.earlier.clone(),
                    speaks: self.speaks.clone(),
                    ..speaks.newest.clone()
                })
            },
        )
    }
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

/// A project's folder, where a new task can run.
#[derive(Clone, PartialEq, Debug)]
pub struct Folder {
    pub project: String,
    pub path: String,
}

impl Graph {
    /// Every session, latest activity first. Follow-ups are left for the caller to count.
    /// `App::overview` fills in what they do.
    pub fn sessions(&self, live: &LiveMap) -> Result<Vec<Session>> {
        let store = self.list();
        let (sources, logins) = (sources(&store.conn)?, accounts::by_session(&store.conn)?);
        let mut known = held(&self.latest);
        // Reading the latest of every session anew takes a moment, which the next list has.
        let first = known.is_empty();
        if first {
            *known = noted(&store)?;
        }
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
                Some(known) if known.at == exact && (known.fresh || first) => known.latest.clone(),
                last => {
                    let (latest, before) = (latest(&store.conn, &id)?, store::named_before(&store.conn, &id)?);
                    let same = |last: &Known| (&last.at, &last.latest, &last.before) == (&exact, &latest, &before);
                    let noted = last.is_some_and(|last| last.noted && same(last));
                    known.insert(id.clone(), Known { at: exact, latest: latest.clone(), before, fresh: true, noted });
                    latest
                }
            };
            let folder = source.map(|s| &s.1).filter(|f| !f.as_os_str().is_empty());
            let worktree =
                folder.and_then(|folder| worktrees.entry(folder).or_insert_with(|| in_worktree(folder)).clone());
            for project in in_projects {
                sessions.push(Session {
                    id: id.clone(),
                    title: title.clone(),
                    project: project.clone(),
                    at,
                    computer: None,
                    agent: open
                        .and_then(|o| Agent::named(&o.agent))
                        .or(source.map(|s| s.0))
                        .or_else(|| told_agent(&body)),
                    account: logins.get(&id).cloned(),
                    // The keeper says the rest once more is known.
                    state: if source.is_some() || open.is_some() { State::Closed } else { State::Elsewhere },
                    closed: open.is_none() && source.is_some(),
                    needs_you: open.and_then(|o| o.needs_you.as_deref().map(clean)),
                    blocked: open.and_then(refusal),
                    folder: folder.cloned(),
                    worktree: worktree.clone(),
                    removed: None,
                    latest: latest.clone(),
                    agents_working: 0,
                    // Another device can say anything.
                    behind: open
                        .map_or(Vec::new(), |o| o.behind.iter().take(20).map(|what| clip(&clean(what), 120)).collect()),
                    queued: 0,
                    failed: None,
                    followup: None,
                    model: used.model.as_deref().map(models::name),
                    effort: used.effort.clone(),
                    was: None,
                    still: open.filter(|o| o.works()).and_then(|o| o.still.clone()),
                    goes_on: false,
                    needs_app: false,
                    copies: false,
                    others: Vec::new(),
                    joins: open.is_some_and(|o| o.joins && o.can_send),
                    stops: open.is_some_and(|o| o.stops),
                    answers: open.is_some_and(|o| o.answers),
                    foreign: false,
                    waits_there: false,
                    attach: open
                        .filter(|open| open.needs_you.is_some())
                        .and_then(|open| agentmind_messaging::attach(&open.session)),
                    paused: None,
                    resumes: false,
                    rights: None,
                    earlier: Vec::new(),
                    speaks: None,
                });
            }
        }
        Ok(sessions)
    }

    pub(super) fn note_latest(&self, store: &Store) -> Result<()> {
        let mut known = held(&self.latest);
        let mut new: Vec<_> = known.iter_mut().filter(|(_, known)| !known.noted).collect();
        if new.is_empty() {
            return Ok(());
        }
        store.note_shown(new.iter().map(|(id, known)| (id.as_str(), known.at.as_str(), told(known))))?;
        new.iter_mut().for_each(|(_, known)| known.noted = true);
        Ok(())
    }
}

/// What `noted` reads again.
fn told(known: &Known) -> String {
    let Latest { line, ask, file, files, commits } = &known.latest;
    serde_json::json!([line, ask, file, files, commits, known.before]).to_string()
}

/// What the last list before this start noted. A note of another version that nobody can read is as good as none.
fn noted(store: &Store) -> Result<HashMap<String, Known>> {
    let read = |(id, at, what): (String, String, String)| {
        let (line, ask, file, files, commits, before) = serde_json::from_str(&what).ok()?;
        let latest = Latest { line, ask, file, files, commits };
        Some((id, Known { at, latest, before, fresh: false, noted: true }))
    };
    Ok(store.shown()?.into_iter().filter_map(read).collect())
}

/// Why an open session takes no follow-ups. None when it does.
pub fn refusal(open: &LiveSession) -> Option<String> {
    let why = || "This session cannot take follow-ups. Type your message in the session itself.".into();
    (!open.can_send).then(|| open.blocked.clone().unwrap_or_else(why))
}

/// Every project, latest activity first.
pub fn projects(conn: &Connection) -> Result<Vec<String>> {
    conn.prepare_cached("SELECT label FROM node WHERE kind = 'project' ORDER BY at DESC, label")?
        .query_map([], |r| r.get(0))?
        .collect()
}

/// The sessions here that work in a linked worktree, by their agents' own ids, each with its branch.
pub fn worktrees(sources: &HashMap<String, (Agent, PathBuf)>) -> BTreeMap<String, Option<String>> {
    let mut known: HashMap<&Path, Option<Worktree>> = HashMap::new();
    let mut branch =
        |folder| known.entry(folder).or_insert_with(|| in_worktree(folder)).as_ref().map(|tree| tree.branch.clone());
    sources
        .iter()
        .filter_map(|(id, (_, folder))| Some((id.trim_start_matches("session:").into(), branch(folder)?)))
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
    conn.prepare_cached("SELECT session, path, cwd, worktree FROM source ORDER BY modified")?
        .query_map([], |r| {
            let (session, path): (String, String) = (r.get(0)?, r.get(1)?);
            Ok((format!("session:{session}"), (Agent::of_source(&path), place(r.get(2)?, r.get(3)?))))
        })?
        .collect()
}

/// The latest message of a session.
#[derive(Default)]
struct Said {
    who: String,
    /// Its first and its last 600 characters.
    start: String,
    end: String,
    at: String,
}

/// How many files a session edited or commits it made, and the last one.
struct Did {
    count: usize,
    label: String,
    at: String,
}

fn latest(conn: &Connection, session: &str) -> Result<Latest> {
    // A message and its edge carry the same time, and the edge index finds the latest time without reading every message.
    let said = conn
        .prepare_cached(
            "SELECT label, substr(body, 1, 600), substr(body, -600), at FROM node WHERE rowid = (
               SELECT n.rowid FROM edge e JOIN node n ON n.id = e.src
               WHERE e.dst = ?1 AND e.rel = 'said_in' AND e.at = (SELECT max(at) FROM edge WHERE dst = ?1 AND rel = 'said_in')
               ORDER BY n.rowid DESC LIMIT 1)",
        )?
        .query_row([session], |r| Ok(Said { who: r.get(0)?, start: r.get(1)?, end: r.get(2)?, at: r.get(3)? }))
        .optional()?
        .unwrap_or_default();
    // With `max`, SQLite takes the label from the same row.
    let mut newest = conn.prepare_cached(
        "SELECT count(*), coalesce(n.label, ''), coalesce(max(n.at), '') FROM edge e JOIN node n ON n.id = e.dst
         WHERE e.src = ?1 AND e.rel = ?2",
    )?;
    let mut newest = |rel| {
        newest.query_row([session, rel], |r| {
            Ok(Did { count: r.get::<_, i64>(0)? as usize, label: r.get(1)?, at: r.get(2)? })
        })
    };
    let edited = newest("edited")?;
    let committed = newest("committed")?;
    Ok(Latest {
        line: clip(
            &lines(if said.who == "user" { typed(&said.start) } else { &said.start }).next().unwrap_or_default(),
            200,
        ),
        ask: lines(&said.end).last().filter(|_| said.who == "assistant").map(|line| clip(&ending(line), 200)),
        file: (edited.count > 0 && edited.at >= said.at).then_some(edited.label),
        files: edited.count,
        commits: committed.count,
    })
}

/// What a person wrote, without what AgentMind put around it.
pub(super) fn typed(body: &str) -> &str {
    pictures::words(store::own_words(writer(body).1))
}

/// The last sentence of a line too long for a card, so that a question is not cut off.
pub(super) fn ending(line: String) -> String {
    match line.rsplit_once(". ") {
        Some((_, last)) if line.chars().count() > 100 && !last.is_empty() => last.into(),
        _ => line,
    }
}

/// The lines with words in them, without their Markdown marks.
pub(super) fn lines(body: &str) -> impl Iterator<Item = String> {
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

/// Where a session on this computer runs. None when its transcript is not here.
pub fn folder(store: &Mutex<Store>, session: &str) -> Result<Option<PathBuf>> {
    let found = held(store)
        .conn
        .prepare_cached("SELECT cwd, worktree FROM source WHERE 'session:' || session = ?1 AND cwd <> '' ORDER BY modified DESC LIMIT 1")?
        .query_row([session], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(found.map(|(cwd, worktree)| place(cwd, worktree)))
}
