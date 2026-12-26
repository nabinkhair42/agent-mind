//! The live part of the page on screen: what a session or a sub-agent does at this moment. It is in memory only, for as
//! long as the page is open. The conversation itself still comes from the graph.

use crate::agents::{Agents, Folders};
use crate::app::{App, no_steps};
use crate::graph::{SILENT, SubAgentState, agent_state};
use crate::team::Theirs;
use agentmind::ingest::{Agent, copilot_helper};
use agentmind::live::{Did, Turn, now, seconds, told};
pub use agentmind::live::{Doing, Live, Now};
use agentmind::secrets::clean;
use agentmind::steps::{Kind, inside, transcript};
use agentmind::todo::{List, State, UNKNOWN};
pub use agentmind::todo::{self, Todo};
use agentmind::store::{Store, clip, held};
use agentmind_messaging as messaging;
use agentmind_sync::LiveSession;
use rusqlite::Connection;
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, Weak};
use std::thread::spawn;
use std::time::{Duration, Instant};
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
/// How long an agent that nobody lists can be silent and still count as working, in seconds.
// shortcut: a tool that runs longer looks finished until its next row, find out whether the agent runs if that matters.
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
pub(crate) fn follow_here(agents: Arc<Agents>, folders: Folders, store: Arc<Mutex<Store>>, id: &str) -> watch::Receiver<Live> {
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
    /// The folder of the session.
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
    id.strip_prefix("subagent:").and_then(|id| id.split_once('/')).map_or(id.into(), |(session, _)| format!("session:{session}"))
}

impl Page {
    fn new(id: &str) -> Self {
        let now = Instant::now();
        let (file, source) = (Turn::default(), None);
        Self { id: id.into(), lead: lead(id), source, look_again: now, began: None, file, stream: None, streamed: None, ask_again: now, asks: false, said: 0, theirs: None, without: Live::default(), ran: false, list: None, todos: Vec::new(), look_at_list: now }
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
        Some(app.graph().map_or_else(|_| (Live::default(), REST), |graph| self.own(&app.agents, &app.folders, &graph.main)))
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
        let late = |stream: &Turn| self.file.runs() && self.file.last > stream.last + if stream.runs() { STUCK } else { 0 };
        let stream = self.streamed.as_ref().filter(|stream| !late(stream));
        // What it said is in its transcript now, so the conversation need not wait for the next round.
        let said = self.said();
        if std::mem::replace(&mut self.said, said) < said {
            agents.read_now();
        }
        let mut live = stream.unwrap_or(&self.file).live(now);
        // Codex says all of a running turn again to a page that opens, and nobody else does.
        if let Some(stream) = stream.filter(|stream| stream.runs() && !matches!(self.source, Some(Source { agent: Agent::Codex, .. }))) {
            live.steps = stream.steps(Some(&self.file));
        }
        // The files of these do not have it.
        if matches!(self.source, Some(Source { agent: Agent::Antigravity | Agent::Kiro, .. })) {
            live.steps.iter_mut().for_each(|now| now.step.id.clear());
        }
        if self.helper() {
            live.turn = None; // A sub-agent ends with the turn of its session.
        } else if live.turn.is_none() && matches!(self.source, Some(Source { agent: Agent::Codex, .. })) {
            live.turn = messaging::codex_turn(self.lead.rsplit(':').next().unwrap_or_default());
        } else if live.turn.is_none() && matches!(self.source, Some(Source { agent: Agent::Claude, .. })) {
            live.turn = messaging::claude_turn(&folders.data, self.lead.rsplit(':').next().unwrap_or_default());
        }
        let cwd = self.source.as_ref().map_or("", |source| &source.cwd);
        for now in live.steps.iter_mut().filter(|now| matches!(now.step.kind, Kind::Read | Kind::Changed)) {
            now.step.text = inside(&now.step.text, cwd).into();
        }
        // These have no list of open sessions, or only one in VS Code.
        let listed = !matches!(self.source, Some(Source { agent: Agent::Copilot | Agent::Antigravity, .. }));
        let pause = if stream.is_some() { STREAM } else { LOOK };
        if stream.is_some() || works(&self.file, self.helper(), listed, open.as_ref(), now) {
            // Nobody saw what it does, only that it is busy.
            let unseen = live.doing.is_none() && stream.is_none();
            let live = if unseen { Live { doing: Some(if asks { Doing::Asks } else { Doing::Works }), since: self.began, ..live } } else { live };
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
            Some(Err(why)) if self.without.doing.is_some() && self.without.note.is_empty() => Live { note: why, ..self.without.clone() },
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
        self.ran = if self.helper() { helper_works(&store.conn, &self.id, open) } else { open.is_some_and(|open| open.busy == Some(true)) };
        self.ran.then(|| Live { doing: Some(Doing::Works), since: asked(&store.conn, &self.id), note: old.unwrap_or_default(), ..Live::default() })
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
        } else if let Some((db, session)) = self.source.as_ref().filter(ours).and_then(|source| source.path.rsplit_once('#'))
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
        let Some(Source { agent, .. }) = self.source.as_ref().filter(|_| open && self.ask_again <= Instant::now()) else { return };
        if matches!(agent, Agent::Copilot | Agent::Kiro | Agent::Cursor) && self.helper() {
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
    let known = conn.query_row("SELECT body, coalesce(unixepoch(at), 0) FROM node WHERE id = ?1", [id], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)));
    known.is_ok_and(|(body, at)| agent_state(&body, at, now(), open) == SubAgentState::Working)
}

fn time(row: &Value) -> Option<i64> {
    let at = [&row["timestamp"], &row["created_at"]].into_iter().find(|at| !at.is_null())?;
    at.as_str().and_then(seconds).or(at["seconds"].as_i64())
}

/// Whether it works, when only its transcript and the list of open sessions say something. `open` is the session it belongs
/// to, and `listed` says that it would be in that list.
fn works(turn: &Turn, helper: bool, listed: bool, open: Option<&LiveSession>, now: i64) -> bool {
    let quiet = now - turn.last;
    if helper {
        return turn.runs() && agent_state(&turn.tools().to_string(), turn.last, now, open) == SubAgentState::Working;
    }
    match open.map(|open| open.busy) {
        // The list can be a little older than the end of a turn.
        Some(Some(true)) => turn.runs() || quiet > BEHIND,
        Some(None) => turn.runs() && quiet < SILENT,
        // Or older than the beginning of one.
        Some(Some(false)) => turn.runs() && quiet < BEHIND,
        None => turn.runs() && quiet < if listed { BEHIND } else { UNLISTED },
    }
}

/// The end of a transcript that an agent writes. It only ever reads what is new.
struct Tail {
    path: PathBuf,
    helper: bool,
    /// How far it was read. None before the first look.
    at: Option<u64>,
    /// The beginning of a row whose end is not written yet.
    rest: Vec<u8>,
    /// The reading began in the middle of a row, which is left out.
    cut: bool,
}

impl Tail {
    fn new(path: PathBuf, helper: bool) -> Self {
        Self { path, helper, at: None, rest: Vec::new(), cut: false }
    }

    /// The new rows, and whether they are the first ones of what stands there now.
    fn rows(&mut self) -> (bool, Vec<Value>) {
        self.read().unwrap_or_default() // It may be gone, or compressed because it is old.
    }

    /// Where the last whole row ended.
    fn whole(&self) -> u64 {
        self.at.unwrap_or_default() - self.rest.len() as u64
    }

    fn read(&mut self) -> std::io::Result<(bool, Vec<Value>)> {
        let length = self.path.metadata()?.len();
        let anew = self.at.is_none_or(|at| at > length);
        let at = match self.at {
            Some(at) if !anew => at,
            // The first look, or it was written anew.
            _ => {
                let at = length.saturating_sub(BACK);
                (self.at, self.cut) = (Some(at), at > 0);
                self.rest.clear();
                at
            }
        };
        if at == length {
            return Ok((anew, Vec::new()));
        }
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(at))?;
        let read = file.take(MOST).read_to_end(&mut self.rest)?;
        self.at = Some(at + read as u64);
        let Some(end) = self.rest.iter().rposition(|byte| *byte == b'\n') else { return Ok((anew, Vec::new())) };
        let whole: Vec<u8> = self.rest.drain(..=end).collect();
        let rows = whole.split(|byte| *byte == b'\n').skip(std::mem::take(&mut self.cut) as usize);
        Ok((anew, rows.filter_map(|row| serde_json::from_slice(row).ok()).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Folders;
    use agentmind::ingest::Ingester;
    use agentmind::store::Store;
    use serde_json::json;
    use std::fs;
    use std::io::Write;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("agentmind-live-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_what_is_new_is_read_and_a_row_waits_for_its_end() {
        let dir = folder("tail");
        let path = dir.join("a.jsonl");
        let add = |text: &str| fs::OpenOptions::new().append(true).create(true).open(&path).unwrap().write_all(text.as_bytes()).unwrap();
        let mut tail = Tail::new(path.clone(), false);
        assert_eq!(tail.rows(), (false, vec![]), "there is no file yet");
        // More than is read back, so the first look begins in the middle of a row.
        add(&format!("{}\n", json!({ "long": "x".repeat(BACK as usize) })));
        add("{\"n\":1}\n{\"n\":");
        assert_eq!(tail.rows(), (true, vec![json!({ "n": 1 })]));
        assert_eq!(tail.rows(), (false, vec![]));
        add("2}\nno row\n{\"n\":3}\n");
        assert_eq!(tail.rows(), (false, vec![json!({ "n": 2 }), json!({ "n": 3 })]));
        fs::write(&path, "{\"n\":4}\n").unwrap();
        assert_eq!(tail.rows(), (true, vec![json!({ "n": 4 })]), "it was written anew");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_turn_that_nobody_ends_does_not_run_for_ever() {
        let open = |busy, started_at| LiveSession { agent: "claude".into(), session: "a".into(), busy, started_at, needs_you: None, can_send: true, blocked: None, joins: false, paused: None, does: Default::default() };
        let mut runs = Turn::default();
        runs.take(Did::Began, 1000);
        let mut rests = Turn::default();
        rests.take(Did::Over, 1000);
        for (busy, quiet, running, resting) in [
            (Some(Some(true)), 5, true, false), (Some(Some(true)), 5000, true, true),
            (Some(Some(false)), 5, true, false), (Some(Some(false)), 15, false, false),
            (Some(None), 300, true, false), (Some(None), 5000, false, false), (None, 5, true, false), (None, 15, false, false),
        ] {
            let session = busy.map(|busy| open(busy, None));
            let works = |turn| works(turn, false, true, session.as_ref(), 1000 + quiet);
            assert_eq!((works(&runs), works(&rests)), (running, resting), "{busy:?} {quiet}");
        }
        assert!(works(&runs, false, false, None, 1060), "it is an agent without a list");
        let now = 1060;
        assert!(works(&runs, true, true, Some(&open(Some(false), Some(500))), now));
        assert!(!works(&runs, true, true, None, now), "its session was closed");
    }

    #[test]
    fn an_open_page_shows_what_a_session_and_its_sub_agent_do() {
        let dir = folder("page");
        let folders = Folders { data: dir.join("data"), claude: dir.join("claude"), ..Folders::default() };
        let lead = "11111111-1111-1111-1111-111111111111";
        let session = folders.claude.join("projects").join("shop").join(format!("{lead}.jsonl"));
        let helper = session.with_extension("").join("subagents").join("agent-abc123.jsonl");
        fs::create_dir_all(helper.parent().unwrap()).unwrap();
        fs::create_dir_all(&folders.data).unwrap();
        let stamp = |ago: i64| {
            let at: String = Connection::open_in_memory().unwrap().query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch')", [now() - ago], |r| r.get(0)).unwrap();
            at
        };
        let add = |path: &PathBuf, ago: i64, role: &str, part: Value| {
            let row = json!({ "type": role, "sessionId": lead, "cwd": "/none/shop", "timestamp": stamp(ago), "isSidechain": path == &helper,
                "message": { "role": role, "stop_reason": if part["type"] == "tool_use" || part["stop_reason"] == "tool_use" { json!("tool_use") } else { json!("end_turn") }, "content": [part] } });
            fs::OpenOptions::new().append(true).create(true).open(path).unwrap().write_all(format!("{row}\n").as_bytes()).unwrap();
        };
        let says = |text: &str| json!({ "type": "text", "text": text });
        let runs = |id: &str, command: &str| json!({ "type": "tool_use", "id": id, "name": "Bash", "input": { "command": command } });
        add(&session, 7, "user", says("Count the apples"));
        add(&helper, 6, "user", says("Look into the basket"));
        let mut store = Store::open(&folders.graph()).unwrap();
        let mut ingester = Ingester::new();
        let mut read = |store: &mut Store| {
            for path in [&session, &helper] {
                ingester.file(store, Agent::Claude, path).unwrap();
            }
            ingester.doing()
        };
        read(&mut store);

        let app = Arc::new(App::open(folders.clone()).unwrap());
        app.agents.set_open(&format!("session:{lead}"), LiveSession { agent: "claude".into(), session: lead.into(), busy: Some(true), started_at: Some(1), needs_you: None, can_send: true, blocked: None, joins: false, paused: None, does: Default::default() });
        assert_eq!(app.keeps_messages(&format!("session:{lead}")), Some("While it works"));
        let sub_agent = format!("subagent:{lead}/agent-abc123");
        let follow = |id: &str| {
            let (tell, told) = channel();
            (app.follow(id, move |live| drop(tell.send(live))), told)
        };
        let until = |told: &Receiver<Live>, right: &dyn Fn(&Live) -> bool| {
            let mut last = None;
            loop {
                let live = told.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| panic!("the last picture was {last:?}"));
                if right(&live) {
                    return live;
                }
                last = Some(live);
            }
        };
        let (page, told) = follow(&format!("session:{lead}"));
        let (below, helps) = follow(&sub_agent);
        let live = until(&told, &|live| live.doing == Some(Doing::Works));
        assert!((6..=9).contains(&(now() - live.since.unwrap())), "since the person asked");
        let ran = |command: &str| Some(Doing::Uses(Kind::Ran, command.into()));
        add(&session, 0, "assistant", runs("a", "ls basket"));
        until(&told, &|live| live.doing == ran("ls basket"));
        assert_eq!(wants(&store.conn, &format!("session:{lead}")).as_deref(), Some("Wants to run ls basket"));
        // There is no add-on, and the reader does not run. Each row is on the page in time, and what was done stays there.
        let answer = |id: &str, failed: bool, text: &str| json!({ "type": "tool_result", "tool_use_id": id, "is_error": failed, "content": text });
        let read_file = json!({ "type": "tool_use", "id": "c", "name": "Read", "input": { "file_path": "/none/shop/src/cart.rs" } });
        let words = |live: &Live| live.words == ["I look closer."];
        let shown = |live: &Live| live.steps.iter().map(|now| (now.step.text.clone(), now.runs, now.step.failed)).collect::<Vec<_>>();
        let step = |text: &str, runs, failed| (text.to_string(), runs, failed);
        type Shows<'a> = &'a dyn Fn(&Live) -> bool;
        let rows: [(&str, Value, Shows); 4] = [
            ("user", answer("a", true, "No such basket"), &|live| shown(live) == [step("ls basket", false, true)] && live.steps[0].step.more == "No such basket"),
            ("assistant", json!({ "type": "thinking", "thinking": "It has another name." }), &|live| live.steps.len() == 2 && live.doing == Some(Doing::Works)),
            ("assistant", says("I look closer."), &|live| words(live) && live.told && live.steps.len() == 2),
            ("assistant", read_file, &|live| words(live) && !live.told && shown(live) == [step("src/cart.rs", true, false)]),
        ];
        for (role, part, right) in rows {
            let mut row = part.clone();
            row["stop_reason"] = json!("tool_use");
            add(&session, 0, role, row);
            let written = Instant::now();
            until(&told, right);
            assert!(written.elapsed() < Duration::from_millis(500), "{part} took {:?}", written.elapsed());
        }
        // Its list of things to do, first whole and then only what changed.
        let plan = |input: Value| json!({ "type": "tool_use", "id": "p", "name": "mcp__ccd_turn__update_plan", "input": input, "stop_reason": "tool_use" });
        let to_do = |live: &Live| todo::as_text(&live.todos);
        add(&session, 0, "assistant", plan(json!({ "items": [{ "content": "Count", "status": "in_progress" }, { "content": "Say it", "status": "pending" }] })));
        until(&told, &|live| to_do(live) == "- [~] Count\n- [ ] Say it\n");
        add(&session, 0, "assistant", plan(json!({ "advance": true })));
        until(&told, &|live| to_do(live) == "- [x] Count\n- [~] Say it\n");
        let (again, tells) = follow(&format!("session:{lead}"));
        until(&tells, &|live| to_do(live) == "- [x] Count\n- [~] Say it\n");
        drop(again);
        add(&helper, 0, "assistant", runs("b", "wc -l basket"));
        until(&helps, &|live| live.doing == ran("wc -l basket"));
        // The list of agents gets the same from the reader, without another look at any file.
        assert_eq!(read(&mut store).get(&sub_agent), ran("wc -l basket").as_ref());
        add(&helper, 0, "assistant", says("Three."));
        assert_eq!(until(&helps, &|live| live.doing.is_none()), Live { words: vec!["Three.".into()], ..Live::default() });
        assert!(read(&mut store).is_empty());
        // Nothing of it is in the graph.
        let found: i64 = store.conn.query_row("SELECT count(*) FROM node WHERE body LIKE '%basket%' OR label LIKE '%ls basket%'", [], |r| r.get(0)).unwrap();
        assert_eq!(found, 1, "only the task of the sub-agent is, which is a message");
        drop((page, below));
        assert!(told.recv_timeout(Duration::from_secs(10)).is_err_and(|e| e == RecvTimeoutError::Disconnected), "a closed page is not followed any more");
        drop((app, store));
        fs::remove_dir_all(dir).unwrap();
    }
}
