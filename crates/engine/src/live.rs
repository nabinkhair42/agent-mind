//! The live part of the page on screen: what a session or a sub-agent does at this moment. It is in memory only, for as
//! long as the page is open. The conversation itself still comes from the graph.

mod tail;

use crate::agents::{Agents, Folders};
use crate::app::{App, no_steps};
use crate::graph::{SILENT, SubAgentState, agent_state};
use crate::team::Theirs;
use agentmind::ingest::{Agent, copilot_helper};
use agentmind::live::{Did, LONGEST_TOOL, Turn, now, seconds, told};
pub use agentmind::live::{Doing, Live, Now};
use agentmind::secrets::clean;
use agentmind::steps::{Kind, inside, transcript};
use agentmind::store::{Store, clip, held};
pub use agentmind::todo::{self, Todo};
use agentmind::todo::{List, State, UNKNOWN};
use agentmind_messaging as messaging;
use agentmind_sync::LiveSession;
use rusqlite::Connection;
use serde_json::Value;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, Weak};
use std::thread::spawn;
use std::time::{Duration, Instant};
use tail::Tail;
use tokio::sync::watch;

/// Between two looks at a transcript, and at what an agent's own stream told: ten pictures a second are enough.
const LOOK: Duration = Duration::from_millis(250);
const STREAM: Duration = Duration::from_millis(100);
/// Between two looks at what changes slowly: a teammate's session, and where a new transcript is.
const REST: Duration = Duration::from_secs(1);
/// Until a stream that was lost is asked for again, and one that was not there.
const LOST: Duration = Duration::from_secs(5);
const NONE: Duration = Duration::from_secs(30);
/// How far before the end of a transcript the reading begins. Only the last turn matters.
const BACK: u64 = 1 << 20;
/// The most that is read at once. The rest follows with the next look.
const MOST: u64 = 16 << 20;
/// How long the state of a session can be older than its transcript, in seconds.
const BEHIND: i64 = 10;
/// How much later than an agent's stream its transcript can be before the stream counts as stuck, in seconds.
const STUCK: i64 = 5;
/// How long an agent that nobody lists can be silent between two tools and still count as working, in seconds.
const UNLISTED: i64 = 120;

/// A page that is followed. Dropping it ends that.
pub struct Following {
    _stop: Sender<()>,
}

impl App {
    /// Follows a session or a sub-agent and tells each new picture, from a thread of its own. Returns at once. A teammate's
    /// is read on the computer where the agent runs, which tells what is new.
    pub fn follow(self: &Arc<Self>, id: &str, tell: impl Fn(Live) + Send + 'static) -> Following {
        let (stop, stopped) = channel();
        let (app, mut page) = (Arc::downgrade(self), Page::new(id));
        spawn(move || {
            let mut shown = Live::default();
            // A problem ends the live part of this page, and the conversation goes on without it.
            let done = catch_unwind(AssertUnwindSafe(|| {
                while let Some((live, pause)) = page.look(&app) {
                    if live != shown {
                        tell(live.clone());
                        shown = live;
                    }
                    if stopped.recv_timeout(pause) != Err(RecvTimeoutError::Timeout) {
                        return;
                    }
                }
            }));
            if done.is_err() {
                eprintln!("agentmind: following a page stopped");
                tell(Live::default());
            }
        });
        Following { _stop: stop }
    }
}

/// The same for a teammate who looks at something of this computer. Dropping the receiver ends it.
pub(crate) fn follow_here(
    agents: Arc<Agents>,
    folders: Folders,
    store: Arc<Mutex<Store>>,
    id: &str,
) -> watch::Receiver<Live> {
    let (tell, told) = watch::channel(Live::default());
    let mut page = Page::new(id);
    spawn(move || {
        let mut shown = None;
        while !tell.is_closed() {
            let (live, pause) = page.own(&agents, &folders, &store);
            if shown.as_ref() != Some(&live) {
                tell.send_replace(live.clone());
                shown = Some(live);
            }
            std::thread::sleep(pause);
        }
    });
    told
}

type Stream = (Receiver<(Did, i64)>, Arc<()>);

struct Source {
    agent: Agent,
    path: String,
    cwd: String,
    /// OpenCode has a database instead.
    tail: Option<Tail>,
}

struct Page {
    id: String,
    /// The session it belongs to, which is the page itself for a session.
    lead: String,
    /// Where it is read, and when to look for that again.
    source: Option<Source>,
    look_again: Instant,
    /// When the person last said something, which is when the turn began if nothing says it better.
    began: Option<i64>,
    file: Turn,
    /// What an agent's own stream tells, and a sign for its thread that somebody still wants it.
    stream: Option<Stream>,
    /// What the stream told, once it told something.
    streamed: Option<Turn>,
    ask_again: Instant,
    /// It waits for the person, as the list of sessions has it.
    asks: bool,
    /// A turn ran at the last look.
    runs: bool,
    said: u32,
    /// What the computer tells where the agent runs, when that is another one.
    theirs: Option<Theirs>,
    /// The picture until it does, and with a sentence when it cannot.
    without: Live,
    /// It worked when it was last heard of.
    ran: bool,
    /// Its list of things to do. None until it works, because much of the transcript is read for it.
    list: Option<List>,
    /// The same as it is shown.
    todos: Vec<Todo>,
    look_at_list: Instant,
}

/// The session that a session or a sub-agent belongs to.
pub(crate) fn lead(id: &str) -> String {
    id.strip_prefix("subagent:")
        .and_then(|id| id.split_once('/'))
        .map_or(id.into(), |(session, _)| format!("session:{session}"))
}

impl Page {
    fn new(id: &str) -> Self {
        let now = Instant::now();
        let (file, source) = (Turn::default(), None);
        Self {
            id: id.into(),
            lead: lead(id),
            source,
            look_again: now,
            began: None,
            file,
            stream: None,
            streamed: None,
            ask_again: now,
            asks: false,
            runs: false,
            said: 0,
            theirs: None,
            without: Live::default(),
            ran: false,
            list: None,
            todos: Vec::new(),
            look_at_list: now,
        }
    }

    fn helper(&self) -> bool {
        self.id != self.lead
    }

    /// The picture now, and how long it is good for. None when AgentMind has ended.
    fn look(&mut self, app: &Weak<App>) -> Option<(Live, Duration)> {
        let app = app.upgrade()?;
        if self.id.contains(":@") {
            return Some((self.theirs(&app), STREAM));
        }
        Some(
            app.graph()
                .map_or_else(|_| (Live::default(), REST), |graph| self.own(&app.agents, &app.folders, &graph.main)),
        )
    }

    /// The same for one of this computer.
    fn own(&mut self, agents: &Agents, folders: &Folders, store: &Mutex<Store>) -> (Live, Duration) {
        let open = agents.open(&self.lead);
        self.read(store);
        self.listen(folders, open.is_some());
        let now = now();
        let asks = self.id == self.lead && open.as_ref().is_some_and(|open| open.needs_you.is_some());
        for turn in [Some(&mut self.file), self.streamed.as_mut()].into_iter().flatten() {
            if asks && turn.runs() {
                turn.take(Did::Asks("person".into()), now);
            } else if self.asks {
                turn.take(Did::Ends("person".into()), now);
            }
        }
        self.asks = asks;
        // A stream can be there and say nothing, for example when the agent began without the add-on. The transcript goes on.
        let late =
            |stream: &Turn| self.file.runs() && self.file.last > stream.last + if stream.runs() { STUCK } else { 0 };
        let stream = self.streamed.as_ref().filter(|stream| !late(stream));
        let runs = stream.unwrap_or(&self.file).runs();
        if std::mem::replace(&mut self.runs, runs) != runs
            && let Some(source) = self.source.as_ref().filter(|_| self.id == self.lead)
        {
            agents.turned(source.agent);
        }
        // What it said is in its transcript now, so the conversation need not wait for the next round.
        let said = self.said();
        if std::mem::replace(&mut self.said, said) < said {
            agents.read_now();
        }
        let mut live = stream.unwrap_or(&self.file).live(now);
        // Codex says all of a running turn again to a page that opens, and nobody else does.
        if let Some(stream) =
            stream.filter(|stream| stream.runs() && !matches!(self.source, Some(Source { agent: Agent::Codex, .. })))
        {
            live.steps = stream.steps(Some(&self.file));
        }
        // Their servers name a step in another way than their files, and those of version 2 of Grok Build lack the rest of it.
        let without = |source: &Source| match source.agent {
            Agent::Antigravity | Agent::Kiro => true,
            Agent::Grok => !source.path.ends_with("updates.jsonl"),
            _ => false,
        };
        if self.source.as_ref().is_some_and(without) {
            live.steps.iter_mut().for_each(|now| now.step.id.clear());
        }
        if self.helper() {
            live.turn = None; // A sub-agent ends with the turn of its session.
        } else if live.turn.is_none() && matches!(self.source, Some(Source { agent: Agent::Codex, .. })) {
            live.turn = messaging::codex_turn(self.lead.rsplit(':').next().unwrap_or_default());
        } else if live.turn.is_none()
            && matches!(self.source, Some(Source { agent: Agent::Claude, .. }))
            && open.as_ref().is_some_and(|open| open.busy == Some(true) || open.needs_you.is_some())
        {
            live.turn = messaging::claude_turn(self.lead.rsplit(':').next().unwrap_or_default());
        }
        let cwd = self.source.as_ref().map_or("", |source| &source.cwd);
        for now in live.steps.iter_mut().filter(|now| matches!(now.step.kind, Kind::Read | Kind::Changed)) {
            now.step.text = inside(&now.step.text, cwd).into();
        }
        let known = match &self.source {
            _ if self.helper() => Known::BySession,
            // These have no list of open sessions, or only one in VS Code.
            Some(Source { agent: Agent::Copilot | Agent::Antigravity, .. }) => Known::Nowhere,
            // It was not asked yet, or does not answer.
            Some(source) if open.is_none() && agents.silent().contains_key(source.agent.name()) => Known::Nowhere,
            _ => Known::Listed,
        };
        let pause = if stream.is_some() { STREAM } else { LOOK };
        if stream.is_some() || works(&self.file, known, open.as_ref(), now) {
            // Nobody saw what it does, only that it is busy.
            let unseen = live.doing.is_none() && stream.is_none();
            let live = if unseen {
                Live { doing: Some(if asks { Doing::Asks } else { Doing::Works }), since: self.began, ..live }
            } else {
                live
            };
            return (Live { todos: self.to_do(live.since), ..live }, pause);
        }
        (Live { words: live.words, ..Live::default() }, pause)
    }

    /// The list, when it is one of the turn that began then.
    fn to_do(&self, since: Option<i64>) -> Vec<Todo> {
        let changed = self.list.as_ref().and_then(|list| list.changed);
        let open = self.todos.iter().any(|todo| todo.state != State::Done);
        let now = changed.is_some_and(|at| if at == UNKNOWN { open } else { since.is_none_or(|since| at >= since) });
        if now { self.todos.clone() } else { Vec::new() }
    }

    fn theirs(&mut self, app: &App) -> Live {
        if self.look_again <= Instant::now() {
            self.look_again = Instant::now() + REST;
            self.without = self.look_there(app).unwrap_or_default();
        }
        // The picture is taken out of its lock before anything else happens.
        let told = self.theirs.as_ref().and_then(|theirs| theirs.told.borrow().clone());
        match told {
            Some(Ok(live)) => {
                self.ran = live.doing.is_some();
                live
            }
            // Why it ended can be a refusal, which nothing else would tell.
            Some(Err(why)) if self.without.doing.is_some() && self.without.note.is_empty() => {
                Live { note: why, ..self.without.clone() }
            }
            _ => self.without.clone(),
        }
    }

    /// Whether the other computer can be asked, and what is known without it.
    fn look_there(&mut self, app: &App) -> Option<Live> {
        let (computer, there) = app.graph().ok()?.store().origin(&self.id).ok()??;
        let near = app.team.near().into_iter().find(|near| near.peer.id == computer);
        let Some(near) = near.filter(|near| near.link.online() || near.link.problem("").is_some()) else {
            self.theirs = None;
            return None; // It is still connecting, or no longer in the team.
        };
        if let Some(why) = near.link.problem(&near.peer.name) {
            self.theirs = None;
            return self.ran.then(|| Live { note: why, ..Live::default() });
        }
        let old = no_steps(&near);
        if old.is_some() {
            self.theirs = None;
        } else if self.theirs.as_ref().is_none_or(Theirs::ended) && self.ask_again <= Instant::now() {
            (self.theirs, self.ask_again) = (app.team.follow(&computer, &there), Instant::now() + LOST);
        }
        let lead = lead(&there);
        let open = near.live.sessions.iter().find(|open| lead.strip_prefix("session:") == Some(&open.session));
        let store = app.graph().ok()?.store();
        self.ran = if self.helper() {
            helper_works(&store.conn, &self.id, open)
        } else {
            open.is_some_and(|open| open.busy == Some(true))
        };
        self.ran.then(|| Live {
            doing: Some(Doing::Works),
            since: asked(&store.conn, &self.id),
            note: old.unwrap_or_default(),
            ..Live::default()
        })
    }

    fn said(&self) -> u32 {
        self.file.said + self.streamed.as_ref().map_or(0, |stream| stream.said)
    }

    /// What is new in the transcript. A new session has none until its agent writes and the reader found it, and one that
    /// goes on can go on in another file.
    fn read(&mut self, store: &Mutex<Store>) {
        if self.look_again <= Instant::now() && (self.source.is_none() || now() - self.file.last > BEHIND) {
            self.look_again = Instant::now() + if self.source.is_none() { REST } else { LOST };
            let store = held(store);
            self.began = asked(&store.conn, &self.id);
            if let Some(found) = Source::find(&store.conn, &self.id)
                && self.source.as_ref().is_none_or(|source| source.path != found.path)
            {
                (self.file, self.source) = (Turn::since(self.began), Some(found));
            }
        }
        let ours = |source: &&Source| source.agent == Agent::OpenCode;
        if self.source.as_ref().is_some_and(|source| ours(&source)) && !self.streamed.as_ref().is_some_and(Turn::runs) {
            self.todos.clear();
        } else if let Some((db, session)) =
            self.source.as_ref().filter(ours).and_then(|source| source.path.rsplit_once('#'))
            && self.look_at_list <= Instant::now()
        {
            self.look_at_list = Instant::now() + REST;
            // It has no times. One without anything open is from an earlier turn, unless it was seen before.
            let all = todo::of_opencode(db.as_ref(), session).unwrap_or_default();
            let mine = !self.todos.is_empty() || all.iter().any(|todo| todo.state != State::Done);
            self.todos = if mine { todo::checked(&all) } else { Vec::new() };
            self.list.get_or_insert_default().changed = Some(now());
        }
        let Some(Source { agent, tail: Some(tail), .. }) = &mut self.source else { return };
        let (anew, rows) = tail.rows();
        if anew {
            (self.file, self.list) = (Turn::since(self.began), None);
        }
        let mut changed = false;
        let own = self.id.split_once('/').filter(|_| tail.helper).map(|(_, own)| own);
        for row in rows {
            // Copilot has them all in one file.
            if *agent == Agent::Copilot && copilot_helper(&row).as_deref() != own {
                continue;
            }
            let at = time(&row).unwrap_or_else(now);
            told(*agent, &row, tail.helper).into_iter().for_each(|did| self.file.take(did, at));
            changed |= self.list.as_mut().is_some_and(|list| list.row(*agent, &row));
        }
        if self.list.is_none() && self.file.runs() && !tail.helper {
            self.list = Some(List::until(*agent, &tail.path.to_string_lossy(), Some(tail.whole())));
            changed = true;
        }
        if changed {
            self.todos = self.list.as_ref().map(|list| todo::checked(&list.all)).unwrap_or_default();
        }
        if anew {
            self.said = self.said(); // The conversation has this already.
        }
    }

    /// The agent's own stream, only while its session is open.
    fn listen(&mut self, folders: &Folders, open: bool) {
        if let Some((stream, _)) = &self.stream {
            loop {
                match stream.try_recv() {
                    Ok((did, at)) => self.streamed.get_or_insert_default().take(did, at),
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => break,
                }
            }
            self.stream = None;
            self.ask_again = Instant::now() + if self.streamed.take().is_some() { LOST } else { NONE };
            self.said = self.said();
        }
        let Some(Source { agent, .. }) = self.source.as_ref().filter(|_| open && self.ask_again <= Instant::now())
        else {
            return;
        };
        if matches!(agent, Agent::Copilot | Agent::Kiro | Agent::Cursor | Agent::Grok) && self.helper() {
            return; // Its stream is that of the session.
        }
        let (tell, stream) = channel();
        let (agent, homes) = (*agent, folders.homes());
        let own = self.id.rsplit(['/', ':']).next().unwrap_or_default().to_string();
        let wanted = Arc::new(());
        let still = Arc::downgrade(&wanted);
        spawn(move || {
            let mut tell = |did: Option<(Did, i64)>| did.map_or(still.strong_count() > 0, |did| tell.send(did).is_ok());
            if let Err(e) = messaging::listen(&homes, agent, &own, &mut tell) {
                eprintln!("agentmind: {} no longer says what it does, asking again: {e}", agent.name());
            }
        });
        self.stream = Some((stream, wanted));
    }
}

impl Source {
    fn find(conn: &Connection, id: &str) -> Option<Self> {
        let (path, helper) = transcript(conn, id).ok()?;
        let path = path?;
        let cwd = conn.query_row("SELECT cwd FROM source WHERE path = ?1", [&path], |row| row.get(0)).ok()?;
        let agent = Agent::of_source(&path);
        Some(Self { agent, tail: (agent != Agent::OpenCode).then(|| Tail::new((&path).into(), helper)), path, cwd })
    }
}

/// What a session that needs a permission wants to do, from the end of its transcript: a tool that was called and has no
/// answer yet. None when several run, because nothing says which of them waits.
pub(crate) fn wants(conn: &Connection, session: &str) -> Option<String> {
    let Source { agent, tail, cwd, .. } = Source::find(conn, session)?;
    let mut turn = Turn::default();
    for row in tail?.rows().1 {
        let at = time(&row).unwrap_or_else(now);
        told(agent, &row, false).into_iter().for_each(|did| turn.take(did, at));
    }
    let mut runs = turn.steps(None).into_iter().filter(|now| now.runs).map(|now| now.step);
    let step = runs.next().filter(|step| runs.next().is_none() && !step.text.trim().is_empty())?;
    let verb = match step.kind {
        Kind::Ran => "run",
        Kind::Changed => "change",
        Kind::Read => "read",
        Kind::Searched => "search for",
        _ => "use",
    };
    let about = clean(inside(&step.text, &cwd).lines().next()?);
    Some(format!("Wants to {verb} {}", clip(&about, 60)))
}

/// When the person last said something in a session, or somebody gave a sub-agent its task.
fn asked(conn: &Connection, id: &str) -> Option<i64> {
    conn.prepare_cached(
        "SELECT unixepoch(e.at) FROM edge e JOIN node n ON n.id = e.src
         WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' ORDER BY e.at DESC LIMIT 1",
    )
    .and_then(|mut ask| ask.query_row([id], |row| row.get(0)))
    .ok()?
}

/// Whether a sub-agent works, as far as the graph knows.
fn helper_works(conn: &Connection, id: &str, open: Option<&LiveSession>) -> bool {
    let known = conn.query_row("SELECT body, coalesce(unixepoch(at), 0) FROM node WHERE id = ?1", [id], |row| {
        Ok((row.get::<_, String>(0)?, row.get(1)?))
    });
    known.is_ok_and(|(body, at)| agent_state(&body, at, now(), open) == SubAgentState::Working)
}

fn time(row: &Value) -> Option<i64> {
    let at = [&row["timestamp"], &row["created_at"]].into_iter().find(|at| !at.is_null())?;
    at.as_str().and_then(seconds).or(at["seconds"].as_i64())
}

/// Where it stands whether something is open.
#[derive(Clone, Copy, PartialEq)]
enum Known {
    /// A sub-agent: it is open while its session is.
    BySession,
    /// The agent lists its open sessions.
    Listed,
    Nowhere,
}

/// Whether it works, when only its transcript and the list of open sessions say something. `open` is the session it belongs
/// to.
fn works(turn: &Turn, known: Known, open: Option<&LiveSession>, now: i64) -> bool {
    let quiet = now - turn.last;
    if known == Known::BySession {
        return turn.runs() && agent_state(&turn.tools().to_string(), turn.last, now, open) == SubAgentState::Working;
    }
    match open.map(|open| open.busy) {
        // The list can be a little older than the end of a turn.
        Some(Some(true)) => turn.runs() || quiet > BEHIND,
        Some(None) => turn.runs() && quiet < SILENT,
        // Or older than the beginning of one.
        Some(Some(false)) => turn.runs() && quiet < BEHIND,
        None if known == Known::Listed => turn.runs() && quiet < BEHIND,
        // A tool has no row until it ends. One that a crash cut off never has.
        None => turn.runs() && quiet < if turn.tools() > 0 { LONGEST_TOOL } else { UNLISTED },
    }
}

#[cfg(test)]
mod tests;
