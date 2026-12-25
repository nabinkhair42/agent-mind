//! Reads the transcripts agents already write to disk and turns them into graph nodes.
//! It never contacts an agent, so it costs no credit and interrupts nothing.

use crate::cursor;
use crate::kiro;
use crate::live::{self, Doing, LONGEST_TOOL};
use crate::models::Choice;
use crate::pictures;
use crate::rollout;
use crate::secrets::clean;
use crate::steps::{self, end_turn, put_thought, put_worked, thought, thought_id};
use crate::store::{Source, Store, clip, index_later, index_now, load_source, local_id, put_edge, put_node, save_source};
use crate::subagents::Subagent;
use crate::team::sent_by;
use crate::turns::{Rights, Turn, Why};
use crate::usage::Meter;
use crate::worktree;
use regex::{Regex, bytes};
use ruzstd::decoding::{FrameDecoder, StreamingDecoder};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::hash::{DefaultHasher, Hasher};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Agent {
    Claude,
    Codex,
    OpenCode,
    Copilot,
    Antigravity,
    Kiro,
    Cursor,
}

impl Agent {
    /// As other computers know it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Copilot => "copilot",
            Self::Antigravity => "antigravity",
            Self::Kiro => "kiro",
            Self::Cursor => "cursor",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        [Self::Claude, Self::Codex, Self::OpenCode, Self::Copilot, Self::Antigravity, Self::Kiro, Self::Cursor].into_iter().find(|agent| agent.name() == name)
    }

    /// The agent whose transcript a `source` row names. Only Codex names its files `rollout-…`, Kiro and Cursor are
    /// known by their folders, the others have one file name each, and OpenCode's rows name its database.
    pub fn of_source(path: &str) -> Self {
        let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
        match file {
            _ if file.starts_with("rollout-") => Self::Codex,
            _ if kiro::owns(path) => Self::Kiro,
            _ if cursor::owns(path) => Self::Cursor,
            "events.jsonl" => Self::Copilot,
            "transcript.jsonl" | "transcript_full.jsonl" => Self::Antigravity,
            _ if file.starts_with("opencode.db") => Self::OpenCode,
            _ => Self::Claude,
        }
    }
}

/// The folders Antigravity's programs have in Google's.
pub const ANTIGRAVITY: [&str; 3] = ["antigravity", "antigravity-cli", "antigravity-ide"];

/// Transcript files in the agents' home folders. A session comes before its subagents, which sit in a folder
/// named after it. A missing folder just means that agent is not installed.
pub fn transcripts(homes: &[(Agent, &Path)]) -> Vec<(Agent, PathBuf)> {
    let mut found = Vec::new();
    for &(agent, home) in homes {
        match agent {
            Agent::Claude => collect(&home.join("projects"), agent, 0, &mut found),
            Agent::Codex => collect(&home.join("sessions"), agent, 0, &mut found),
            Agent::Copilot => collect(&home.join("session-state"), agent, 0, &mut found),
            // The App, the command line and the editor each keep their own folder under `~/.gemini`.
            Agent::Antigravity => {
                for app in ANTIGRAVITY {
                    collect(&home.join(app).join("brain"), agent, 0, &mut found);
                }
            }
            Agent::Kiro => collect(&home.join("sessions"), agent, 0, &mut found),
            Agent::Cursor => cursor::logs(home).for_each(|logs| collect(&logs, agent, 0, &mut found)),
            Agent::OpenCode => {} // A database, read by `crate::opencode`.
        }
    }
    found.sort_by(|a, b| a.1.as_os_str().cmp(b.1.as_os_str()));
    found
}

fn collect(dir: &Path, agent: Agent, depth: u8, out: &mut Vec<(Agent, PathBuf)>) {
    // Kiro keeps copies of files and long outputs further down, which would only cost time.
    let deepest = if agent == Agent::Kiro { 3 } else { 8 };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if depth < deepest {
                collect(&path, agent, depth + 1, out);
            }
        } else if wanted_file(agent, &path, depth) && (entry.file_type().is_ok_and(|t| t.is_file()) || path.exists()) {
            // A link can point at a transcript that is gone.
            out.push((agent, path));
        }
    }
}

/// Where each agent keeps a session's transcript, counted in folders below its sessions folder.
fn wanted_file(agent: Agent, path: &Path, depth: u8) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let jsonl = name.ends_with(".jsonl");
    match agent {
        Agent::Claude => jsonl && (depth == 1 || parent_session(path).is_some()),
        Agent::Codex => depth == 3 && (jsonl || (packed(path) && !plain(path).exists())),
        // `session-state/<id>/events.jsonl`. Archives an unusual setting makes, `events.N.jsonl`, are left out.
        Agent::Copilot => depth == 1 && name == "events.jsonl",
        // `brain/<id>/.system_generated/logs/transcript.jsonl`. The file beside it holds the same rows, uncut.
        Agent::Antigravity => {
            depth == 3
                && (name == "transcript_full.jsonl" || (name == "transcript.jsonl" && !path.with_file_name("transcript_full.jsonl").exists()))
        }
        Agent::Kiro => kiro::wanted_file(path, depth),
        Agent::Cursor => cursor::wanted_file(path, depth),
        Agent::OpenCode => false,
    }
}

/// Codex compresses a transcript after a week without use, and unpacks it again when its session goes on.
pub(crate) fn packed(path: &Path) -> bool {
    path.to_string_lossy().ends_with(".jsonl.zst")
}

/// The name a transcript has when it is not compressed. The graph knows it by this one.
pub(crate) fn plain(path: &Path) -> PathBuf {
    if packed(path) { path.with_extension("") } else { path.to_path_buf() }
}

/// The text of a transcript, compressed or not, from `offset` on. One of Codex comes with the part of another transcript
/// that it goes on from.
pub fn open(path: &Path, offset: u64) -> io::Result<Box<dyn BufRead>> {
    rollout::open(path, offset)?.map_or_else(|| open_alone(path, offset), Ok)
}

/// The text of one file.
pub(crate) fn open_alone(path: &Path, offset: u64) -> io::Result<Box<dyn BufRead>> {
    let mut file = File::open(path)?;
    if !packed(path) {
        file.seek(SeekFrom::Start(offset))?;
        return Ok(Box::new(BufReader::with_capacity(1 << 16, file)));
    }
    let frame = StreamingDecoder::new(BufReader::new(file)).map_err(damaged)?;
    let mut text = BufReader::with_capacity(1 << 16, Unpacked { frame, left: UNPACKED });
    io::copy(&mut text.by_ref().take(offset), &mut io::sink())?;
    Ok(Box::new(text))
}

/// Most bytes one compressed transcript may unpack to, because a tiny file can claim terabytes.
const UNPACKED: u64 = 1 << 30;

struct Unpacked<R: Read> {
    frame: StreamingDecoder<R, FrameDecoder>,
    left: u64,
}

impl<R: BufRead> Read for Unpacked<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.frame.read(buf).map_err(damaged)?;
        self.left = self.left.checked_sub(n as u64).ok_or_else(|| damaged("it unpacks to too much text"))?;
        if n == 0 && !buf.is_empty() && !self.frame.get_mut().fill_buf()?.is_empty() {
            return Err(damaged("it goes on after its end")); // Codex writes one frame.
        }
        Ok(n)
    }
}

fn damaged(why: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// For a subagent's transcript, `…/<session>/subagents/…/agent-x.jsonl`, the session that started it.
pub(crate) fn parent_session(path: &Path) -> Option<String> {
    let folder = path.ancestors().find(|a| a.file_name().is_some_and(|n| n == "subagents"))?.parent()?;
    Some(folder.file_name()?.to_string_lossy().into_owned())
}

/// The reader's place in one transcript.
pub(crate) struct Pass {
    pub src: Source,
    /// The session everything is stored under. For a subagent, the one that started it.
    pub session: String,
    pub subagent: bool,
    /// The sub-agent itself. None for a session, and for a helper of Claude Code that nobody started.
    pub agent: Option<Subagent>,
    /// Set for a thread Codex imported from Claude Code: whether the original can still be read.
    imported: Option<bool>,
    /// When the current Codex turn started, in seconds. Imported rows carry the import date instead.
    turn: Option<i64>,
    /// How the session's last turn went. Not kept for a sub-agent.
    pub last: Turn,
    /// What a rewritten transcript said before and has not repeated yet.
    stale: HashSet<[String; 3]>,
    /// The agent's own key for the row being read, when it has one, so a row written twice is one message.
    key: Option<String>,
    /// It is noted that the agent used a tool since the last message.
    worked: bool,
    /// Where Claude Code was at the last row that says it.
    now_in: Option<String>,
    /// Set for Kiro and Cursor, whose rows do not say everything.
    beside: Option<kiro::Beside>,
}

impl Pass {
    /// The node of whoever this transcript is about. None for a helper that nobody started.
    pub(crate) fn owner(&self) -> Option<String> {
        if self.subagent { self.agent.as_ref().map(|agent| agent.id.clone()) } else { Some(self.session.clone()) }
    }

    pub(crate) fn link(&mut self, tx: &Transaction, src: &str, rel: &str, dst: &str, at: &str) -> rusqlite::Result<()> {
        if !self.stale.is_empty() {
            self.stale.remove(&[src, rel, dst].map(String::from));
        }
        put_edge(tx, src, rel, dst, at)
    }

    /// What a sub-agent did counts for its session too.
    fn did(&mut self, tx: &Transaction, rel: &str, dst: &str, at: &str) -> rusqlite::Result<()> {
        for who in [Some(self.session.clone()), self.agent.as_ref().map(|agent| agent.id.clone())].into_iter().flatten() {
            self.link(tx, &who, rel, dst, at)?;
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Project {
    /// The same on every computer when there is a git remote, otherwise unique to this one.
    pub id: String,
    pub label: String,
}

/// One commit of a repository: when, its hash and its first line.
type Commit = (i64, String, String);

/// The commits of one repository since a time, as they were when git was asked.
struct Log {
    since: i64,
    asked: i64,
    commits: Vec<Commit>,
}

#[derive(Default)]
pub struct Ingester {
    roots: HashMap<String, String>,
    /// With the time when git was asked for the remote.
    pub(crate) projects: HashMap<String, (Project, Instant)>,
    logs: HashMap<String, Log>,
    /// Repositories where git did not answer, and when, so that every session in them does not wait for it again.
    stuck: HashMap<String, Instant>,
    /// Size and time of every transcript that has nothing new. The graph knows them too, but asking it takes longer.
    seen: HashMap<PathBuf, (u64, i64)>,
    /// Kept between files, because a new one for each costs time and memory.
    tail: Vec<u8>,
    /// What each sub-agent that works does, by its node. It comes from the rows that are read anyway, and is never stored.
    pub(crate) turns: HashMap<String, live::Turn>,
    /// Looks only for thoughts, steps and turns, see `steps::Unnoted`. No git, and no words of a message.
    pub(crate) only_notes: bool,
    /// The database of Cursor's editor, which knows the titles and folders of its sessions. Empty where nobody named it.
    pub cursor: PathBuf,
}

impl Ingester {
    pub fn new() -> Self {
        Self::default()
    }

    /// What each sub-agent does at this moment, by its node. After a start it is known from their next step on.
    pub fn doing(&mut self) -> HashMap<String, Doing> {
        let now = live::now();
        self.turns.retain(|_, turn| turn.runs() && now - turn.last < LONGEST_TOOL);
        self.turns.iter().filter_map(|(id, turn)| Some((id.clone(), turn.doing()?))).collect()
    }

    /// Reads whatever was added to one transcript since last time. Returns false if nothing was.
    pub fn file(&mut self, store: &mut Store, agent: Agent, path: &Path) -> Res<bool> {
        let meta = path.metadata()?;
        let modified = meta.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64);
        let (plain, mut state) = (plain(path), (meta.len(), modified));
        let beside = match agent {
            // Claude Code writes in the file beside it that a sub-agent ended, after its last row. The 1 has a graph that
            // knew no sub-agents read them again.
            Agent::Claude if parent_session(path).is_some() => Some(path.with_extension("meta.json")),
            // Kiro finds a title after the first turn.
            Agent::Kiro if kiro::parent(path).is_none() => Some(kiro::header(path)),
            _ => None,
        };
        if let Some(about) = beside.map(|beside| beside.metadata()) {
            let changed = about.as_ref().ok().and_then(|m| m.modified().ok()?.duration_since(UNIX_EPOCH).ok());
            state = (state.0 + 1 + about.map_or(0, |m| m.len()), modified.max(changed.map_or(0, |d| d.as_nanos() as i64)));
        }
        if self.seen.get(path) == Some(&state) {
            return Ok(false);
        }
        let (key, found) = (plain.to_string_lossy(), state);
        if agent == Agent::Codex {
            let mut known = store.conn.prepare_cached("SELECT path FROM source WHERE session = ?1")?;
            let known = known.query_map([session_id(agent, &plain)], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
            if rollout::replaced(path, known.into_iter()) {
                self.seen.insert(path.into(), found);
                return Ok(false);
            }
            state.0 += rollout::before(path)?;
        }
        // A session without `used`, or one of Codex without `rights`, is from a graph that did not look for them.
        let same = "SELECT EXISTS (SELECT 1 FROM source s WHERE path = ?1 AND size = ?2 AND modified = ?3 AND (used IS NOT NULL OR ?4)
            AND (?5 OR EXISTS (SELECT 1 FROM turn WHERE session = s.session AND rights IS NOT NULL)))";
        let helper = agent == Agent::Claude && parent_session(path).is_some();
        if store.conn.prepare_cached(same)?.query_row((&key, state.0 as i64, state.1, helper, agent != Agent::Codex), |r| r.get(0))? {
            self.seen.insert(path.into(), found);
            return Ok(false);
        }
        let changed = self.read(store, agent, path, &plain, state);
        if changed.is_err() {
            self.projects.clear(); // It can hold ids that were rolled back.
        }
        changed
    }

    fn read(&mut self, store: &mut Store, agent: Agent, path: &Path, plain: &Path, state: (u64, i64)) -> Res<bool> {
        let key = plain.to_string_lossy();
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut src = load_source(&tx, &key)?;
        // The end of the part already read tells whether that part is still the same.
        let mut tail = std::mem::take(&mut self.tail);
        tail.clear();
        let from = src.offset.saturating_sub(TAIL as u64);
        let mut reader = open(path, from)?;
        reader.by_ref().take(src.offset - from).read_to_end(&mut tail)?;
        let parent = match agent {
            Agent::Claude => parent_session(path),
            Agent::Kiro => kiro::parent(path),
            Agent::Cursor => cursor::parent(path),
            _ => None,
        };
        let mut subagent = parent.as_ref().filter(|_| agent == Agent::Claude).and_then(|session| Subagent::claude(plain, session));
        let unknown = match &mut subagent {
            Some(agent) => !agent.load(&tx)?,
            None => false,
        };
        // Codex goes on in a new file after an edit, without the messages that the edit took away. An older AgentMind took
        // that file for a session of its own.
        let edited = rollout::edited(plain).filter(|session| agent == Agent::Codex && (src.offset == 0 || src.session != *session));
        let wrong = edited.is_some().then(|| format!("session:{}", src.session));
        let rewritten = edited.is_some() || src.offset > 0 && (unknown || fingerprint(&tail) != src.hash);
        if rewritten {
            src = Source::default();
            tail.clear();
            reader = open(path, 0)?;
        }
        let (start, homeless) = (src.offset, src.cwd.is_empty());
        if src.session.is_empty() {
            src.session = session_id(agent, plain);
        }
        let imported = if agent == Agent::Codex { imported(path, &src.session) } else { None };
        let mut pass = Pass { imported, agent: subagent, ..Pass::new(src, parent.as_deref()) };
        let known = if pass.subagent { Turn::default() } else { Turn::load(&tx, &pass.src.session)? };
        if !rewritten {
            pass.last = known.clone();
        }
        // The session keeps a subagent's old edits, because it cannot tell them from its own.
        if let Some(owner) = pass.owner().filter(|_| rewritten) {
            for owner in std::iter::once(owner).chain(wrong) {
                steps::forget(&tx, &owner)?;
                let stale = tx
                    .prepare("SELECT src, rel, dst FROM edge WHERE (src = ?1 AND rel IN ('in', 'edited', 'committed')) OR (dst = ?1 AND rel = 'said_in')")?
                    .query_map([owner], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]))?
                    .collect::<Result<Vec<_>, _>>()?;
                pass.stale.extend(stale);
            }
        }
        if rewritten && !pass.subagent {
            // Forgetting the subagents' files has them read again, so their edits come back.
            let below = match agent {
                Agent::Kiro => kiro::helpers(plain),
                Agent::Cursor => cursor::helpers(plain),
                _ => plain.with_extension(""),
            };
            let below = format!("{}{}", below.to_string_lossy(), std::path::MAIN_SEPARATOR);
            tx.execute("DELETE FROM source WHERE substr(path, 1, length(?1)) = ?1", [below])?;
            self.seen.clear();
        }
        let mut used = pass.src.used.take().unwrap_or_else(|| {
            // shortcut: only the part that is compared anyway, read the whole transcript if the models of long turns matter.
            let mut used = Choice::default();
            for line in tail.split(|b| *b == b'\n').filter(|line| wanted(agent, line)) {
                let row = serde_json::from_slice(line).unwrap_or_default();
                last_used(agent, &row, &mut used);
                pass.moved(agent, &row);
            }
            used
        });
        if agent == Agent::Kiro {
            pass.beside = Some(kiro::Beside::read(&tx, plain, state.1, &mut pass)?);
        }
        if agent == Agent::Cursor {
            let (beside, now) = cursor::beside(&tx, plain, state.1, &self.cursor, &mut pass)?;
            pass.beside = Some(beside);
            used = if now.model.is_some() { now } else { used };
        }
        // One from before tokens were counted waits for `usage::fill`, which begins at its start.
        pass.src.counted |= start == 0;
        let lead = pass.session.trim_start_matches("session:");
        let mut meter = if pass.src.counted { Some(Meter::new(&tx, agent, path, lead, pass.subagent)?) } else { None };
        index_later(&tx)?;
        let (mut line, mut last_at) = (Vec::new(), String::new());
        let mut rows = HashMap::new(); // The commands of `calls` that this pass read itself.
        loop {
            line.clear();
            reader.read_until(b'\n', &mut line)?;
            if line.last() != Some(&b'\n') {
                break; // End of file, or a row still being written: leave it for the next pass.
            }
            let row_start = pass.src.offset;
            pass.src.offset += line.len() as u64;
            tail.extend_from_slice(&line[line.len().saturating_sub(TAIL)..]);
            if tail.len() > 2 * TAIL {
                tail.drain(..tail.len() - TAIL);
            }
            if !wanted(agent, &line) {
                continue;
            }
            let Ok(mut row) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&line)) else { continue };
            if agent == Agent::Cursor {
                cursor::complete(&tx, &mut row)?;
            }
            pass.key = None;
            if let Some(agent) = &mut pass.agent {
                let at = row["timestamp"].as_str().unwrap_or_default();
                agent.running = claude_running(&row, agent.running);
                agent.seen(at);
                let turn = self.turns.entry(agent.id.clone()).or_default();
                live::told(Agent::Claude, &row, true).into_iter().for_each(|did| turn.take(did, live::seconds(at).unwrap_or_default()));
            }
            last_used(agent, &row, &mut used);
            if let Some(meter) = &mut meter {
                meter.row(&row, &used);
            }
            pass.moved(agent, &row);
            let events = match agent {
                Agent::Claude => claude_events(&row, &mut pass),
                Agent::Codex => codex_events(&row, &mut pass),
                Agent::Copilot => copilot_events(&row, &mut pass),
                Agent::Antigravity => antigravity_events(&row, &mut pass),
                Agent::Kiro => kiro::events(&row),
                Agent::Cursor => cursor::events(&row, &pass.src.calls),
                Agent::OpenCode => Vec::new(),
            };
            if events.is_empty() {
                continue;
            }
            let mut at = row["timestamp"].as_str().unwrap_or_default().to_string();
            let copied = row["type"] == "response_item" && row["payload"]["id"].is_null();
            if let (Some(_), Some(turn), true) = (pass.imported, pass.turn, copied) {
                at = tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch')", [turn], |r| r.get(0))?;
            }
            if agent == Agent::Antigravity {
                at = iso(&tx, &row["created_at"])?;
            }
            if let Some(beside) = &mut pass.beside {
                at = beside.time(&tx, &row)?;
            }
            for (i, event) in events.into_iter().enumerate() {
                match event {
                    Event::Called(_) | Event::Returned(..) | Event::Edited(_) | Event::Ran(..) if self.only_notes => {}
                    Event::Called(id) => {
                        rows.insert(row_start, line.clone());
                        pass.src.calls.push((id, row_start));
                        if pass.src.calls.len() > 50 {
                            rows.remove(&pass.src.calls.remove(0).1); // Interrupted commands never end.
                        }
                    }
                    Event::Returned(id, output) => {
                        let Some(call) = pass.src.calls.iter().position(|c| c.0 == id) else { continue };
                        let (_, offset) = pass.src.calls.remove(call);
                        // From an earlier pass it is read back, so its text never has to be kept in the graph.
                        let row = match rows.remove(&offset) {
                            Some(row) => row,
                            None => {
                                let mut row = Vec::new();
                                open(path, offset)?.read_until(b'\n', &mut row)?;
                                row
                            }
                        };
                        self.commits(&tx, &mut pass, &row, &id, &output, &at)?;
                    }
                    Event::Edited(file) => self.edited(&tx, &mut pass, &file, &at)?,
                    Event::Ran(command, cwd, output) => {
                        let cwd = if cwd.is_empty() { pass.src.cwd.clone() } else { cwd };
                        self.commits_of(&tx, &mut pass, Run { command: &command, cwd: &cwd, from: seconds(&tx, &at)?, output: &output }, &at)?
                    }
                    Event::Said(..) if pass.subagent && pass.agent.is_none() => {}
                    Event::Said(who, text) => {
                        let key = pass.key.clone().unwrap_or_else(|| format!("{row_start}.{i}"));
                        pass.worked = false;
                        // Of an old message only its pictures are looked for.
                        let text = if self.only_notes && who == "user" { pictures::signed(pictures::split(&text).0, "") } else { text };
                        said_in(&tx, &mut pass, who, if self.only_notes && who != "user" { "" } else { &text }, &at, &key)?
                    }
                    Event::Worked => {
                        if let Some(owner) = pass.owner().filter(|_| !std::mem::replace(&mut pass.worked, true)) {
                            put_worked(&tx, &owner, &at)?;
                        }
                        continue;
                    }
                    Event::Thought(text, ms) => {
                        let key = pass.key.clone().unwrap_or_else(|| row_start.to_string());
                        if let Some(owner) = pass.owner() {
                            put_thought(&tx, &owner, &key, &at, (text.as_str(), ms))?;
                        }
                        continue; // It says nothing about the session itself.
                    }
                    Event::Ended(ms) => {
                        if let Some(owner) = pass.owner() {
                            end_turn(&tx, &owner, &at, ms)?;
                        }
                        continue;
                    }
                }
                last_at = last_at.max(at.clone());
            }
        }
        if let Some(now) = pass.now_in.take() {
            pass.src.worktree = self.moved_into(&pass.src.cwd, &now).unwrap_or_default();
        }
        let writes = tx.total_changes();
        if let Some(beside) = pass.beside.as_ref().filter(|_| !pass.subagent) {
            last_at = beside.latest(&tx, &pass.session, last_at)?;
        }
        if !last_at.is_empty() && !pass.subagent && !self.only_notes {
            let (session, project) = (pass.session.clone(), self.project(&tx, &pass.src.cwd)?);
            let title = if pass.src.title.is_empty() { "Untitled session" } else { &pass.src.title };
            let project_id = format!("project:{}", project.id);
            put_node(&tx, &project_id, "project", &project.label, "", &last_at)?;
            put_node(&tx, &session, "session", title, &used.body(), &last_at)?;
            pass.link(&tx, &session, "in", &project_id, &last_at)?;
            if homeless && !pass.src.cwd.is_empty() {
                // It was filed under an unknown project until it told its folder.
                tx.execute("DELETE FROM edge WHERE src = ?1 AND rel = 'in' AND dst <> ?2", [&session, &project_id])?;
            }
        }
        if let Some(agent) = &pass.agent {
            agent.save(&tx, &pass.src.title)?;
        }
        if !pass.subagent {
            tx.execute("UPDATE node SET body = ?2 WHERE id = ?1 AND body <> ?2", [&pass.session, &used.body()])?;
        }
        pass.src.used = Some(used);
        pass.src.noted |= start == 0;
        if let Some(meter) = meter {
            meter.save(&tx)?;
        }
        if agent == Agent::Codex && pass.last.rights.is_none() {
            if start > 0 {
                pass.last = codex_turns(path, pass.src.offset)?;
            }
            pass.last.rights.get_or_insert(None);
        }
        if !pass.subagent && pass.last != known {
            pass.last.save(&tx, &pass.src.session)?;
        }
        let changed = pass.src.offset != start || rewritten || tx.total_changes() > writes;
        forget(&tx, &pass)?;
        index_now(&tx)?;
        pass.src.hash = fingerprint(&tail);
        self.tail = tail;
        (pass.src.size, pass.src.modified) = state;
        save_source(&tx, &key, &pass.src)?;
        tx.commit()?;
        Ok(changed)
    }

    /// Files are named by their place in their own repository, which can differ from the session's.
    pub(crate) fn edited(&mut self, tx: &Transaction, pass: &mut Pass, file: &str, at: &str) -> Res<()> {
        let cwd = tidy(&pass.src.cwd);
        let path = join(&cwd, file);
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let (project, name) = if let Some(root) = self.root(folder) {
            let name = path[root.len()..].trim_start_matches('/');
            // A removed worktree is found through the repository around it.
            let name = name.strip_prefix(".claude/worktrees/").and_then(|n| n.split_once('/')).map_or(name, |(_, n)| n);
            (self.project(tx, &root)?.id, name)
        } else if let Some(name) = path.strip_prefix(&cwd).and_then(|n| n.strip_prefix('/')) {
            (self.project(tx, &cwd)?.id, name)
        } else {
            (local_id(tx, "")?, path.as_str())
        };
        let name = clean(name); // The id is made from it.
        let id = format!("file:{project}:{name}");
        put_node(tx, &id, "file", &name, "", at)?;
        Ok(pass.did(tx, "edited", &id, at)?)
    }

    /// Stores the commits one command made. Agents often commit with -q, which prints nothing, so git is asked too.
    /// Another agent can commit in the same seconds, so a commit counts only when git printed it for this
    /// command, or when its first line is in the command itself.
    fn commits(&mut self, tx: &Transaction, pass: &mut Pass, row: &[u8], id: &str, output: &str, at: &str) -> Res<()> {
        let mut row: Value = serde_json::from_str(&String::from_utf8_lossy(row)).unwrap_or_default();
        if row["role"].is_string() {
            cursor::complete(tx, &mut row)?;
        }
        let Some(command) = calls(&row).find(|(call, _)| *call == id).map(|(_, command)| command) else { return Ok(()) };
        let cwd = match row["payload"]["args"]["cwd"].as_str().or(cursor::folder(&row, id)) {
            Some(folder) => join(&pass.src.cwd, folder), // Kiro's and Cursor's.
            None => row["cwd"].as_str().unwrap_or(&pass.src.cwd).to_string(),
        };
        // Kiro writes this row when the command has ended, or without a time. It began after the last message.
        let began = pass.beside.as_ref().map(|beside| beside.said.as_str()).filter(|said| !said.is_empty());
        let from = seconds(tx, began.or(row["timestamp"].as_str()).unwrap_or_default())?;
        self.commits_of(tx, pass, Run { command: &command, cwd: &cwd, from, output }, at)
    }

    /// The commits a command that ended at `at` made, in its own folder or the folders it names.
    pub(crate) fn commits_of(&mut self, tx: &Transaction, pass: &mut Pass, run: Run, at: &str) -> Res<()> {
        let Run { command, cwd, from, output } = run;
        static PRINTED: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?m)^\[[^\[\]\n]+ ([0-9a-f]{7,40})\] (.+)$").unwrap());
        if !can_commit(command) {
            return Ok(());
        }
        let cwd = tidy(cwd);
        let to = seconds(tx, pass.beside.as_ref().and_then(|beside| beside.until.as_deref()).unwrap_or(at))? + 1;

        let mut printed: Vec<(String, String)> =
            PRINTED.captures_iter(output).map(|c| (c[1].to_string(), c[2].trim().to_string())).collect();
        let mut found: Vec<(String, String, String)> = Vec::new(); // Repository, hash, first line.
        let squeezed = squeeze(command);
        let mut roots = Vec::new();
        for folder in std::iter::once(cwd.clone()).chain(folders(command).map(|folder| join(&cwd, folder))) {
            if let Some(root) = self.root(&folder)
                && !roots.contains(&root)
            {
                roots.push(root);
            }
        }
        for root in &roots {
            for (_, hash, subject) in self.log(root, from, to)?.iter().filter(|(time, _, _)| (from..=to).contains(time)) {
                let known = printed.iter().position(|(short, _)| hash.starts_with(short));
                let words = squeeze(subject);
                if known.is_some() || (words.len() >= 8 && squeezed.contains(&words)) {
                    known.map(|i| printed.remove(i));
                    found.push((root.clone(), hash.clone(), subject.clone()));
                }
            }
        }
        let home = roots.last().unwrap_or(&cwd).clone();
        found.extend(printed.into_iter().map(|(hash, subject)| (home.clone(), hash, subject))); // Gone from the repository.
        for (root, hash, subject) in found {
            let id = format!("commit:{}:{hash}", self.project(tx, &root)?.id);
            put_node(tx, &id, "commit", &format!("{} {subject}", &hash[..7]), "", at)?;
            pass.did(tx, "committed", &id, at)?;
        }
        Ok(())
    }

    /// Every commit git still knows of, including amended ones and those of removed branches.
    fn log(&mut self, root: &str, from: i64, to: i64) -> Res<&[Commit]> {
        let repository = main_folder(root);
        let known = self.logs.get(&repository);
        if known.is_none_or(|log| from < log.since || to > log.asked) {
            let since = known.map_or(from, |log| log.since.min(from)) - 30 * 86400;
            let asked = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
            let since_arg = format!("--since=@{since}");
            let out = self.git(root, &["log", "--all", "--reflog", "--no-show-signature", "--format=%ct %H %s", &since_arg])?;
            let commit = |line: &str| {
                let mut parts = line.splitn(3, ' ');
                Some((parts.next()?.parse().ok()?, parts.next()?.to_string(), parts.next()?.to_string()))
            };
            let commits = out.unwrap_or_default().lines().filter_map(commit).collect();
            self.logs.insert(repository.clone(), Log { since, asked, commits });
        }
        Ok(&self.logs[&repository].commits)
    }

    /// None when git refuses. An error when it was cut off, so that the transcript is read again later: "no commits"
    /// would otherwise be recorded for good.
    fn git(&mut self, root: &str, args: &[&str]) -> Res<Option<String>> {
        if self.stuck.get(root).is_none_or(|at| at.elapsed() > GIT_RETRY) {
            if let Some(answer) = git(root, args, GIT_LIMIT) {
                return Ok(answer);
            }
            self.stuck.insert(root.into(), Instant::now());
        }
        Err("git did not answer in time in this session's project".into())
    }

    /// The worktree of the same repository that a session is in now, when it did not begin there.
    fn moved_into(&mut self, cwd: &str, now: &str) -> Option<String> {
        let (from, to) = (self.root(&tidy(cwd))?, self.root(&tidy(now))?);
        // Git writes the real path of the main checkout, and the session can have come through a link.
        let real = |root: &str| Path::new(&main_folder(root)).canonicalize().ok();
        (from != to && to != main_folder(&to) && real(&from) == real(&to)).then_some(to)
    }

    /// The git remote names a project the same way on every computer.
    /// Without one the id belongs to this computer, so unrelated folders with one name stay apart.
    pub(crate) fn project(&mut self, tx: &Transaction, folder: &str) -> Res<Project> {
        let folder = tidy(folder);
        let (root, place) = self.place(tx, &folder)?;
        let known = self.projects.get(&place).cloned();
        let project = match known {
            Some((project, asked)) if root.is_none() || asked.elapsed() < ASK_AGAIN => project,
            known => {
                let remote = match root {
                    Some(root) => match (self.git(&root, &["remote", "get-url", "origin"]), known) {
                        (Err(_), Some((project, _))) => return Ok(project), // Git is silent, and the session goes on.
                        (answer, _) => answer?,
                    },
                    None => None,
                };
                let project = match remote.and_then(|url| normalize_remote(url.trim(), &ssh_hosts())) {
                    Some(name) => {
                        let project = Project { id: clean(&name), label: clean(&name) };
                        self.renamed(tx, &place, &project)?;
                        project
                    }
                    None => {
                        let name = place.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("unknown");
                        Project { id: local_id(tx, &place)?, label: clean(&format!("local/{name}")) }
                    }
                };
                self.projects.insert(place.clone(), (project.clone(), Instant::now()));
                project
            }
        };
        // Before it had a repository or a remote, a folder had an id of its own, and no other folder ever has that one.
        for folder in [&folder, &place] {
            let mut own = tx.prepare_cached("SELECT 'project:' || value FROM meta WHERE key = 'folder:' || ?1 AND ?1 <> ''")?;
            if let Some(old) = own.query_row([folder], |r| r.get::<_, String>(0)).optional()? {
                move_sessions(tx, &old, &project, |_| Ok(true))?;
            }
        }
        Ok(project)
    }

    /// The repository that a folder is in, and the folder that stands for its project.
    fn place(&mut self, tx: &Transaction, folder: &str) -> Res<(Option<String>, String)> {
        if let Some(root) = self.root(folder) {
            let main = main_folder(&root);
            if main != root {
                let note = "INSERT INTO meta VALUES ('worktree:' || ?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE value <> excluded.value";
                tx.prepare_cached(note)?.execute([&root, &main])?;
            }
            return Ok((Some(root), main));
        }
        // A worktree that was removed still belongs to its repository.
        let main = main_of_removed(tx, folder)?;
        Ok((main.as_ref().and_then(|main| self.root(main)), main.unwrap_or(folder.into())))
    }

    /// Takes the sessions along when the remote of a checkout is another one than before. Another checkout can still have
    /// the old one, so only sessions that worked nowhere else move.
    fn renamed(&mut self, tx: &Transaction, place: &str, project: &Project) -> Res<()> {
        let before: Option<String> = tx.query_row("SELECT value FROM meta WHERE key = 'remote:' || ?1", [place], |r| r.get(0)).optional()?;
        if before.as_ref() == Some(&project.id) {
            return Ok(());
        }
        if let Some(before) = before {
            move_sessions(tx, &format!("project:{before}"), project, |session| {
                let mut cwds = tx.prepare_cached("SELECT cwd FROM source WHERE 'session:' || session = ?1")?;
                let cwds = cwds.query_map([session], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
                for cwd in &cwds {
                    if self.place(tx, &tidy(cwd))?.1 != place {
                        return Ok(false);
                    }
                }
                Ok(!cwds.is_empty())
            })?;
        }
        tx.execute("INSERT OR REPLACE INTO meta VALUES ('remote:' || ?1, ?2)", [place, &project.id])?;
        Ok(())
    }

    /// Looks once at every folder that only this computer knew by name, so that quiet sessions move too when it has a remote
    /// by now. Each folder is a step of its own, and what is left is found with the next start.
    pub fn move_quiet(&mut self, store: &mut Store) -> Res<()> {
        let folders = "SELECT substr(key, 8) FROM meta WHERE key GLOB 'folder:?*'
                         AND EXISTS (SELECT 1 FROM edge WHERE dst = 'project:' || value AND rel = 'in')";
        let folders = store.conn.prepare(folders)?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        for folder in folders {
            let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            match self.project(&tx, &folder) {
                Ok(_) => tx.commit()?,
                Err(_) => self.projects.clear(), // Git is silent there. The others need not wait for it.
            }
        }
        Ok(())
    }

    /// The nearest folder with a `.git`, starting at `folder`, which may itself be gone.
    fn root(&mut self, folder: &str) -> Option<String> {
        // A worktree goes when its work is done.
        if let Some(root) = self.roots.get(folder).filter(|root| Path::new(root).join(".git").exists()) {
            return Some(root.clone());
        }
        let absolute = Path::new(folder).is_absolute();
        let root = Path::new(folder).ancestors().find(|a| absolute && a.join(".git").exists());
        let root = root.map(|r| r.to_string_lossy().into_owned())?;
        self.roots.insert(folder.to_string(), root.clone()); // Only what was found: an agent can make a repository any time.
        Some(root)
    }
}

impl Pass {
    fn moved(&mut self, agent: Agent, row: &Value) {
        if agent == Agent::Claude && !self.subagent && row["isSidechain"] != true && let Some(now) = row["cwd"].as_str() {
            self.now_in = Some(now.into());
        }
    }

    pub(crate) fn new(src: Source, parent: Option<&str>) -> Self {
        let session = format!("session:{}", parent.unwrap_or(&src.session));
        Self { subagent: parent.is_some(), agent: None, session, imported: None, turn: None, last: Turn::default(), stale: HashSet::new(), key: None, worked: false, now_in: None, beside: None, src }
    }
}

/// Files the sessions of the project `old` that are `wanted` under `project`, which is the same one by its present name.
fn move_sessions(tx: &Transaction, old: &str, project: &Project, mut wanted: impl FnMut(&str) -> Res<bool>) -> Res<()> {
    let new = format!("project:{}", project.id);
    if old == new {
        return Ok(());
    }
    let mut sessions = tx.prepare_cached("SELECT src, at FROM edge WHERE dst = ?1 AND rel = 'in'")?;
    for (session, at) in sessions.query_map([old], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<(String, String)>>>()? {
        if wanted(&session)? {
            put_node(tx, &new, "project", &project.label, "", &at)?;
            put_edge(tx, &session, "in", &new, &at)?;
            tx.prepare_cached("DELETE FROM edge WHERE src = ?1 AND rel = 'in' AND dst = ?2")?.execute([&session, old])?;
            tx.prepare_cached("DELETE FROM node WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM edge WHERE dst = ?1)")?.execute([old])?;
        }
    }
    Ok(())
}

/// Removes what a rewritten transcript no longer says, with the nodes that nothing else mentions.
fn forget(tx: &Transaction, pass: &Pass) -> rusqlite::Result<()> {
    for [src, rel, dst] in &pass.stale {
        tx.prepare_cached("DELETE FROM edge WHERE src = ?1 AND rel = ?2 AND dst = ?3")?.execute([src, rel, dst])?;
    }
    let mut orphan = tx.prepare_cached(
        "DELETE FROM node WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM edge WHERE src = ?1 AND rel <> 'from') AND NOT EXISTS (SELECT 1 FROM edge WHERE dst = ?1)",
    )?;
    for id in pass.stale.iter().flat_map(|[src, _, dst]| [src, dst]) {
        if orphan.execute([id])? > 0 {
            tx.prepare_cached("DELETE FROM edge WHERE src = ?1")?.execute([id])?;
        }
    }
    Ok(())
}

/// How much of the part already read is compared to see whether it is still the same.
// shortcut: edits before the last megabyte go unnoticed, compare more if edits deep inside long transcripts matter.
const TAIL: usize = 1 << 20;

fn fingerprint(tail: &[u8]) -> i64 {
    let mut hash = DefaultHasher::new();
    hash.write(&tail[tail.len().saturating_sub(TAIL)..]);
    hash.finish() as i64
}

/// Shorter than others wait for the graph, which is locked while a transcript is read.
const GIT_LIMIT: Duration = Duration::from_secs(20);
const GIT_RETRY: Duration = Duration::from_secs(10 * 60);
/// How long the remote of a repository is taken for the same.
const ASK_AGAIN: Duration = Duration::from_secs(60);

/// Runs a command that must not hold anything up for good. What it writes to standard error is left out.
pub fn output(command: &mut Command, limit: Duration) -> io::Result<Output> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut pipe = child.stdout.take().unwrap();
    let (done, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = done.send(pipe.read_to_end(&mut out).map(|_| out));
    });
    let read = read.recv_timeout(limit);
    if read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let stdout = read.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "it did not answer in time"))??;
    Ok(Output { status, stdout, stderr: Vec::new() })
}

/// Runs git in a folder that may belong to anyone: nothing it is configured to start may run.
/// None when it was cut off, and Some(None) when it is missing or refuses.
fn git(folder: &str, args: &[&str], limit: Duration) -> Option<Option<String>> {
    let mut command = Command::new("git");
    // Ctrl+C must not stop git halfway: its commits would then be missing for good.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // No console, and no window for one.
    command
        .args(["--no-optional-locks", "--no-pager", "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null"])
        .args(["-c", "log.showSignature=false", "-C", folder])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    match output(&mut command, limit) {
        Err(e) if e.kind() == io::ErrorKind::TimedOut => None,
        // Without a code, something stopped it.
        Ok(out) if out.status.code().is_none() => None,
        out => Some(out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned())),
    }
}

/// The main checkout that a removed worktree belonged to, as it was noted while the worktree was there. `folder` is in it.
pub fn main_of_removed(conn: &Connection, folder: &str) -> Res<Option<String>> {
    let folder = tidy(folder);
    let mut known = conn.prepare_cached("SELECT value FROM meta WHERE key = 'worktree:' || ?1")?;
    let mut above = Path::new(&folder).ancestors().filter_map(|folder| known.query_row([folder.to_str()?], |r| r.get(0)).ok());
    Ok(above.next())
}

/// The main checkout of the repository that `root` is a worktree of, or else `root`.
fn main_folder(root: &str) -> String {
    worktree::home(Path::new(root)).map_or(root.into(), |main| tidy(&main.to_string_lossy()))
}

/// One spelling for a path: `C:\app\.\src` and `c:/app/src` are the same place.
fn tidy(path: &str) -> String {
    let drive = path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic();
    let mut path = path.to_string();
    if drive || path.starts_with("\\\\") {
        path = path.replace('\\', "/");
        path[..1].make_ascii_lowercase();
    }
    let mut parts: Vec<&str> = Vec::new();
    for (i, part) in path.split('/').enumerate() {
        match part {
            ".." => drop(parts.pop()),
            "." => {}
            "" if i > 1 => {}
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

/// Git Bash, which Claude Code uses on Windows, writes `C:\Users` as `/c/Users`.
fn from_git_bash(path: &str) -> Option<String> {
    let (drive, rest) = path.strip_prefix('/')?.split_at_checked(1)?;
    (drive.as_bytes()[0].is_ascii_alphabetic() && rest.starts_with('/')).then(|| format!("{drive}:{rest}"))
}

/// `path` as seen from `folder`.
fn join(folder: &str, path: &str) -> String {
    if let Some(path) = from_git_bash(path).filter(|_| cfg!(windows)) {
        return tidy(&path);
    }
    let home = path.strip_prefix("~/").and_then(|rest| Some((std::env::home_dir()?, rest)));
    if let Some((home, rest)) = home {
        return tidy(&format!("{}/{rest}", home.to_string_lossy()));
    }
    let absolute = path.starts_with(['/', '\\']) || path.as_bytes().get(1) == Some(&b':');
    if absolute { tidy(path) } else { tidy(&format!("{folder}/{path}")) }
}

/// Leaves out what a shell needs around a text, so a commit's first line can be found in its command.
fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && !"\"'`\\".contains(*c)).collect()
}

pub(crate) enum Event {
    Said(&'static str, String),
    Edited(String),
    /// A command that can commit was started, and later ended with this output.
    Called(String),
    Returned(String, String),
    /// A command, the folder it ran in, and its output, all in one row.
    Ran(String, String, String),
    /// What the agent thought, and for how many milliseconds, see `steps::thought`.
    Thought(String, Option<i64>),
    /// The agent used a tool.
    Worked,
    /// A turn ended, after so many milliseconds when the agent says it.
    Ended(Option<i64>),
}

pub(crate) fn said_in(tx: &Transaction, pass: &mut Pass, who: &str, text: &str, at: &str, n: &str) -> rusqlite::Result<()> {
    // A teammate's task is named by its own words, and a follow-up names no session.
    if pass.src.title.is_empty() && who == "user" && sent_by("Follow-up", text).is_none() {
        let text = pictures::noted(text);
        let text = pictures::words(&text);
        let words = sent_by("Task", text).map_or(text, |(_, words)| words.trim_start());
        pass.src.title = clip(&clean(words.lines().next().unwrap_or_default()), 80);
    }
    let (id, kind, whose) = match &pass.agent {
        Some(agent) => (format!("{}:{n}", agent.id.replacen("subagent", "submessage", 1)), "submessage", agent.id.clone()),
        None => (format!("message:{}:{n}", pass.src.session), "message", pass.session.clone()),
    };
    put_node(tx, &id, kind, who, text, at)?;
    pass.link(tx, &id, "said_in", &whose, at)
}

/// Cheap check that avoids parsing the large bookkeeping rows that make up most of a transcript.
fn wanted(agent: Agent, line: &[u8]) -> bool {
    static CLAUDE: LazyLock<bytes::Regex> =
        LazyLock::new(|| bytes::Regex::new(r#""type":"(?:user|assistant|ai-title|custom-title|queued_command|permission-mode)"|"subtype":"(?:turn_duration|compact_boundary)""#).unwrap());
    static CODEX: LazyLock<bytes::Regex> =
        LazyLock::new(|| bytes::Regex::new(r#""(?:response_item|session_meta|turn_context|(?:task|turn)_(?:started|complete)|turn_aborted|token_count|token_usage_record)"|"type":"Reasoning""#).unwrap());
    static COPILOT: LazyLock<bytes::Regex> = LazyLock::new(|| {
        bytes::Regex::new(r#""type":"(?:session\.start|session\.context_changed|session\.resume|session\.model_change|user\.message|assistant\.message|tool\.execution_start|tool\.execution_complete|session\.error|session\.usage_record|session\.shutdown|abort)""#).unwrap()
    });
    match agent {
        Agent::Claude => CLAUDE.is_match(line),
        Agent::Codex => CODEX.is_match(line),
        Agent::Copilot => COPILOT.is_match(line),
        Agent::Antigravity | Agent::Cursor => true,
        Agent::Kiro => kiro::wanted(line),
        Agent::OpenCode => false,
    }
}

/// One command an agent ran. It began at `from`, in seconds since 1970.
pub(crate) struct Run<'a> {
    pub command: &'a str,
    pub cwd: &'a str,
    pub from: i64,
    pub output: &'a str,
}

/// Whether a command can make a commit.
pub(crate) fn can_commit(command: &str) -> bool {
    static COMMITS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bgit\b[^\n;&|]*\b(?:commit|cherry-pick|revert|merge|am)\b").unwrap());
    COMMITS.is_match(command)
}

/// The folders that a command goes to. Only in quotes can one have a space.
// shortcut: `my\ shop` is not read, add it when an agent writes paths like that.
fn folders(command: &str) -> impl Iterator<Item = &str> {
    static FOLDER: LazyLock<Regex> = LazyLock::new(|| {
        let quoted = r#"\\?"([^"\n]+)"|'([^'\n]+)'"#;
        let plain = r#"\\?["']?((?:[A-Za-z]:(?:\\+[^\s"'\\;&|)$`]+)+|[^\s"'\\;&|)$`]+))"#;
        // A quote right behind `cd` is the end of a text.
        let (goes, workdir) = (r"\b(?:cd|git\s+-C)", r#"\bworkdir\\?["']?\s*:"#);
        Regex::new(&format!(r"(?:{goes}\s+|{workdir}\s*)(?:{quoted})|(?:{goes}|{workdir})\s*{plain}")).unwrap()
    });
    // In JSON the quote at the end has a backslash before it.
    FOLDER.captures_iter(command).filter_map(|c| c.iter().skip(1).flatten().next()).map(|folder| folder.as_str().trim_end_matches('\\'))
}

/// The files a patch in Codex's format changes.
pub(crate) fn patched(patch: &str) -> impl Iterator<Item = String> + '_ {
    static PATCH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\*\*\* (?:Add|Update|Delete) File: ([^\n"]+)"#).unwrap());
    PATCH.captures_iter(patch).map(|c| c[1].trim().to_string())
}

fn seconds(tx: &Transaction, at: &str) -> rusqlite::Result<i64> {
    tx.query_row("SELECT coalesce(unixepoch(?1), 0)", [at], |r| r.get(0))
}

/// A time as the graph writes it, from a text, from seconds or milliseconds since 1970, or from `{"seconds": n}`.
pub(crate) fn iso(tx: &Transaction, at: &Value) -> rusqlite::Result<String> {
    let number = at.as_f64().or_else(|| at["seconds"].as_f64());
    match (at.as_str(), number) {
        (Some(text), _) => Ok(text.to_string()),
        (_, Some(n)) => {
            let seconds = if n > 1e11 { n / 1000. } else { n }; // Milliseconds after the year 5138.
            // Out of range gives nothing, like no time at all.
            tx.query_row("SELECT coalesce(strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch'), '')", [seconds], |r| r.get(0))
        }
        _ => Ok(String::new()),
    }
}

/// The session a transcript belongs to, from its path.
pub(crate) fn session_id(agent: Agent, plain: &Path) -> String {
    let folder = |n: usize| plain.ancestors().nth(n).and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
    match agent {
        // `session-state/<id>/events.jsonl`
        Agent::Copilot => folder(1),
        // `brain/<id>/.system_generated/logs/transcript.jsonl`
        Agent::Antigravity => folder(3),
        Agent::Kiro => kiro::session_id(plain),
        Agent::Codex if let Some(session) = rollout::edited(plain) => session,
        _ => {
            let stem = plain.file_stem().unwrap_or_default().to_string_lossy();
            // Codex names files rollout-<time>-<uuid>; Claude uses the bare uuid.
            stem.get(stem.len().saturating_sub(36)..).unwrap_or(&stem).to_string()
        }
    }
}

/// The commands in one row that can commit, with their ids.
pub(crate) fn calls(row: &Value) -> impl Iterator<Item = (&str, String)> {
    let claude = row["message"]["content"].as_array().into_iter().flatten().filter(|p| p["type"] == "tool_use");
    let claude = claude.filter_map(|p| Some((p["id"].as_str()?, p["input"]["command"].as_str()?)));
    let p = &row["payload"];
    let codex = p["call_id"].as_str().zip(p["input"].as_str().or(p["arguments"].as_str()));
    let copilot = row["data"]["toolCallId"].as_str().zip(row["data"]["arguments"]["command"].as_str());
    claude.chain(codex).chain(copilot).chain(kiro::commands(row)).filter(|(_, command)| can_commit(command)).map(|(id, command)| (id, command.to_string()))
}

/// The text of a message or a tool's output, which is either a string or a list of parts.
pub(crate) fn texts(content: &Value) -> impl Iterator<Item = &str> {
    content.as_str().into_iter().chain(content.as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()))
}

/// Notes the model and the effort when a row names them.
pub(crate) fn last_used(agent: Agent, row: &Value, used: &mut Choice) {
    let d = &row["data"];
    let (model, effort) = match (agent, row["type"].as_str()) {
        (Agent::Claude, Some("assistant")) if row["isSidechain"] != true => (&row["message"]["model"], &row["effort"]),
        (Agent::Codex, Some("turn_context")) => (&row["payload"]["model"], &row["payload"]["effort"]),
        (Agent::Copilot, Some("session.start" | "session.resume")) => (&d["selectedModel"], &d["reasoningEffort"]),
        (Agent::Copilot, Some("session.model_change")) => (&d["newModel"], &d["reasoningEffort"]),
        // It names the model that answered, also when Copilot chose it, but no effort.
        (Agent::Copilot, Some("assistant.message")) if !row["agentId"].is_string() => (&d["model"], &Value::Null),
        _ => return,
    };
    let now = Choice::new(model.as_str(), effort.as_str());
    // What Claude Code itself says has the model `<synthetic>`.
    if now.model.is_some() {
        let effort = if row["type"] == "assistant.message" { used.effort.take() } else { now.effort };
        *used = Choice { effort, ..now };
    }
}

fn claude_events(row: &Value, pass: &mut Pass) -> Vec<Event> {
    let mut out = Vec::new();
    // Rows from before Claude Code recorded an origin have none. A mod hands over follow-ups, and that of AgentMind also
    // those of teammates.
    let human = |row: &Value| match row["origin"]["kind"].as_str() {
        None | Some("human") => true,
        Some("plugin") => row["origin"]["asUser"] == true || row["origin"]["name"] == "agentmind",
        _ => false,
    };
    // Beside each prompt, and in a row of its own when the person chose another one.
    if let Some(mode) = row["permissionMode"].as_str().filter(|_| !pass.subagent && row["isSidechain"] != true) {
        pass.last.rights = Some(Rights::of_claude(mode));
    }
    match row["type"].as_str() {
        Some("custom-title") => {
            pass.src.title = clean(row["customTitle"].as_str().unwrap_or_default());
            pass.src.custom_title = true;
        }
        Some("ai-title") if !pass.src.custom_title => pass.src.title = clean(row["aiTitle"].as_str().unwrap_or_default()),
        // Written while the agent was busy.
        Some("attachment") => {
            let queued = &row["attachment"];
            let prompt = queued["type"] == "queued_command" && queued["commandMode"] != "task-notification";
            if prompt && (human(queued) || pass.subagent) && queued["isMeta"] != true {
                out.extend(texts(&queued["prompt"]).filter_map(|text| said("user", unframed(text), true)));
                with_pictures(&mut out, Agent::Claude, row);
            }
        }
        Some(who @ ("user" | "assistant")) => {
            if row["isMeta"] == true || row["isCompactSummary"] == true || (row["isSidechain"] == true && !pass.subagent) {
                return out;
            }
            if pass.src.cwd.is_empty() {
                pass.src.cwd = row["cwd"].as_str().unwrap_or_default().to_string();
            }
            let who = if who == "user" { "user" } else { "assistant" };
            let content = &row["message"]["content"];
            let at = row["timestamp"].as_str().unwrap_or_default();
            if who == "assistant" && row["isApiErrorMessage"] == true {
                let limit = &row["quotaLimits"];
                match row["error"].as_str() {
                    // A server that is too busy for a moment has the same name.
                    Some("rate_limit") if limit["status"] == "rejected" => pass.last.stops(at, Why::Credit, limit["resetsAt"].as_f64().map(|at| at as i64)),
                    Some("billing_error") => pass.last.stops(at, Why::Credit, None),
                    _ => pass.last.stops(at, Why::Error, None),
                }
            } else if who == "assistant" && row["message"]["model"] != "<synthetic>" {
                pass.last.answers(at);
            } else if who == "user" && texts(content).any(|text| text.starts_with("[Request interrupted")) {
                pass.last.stops(at, Why::Stopped, None);
            }
            // It writes this alone when a copy goes on that ends with something else than an answer.
            if who == "assistant" && row["message"]["model"] == "<synthetic>" && texts(content).eq(["No response requested."]) {
                return out;
            }
            // Nobody types to a subagent: its prompts come from the agent that leads it.
            if human(row) || pass.subagent {
                let typed = row["origin"]["kind"] == "human" || row["promptSource"].is_string() || pass.subagent;
                out.extend(texts(content).filter_map(|text| said(who, unframed(text), typed)));
                if who == "user" {
                    with_pictures(&mut out, Agent::Claude, row);
                }
            }
            out.extend(thought(Agent::Claude, row).map(|(text, ms)| Event::Thought(text, ms)));
            for part in content.as_array().into_iter().flatten() {
                if part["type"] == "tool_use" {
                    out.push(Event::Worked);
                }
                match part["type"].as_str() {
                    Some("tool_use") if matches!(part["name"].as_str(), Some("Edit" | "MultiEdit" | "Write" | "NotebookEdit")) => {
                        let input = &part["input"];
                        let path = input["file_path"].as_str().or(input["notebook_path"].as_str());
                        out.extend(path.map(|p| Event::Edited(p.to_string())));
                    }
                    Some("tool_result") if !pass.src.calls.is_empty() => out.extend(returned(&part["tool_use_id"], &part["content"])),
                    _ => {}
                }
            }
            out.extend(calls(row).map(|(id, _)| Event::Called(id.to_string())));
            // Sub-agents and sessions in an editor have no row for the end of a turn.
            if claude_running(row, None).is_none() {
                out.push(Event::Ended(None));
            }
        }
        Some("system") if row["subtype"] == "turn_duration" && row["isSidechain"] != true && !pass.subagent => {
            out.push(Event::Ended(row["durationMs"].as_i64()));
        }
        _ => {}
    }
    out
}

/// How many tools a sub-agent waits for after this row, or None once it ended.
pub(crate) fn claude_running(row: &Value, before: Option<u32>) -> Option<u32> {
    let content = &row["message"]["content"];
    let count = |kind: &str| content.as_array().into_iter().flatten().filter(|p| p["type"] == kind).count() as u32;
    match row["type"].as_str() {
        Some("assistant") => match row["message"]["stop_reason"].as_str() {
            Some("end_turn" | "stop_sequence" | "refusal") => None,
            _ => Some(before.unwrap_or(0) + count("tool_use")),
        },
        Some("user") => {
            // This tool gives back the result of a workflow's agent and ends it.
            let mut results = content.as_array().into_iter().flatten().flat_map(|p| texts(&p["content"]));
            let over = texts(content).any(|t| t.starts_with("[Request interrupted")) || results.any(|t| t == "Structured output provided successfully");
            (!over).then(|| before.unwrap_or(0).saturating_sub(count("tool_result")))
        }
        _ => before,
    }
}

fn codex_events(row: &Value, pass: &mut Pass) -> Vec<Event> {
    let (mut out, p) = (Vec::new(), &row["payload"]);
    match row["type"].as_str() {
        Some(kind @ ("session_meta" | "turn_context")) => {
            if pass.src.cwd.is_empty() {
                pass.src.cwd = p["cwd"].as_str().unwrap_or_default().to_string();
            }
            if kind == "turn_context" {
                pass.last.rights = Some(Rights::of_codex(p));
            }
        }
        Some("event_msg" | "response_item") if thought(Agent::Codex, row).is_some() => {
            pass.key = thought_id(row).map(String::from);
            out.extend(thought(Agent::Codex, row).map(|(text, ms)| Event::Thought(text, ms)));
        }
        Some("event_msg") => {
            let at = row["timestamp"].as_str().unwrap_or_default();
            // shortcut: a thread imported from Claude Code shows no turns, because the copied ones carry the time of the import.
            let ended = pass.imported.is_none().then(|| Event::Ended(p["duration_ms"].as_i64()));
            match p["type"].as_str() {
                Some("task_started" | "turn_started") => (pass.turn, pass.last.started) = (p["started_at"].as_i64(), at.into()),
                Some("task_complete" | "turn_complete") => {
                    pass.last.ended = at.into();
                    out.extend(ended);
                    if p["error"].is_null() { pass.last.answers(at) } else { codex_failed(pass, at, &p["error"]) }
                }
                Some("turn_aborted") => {
                    pass.last.ended = at.into();
                    out.extend(ended);
                    match p["reason"].as_str() {
                        Some("interrupted") => pass.last.stops(at, Why::Stopped, None),
                        Some("budget_limited") => codex_failed(pass, at, &p["error"]),
                        _ => {} // Another turn took its place.
                    }
                }
                Some("token_count") if p["rate_limits"].is_object() => {
                    let limits = ["primary", "secondary"].map(|name| &p["rate_limits"][name]);
                    let full = limits.iter().filter(|limit| limit["used_percent"].as_f64().is_some_and(|used| used >= 100.));
                    pass.last.full = full.filter_map(|limit| limit["resets_at"].as_i64()).max();
                }
                _ => {}
            }
        }
        Some("response_item") => match p["type"].as_str() {
            Some("message") => {
                let who = match p["role"].as_str() {
                    Some("user") => "user",
                    Some("assistant") => "assistant",
                    _ => return out,
                };
                // The original of an imported message is read from Claude Code's own transcript.
                if pass.imported != Some(true) || !p["id"].is_null() {
                    out.extend(texts(&p["content"]).filter_map(|text| said(who, text, false)));
                    if who == "user" {
                        with_pictures(&mut out, Agent::Codex, row);
                    }
                }
            }
            Some("custom_tool_call" | "function_call") => {
                out.push(Event::Worked);
                let input = p["input"].as_str().or(p["arguments"].as_str()).unwrap_or_default();
                out.extend(patched(&unescape_patch(input)).map(Event::Edited));
                out.extend(calls(row).map(|(id, _)| Event::Called(id.to_string())));
            }
            Some("custom_tool_call_output" | "function_call_output") => out.extend(returned(&p["call_id"], &p["output"])),
            _ => {}
        },
        _ => {}
    }
    out
}

/// How the last turn went, from the part of a transcript that was read when nobody kept it.
fn codex_turns(path: &Path, end: u64) -> Res<Turn> {
    static TURNS: LazyLock<bytes::Regex> =
        LazyLock::new(|| bytes::Regex::new(r#""(?:turn_context|(?:task|turn)_(?:started|complete)|turn_aborted|token_count)""#).unwrap());
    let (mut pass, mut line, mut rows) = (Pass::new(Source::default(), None), Vec::new(), open(path, 0)?.take(end));
    while rows.read_until(b'\n', &mut line)? > 0 {
        if TURNS.is_match(&line) {
            codex_events(&serde_json::from_slice(&line).unwrap_or_default(), &mut pass);
        }
        line.clear();
    }
    Ok(pass.last)
}

/// A turn of Codex ended with an error. The limit that is used up was named before that.
fn codex_failed(pass: &mut Pass, at: &str, error: &Value) {
    let credit = error["codex_error_info"].as_str().is_some_and(|kind| kind == "usage_limit_exceeded" || kind.ends_with("_spend_limit_exceeded"));
    let until = pass.last.full.filter(|_| credit);
    pass.last.stops(at, if credit { Why::Credit } else { Why::Error }, until);
}

/// Copilot's log, from the terminal and from VS Code alike: `{"type", "timestamp", "data"}` rows.
fn copilot_events(row: &Value, pass: &mut Pass) -> Vec<Event> {
    let (mut out, d) = (Vec::new(), &row["data"]);
    let at = row["timestamp"].as_str().unwrap_or_default();
    let helper = row["agentId"].is_string(); // Its edits and commits belong to the session, its words do not.
    match row["type"].as_str() {
        Some("session.start" | "session.context_changed") if pass.src.cwd.is_empty() => {
            pass.src.cwd = d["context"]["cwd"].as_str().or(d["cwd"].as_str()).unwrap_or_default().to_string();
        }
        // A `source` names the agent or automation that wrote it; a person's message has none, or `user`.
        Some("user.message") if !helper => {
            let typed = matches!(d["source"].as_str(), None | Some("user")) && d["agentAuthored"] != true && d["isAutopilotContinuation"] != true;
            if typed {
                out.extend(d["content"].as_str().and_then(|text| said("user", text, true)));
                with_pictures(&mut out, Agent::Copilot, row);
            }
        }
        Some("session.error") if !helper => {
            let kind = (d["errorType"].as_str(), d["errorCode"].as_str());
            let credit = matches!(kind, (Some("quota"), _) | (Some("rate_limit"), Some("user_weekly_rate_limited")));
            pass.last.stops(at, if credit { Why::Credit } else { Why::Error }, None);
        }
        Some("abort") if !helper => {
            out.push(Event::Ended(None));
            match d["reason"].as_str() {
                Some("user_initiated" | "remote_command" | "user_abort") => pass.last.stops(at, Why::Stopped, None),
                _ => pass.last.stops(at, Why::Error, None),
            }
        }
        Some("assistant.message") if !helper => {
            pass.last.answers(at);
            out.extend(d["content"].as_str().and_then(|text| said("assistant", text, false)));
            out.extend(thought(Agent::Copilot, row).map(|(text, ms)| Event::Thought(text, ms)));
            // An answer that asks for no tool is the last one of its turn.
            if d["toolRequests"].as_array().is_none_or(Vec::is_empty) {
                out.push(Event::Ended(None));
            }
        }
        Some("tool.execution_start") => {
            out.extend(calls(row).map(|(id, _)| Event::Called(id.to_string())));
            out.extend((!helper).then_some(Event::Worked));
        }
        Some("tool.execution_complete") => {
            out.extend(d["fileEdits"].as_array().into_iter().flatten().filter_map(|e| Some(Event::Edited(e["path"].as_str()?.to_string()))));
            if !pass.src.calls.is_empty() {
                out.extend(returned(&d["toolCallId"], &d["result"]["content"]));
            }
        }
        _ => {}
    }
    out
}

/// Antigravity's transcript rows are not documented. Each is one step: a person's words, the agent's, or tool calls.
/// Steps can be written again or out of order, so `step_index` is the key.
// shortcut: the names of the model's rows were never checked on a real file, so anything unknown is left out.
fn antigravity_events(row: &Value, pass: &mut Pass) -> Vec<Event> {
    let mut out = Vec::new();
    pass.key = row["step_index"].as_i64().map(|n| format!("s{n}"));
    let text = row["content"].as_str().unwrap_or_default();
    if row["source"] == "USER_EXPLICIT" {
        out.extend(said("user", text, true));
    } else if row["type"] == "PLANNER_RESPONSE" {
        out.extend(said("assistant", text, false)); // Other rows hold what a tool printed.
        out.extend(thought(Agent::Antigravity, row).map(|(text, ms)| Event::Thought(text, ms)));
    }
    for call in row["tool_calls"].as_array().into_iter().flatten() {
        out.push(Event::Worked);
        let args = ["args", "parameters", "input"].iter().map(|k| &call[*k]).find(|a| a.is_object()).unwrap_or(&Value::Null);
        if let Some(path) = args["Path"].as_str().filter(|_| matches!(call["name"].as_str(), Some("edit_file" | "write_file"))) {
            out.push(Event::Edited(path.to_string()));
        }
        if let Some(command) = args["CommandLine"].as_str() {
            let cwd = args["Cwd"].as_str().or(row["cwd"].as_str()).unwrap_or_default();
            let output = texts(&call["output"]).chain(texts(&call["result"])).collect::<Vec<_>>().join("\n");
            if pass.src.cwd.is_empty() {
                pass.src.cwd = cwd.to_string(); // No row names the session's folder.
            }
            out.push(Event::Ran(command.to_string(), cwd.to_string(), output));
        }
    }
    out
}

/// Inside JSON or a script, a patch has its line ends and backslashes escaped, sometimes more than once.
pub(crate) fn unescape_patch(input: &str) -> String {
    const START: &str = "*** Begin Patch";
    let mut text = input.to_string();
    for _ in 0..3 {
        if !text.contains(START) || text.lines().any(|line| line.trim_end().ends_with(START)) {
            break;
        }
        text = text.replace("\\\\", "\0").replace("\\r", "").replace("\\n", "\n").replace('\0', "\\");
    }
    text
}

pub(crate) fn returned(id: &Value, output: &Value) -> Option<Event> {
    Some(Event::Returned(id.as_str()?.to_string(), texts(output).collect::<Vec<_>>().join("\n")))
}

/// Whether Codex imported this thread from Claude Code and, if so, whether the original still exists.
fn imported(path: &Path, thread: &str) -> Option<bool> {
    let list = path.ancestors().nth(5)?.join("external_agent_session_imports.json");
    let list: Value = serde_json::from_str(&std::fs::read_to_string(list).ok()?).ok()?;
    let record = list["records"].as_array()?.iter().find(|r| r["imported_thread_id"] == thread)?;
    Some(record["source_path"].as_str().is_some_and(|p| Path::new(p).exists()))
}

/// Without what Claude Code writes around a follow-up of a teammate, which comes as the message of a mod.
fn unframed(text: &str) -> &str {
    let Some(text) = text.strip_prefix("The agentmind plugin sent a message:\n") else { return text };
    text.rsplit_once("\n\nThis is how Claude Code surfaces ").map_or(text, |(text, _)| text)
}

/// Notes the pictures of a person's row at its first text. Without one they are a message too.
fn with_pictures(out: &mut Vec<Event>, agent: Agent, row: &Value) {
    let count = pictures::count(agent, row);
    match out.first_mut() {
        _ if count == 0 => {}
        Some(Event::Said(_, text)) => *text = pictures::signed(count, text),
        _ => out.push(Event::Said("user", pictures::signed(count, ""))),
    }
}

/// Drops text the tools put into the conversation. `typed` is true when the row says a person wrote it.
pub(crate) fn said(who: &'static str, text: &str, typed: bool) -> Option<Event> {
    const TOOLS: [&str; 13] = [
        "system-reminder", "task-notification", "browser_instruction", "ide_opened_file", "ide_selection", "command-name",
        "command-message", "command-args", "local-command-stdout", "local-command-stderr", "bash-input", "bash-stdout", "bash-stderr",
    ];
    let mut text = text.trim();
    while let Some(tag) = TOOLS.iter().find(|t| text.strip_prefix('<').is_some_and(|x| x.strip_prefix(**t).is_some_and(|x| x.starts_with('>')))) {
        text = text.split_once(&format!("</{tag}>"))?.1.trim();
    }
    let injected = who == "user"
        && (text.starts_with("# AGENTS.md instructions") || text.starts_with("[Request interrupted") || (text.starts_with('<') && !typed));
    let copied = text.starts_with("[external_agent_") || text.starts_with("[external unsupported ");
    (!text.is_empty() && !injected && !copied).then(|| Event::Said(who, text.to_string()))
}

/// Host aliases from the person's SSH settings, such as `Host work` with `HostName github.com`.
fn ssh_hosts() -> HashMap<String, String> {
    let file = std::env::home_dir().map(|h| h.join(".ssh/config"));
    parse_ssh_hosts(&file.and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default())
}

fn parse_ssh_hosts(config: &str) -> HashMap<String, String> {
    let (mut hosts, mut names) = (HashMap::new(), Vec::new());
    for line in config.lines() {
        let mut words = line.split(|c: char| c.is_whitespace() || c == '=').filter(|w| !w.is_empty());
        match words.next().unwrap_or_default().to_lowercase().as_str() {
            "host" => names = words.map(str::to_lowercase).collect(),
            "match" => names.clear(),
            "hostname" => {
                let real = words.next().unwrap_or_default().to_lowercase();
                for name in &names {
                    hosts.entry(name.clone()).or_insert_with(|| real.clone());
                }
            }
            _ => {}
        }
    }
    hosts
}

/// `git@github.com:me/app.git` and `https://user:pw@github.com/me/app` both become `github.com/me/app`.
/// None for a folder on this computer, which means nothing to other computers.
fn normalize_remote(url: &str, hosts: &HashMap<String, String>) -> Option<String> {
    let (host, path) = match url.split_once("://") {
        Some((scheme, _)) if scheme.eq_ignore_ascii_case("file") => return None,
        Some((_, rest)) => rest.split_once('/')?,
        None => url.split_once(':').filter(|(host, _)| host.len() > 1 && !host.contains(['/', '\\']))?,
    };
    let host = host.rsplit('@').next()?.to_lowercase();
    let host = host.split_once(':').map_or(host.as_str(), |(host, _)| host);
    let mut host = hosts.get(host).map_or(host, String::as_str);
    for known in ["github.com", "gitlab.com", "bitbucket.org"] {
        // GitHub's `ssh.` and the others' `altssh.` are the same service on another port.
        let alias = host.strip_prefix(known).is_some_and(|rest| rest.starts_with(['-', '_']));
        if alias || host.strip_suffix(known).is_some_and(|rest| ["ssh.", "altssh.", "www."].contains(&rest)) {
            host = known;
        }
    }
    let path = path.trim_matches('/').trim_end_matches(".git").to_lowercase();
    Some(format!("{host}/{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{BELOW, NOT_TYPED, SIGNED};
    use ruzstd::encoding::{CompressionLevel, compress_to_vec};
    use serde_json::json;
    use std::io::Write;

    const A: &str = "11111111-1111-1111-1111-111111111111";

    fn setup(name: &str) -> (PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("agentmind-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        (dir, store)
    }

    fn now(store: &Store) -> String {
        store.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')", [], |r| r.get(0)).unwrap()
    }

    fn write(path: &Path, rows: &[Value]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, rows.iter().map(|r| format!("{r}\n")).collect::<String>()).unwrap();
    }

    fn append(path: &Path, bytes: &[u8]) {
        File::options().append(true).open(path).unwrap().write_all(bytes).unwrap();
    }

    fn column(store: &Store, sql: &str) -> Vec<String> {
        store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    }

    fn messages(store: &Store) -> Vec<String> {
        column(store, "SELECT body FROM node WHERE kind = 'message' ORDER BY id")
    }

    fn user(at: &str, text: &str) -> Value {
        json!({"type":"user","timestamp":at,"cwd":"/none/shop","origin":{"kind":"human"},"message":{"content":text}})
    }

    fn assistant(at: &str, part: Value) -> Value {
        json!({"type":"assistant","timestamp":at,"cwd":"/none/shop","message":{"content":[part]}})
    }

    fn edit(at: &str, file: &str) -> Value {
        assistant(at, json!({"type":"tool_use","id":"e","name":"Edit","input":{"file_path":file}}))
    }

    fn bash(at: &str, id: &str, cwd: &Path, command: &str) -> Value {
        let mut row = assistant(at, json!({"type":"tool_use","id":id,"name":"Bash","input":{"command":command}}));
        row["cwd"] = json!(cwd);
        row
    }

    fn result(at: &str, id: &str, output: &str) -> Value {
        json!({"type":"user","timestamp":at,"message":{"content":[{"type":"tool_result","tool_use_id":id,"content":output}]}})
    }

    fn run_git(dir: &Path, args: &[&str]) {
        std::fs::create_dir_all(dir).unwrap();
        let out = Command::new("git").current_dir(dir).args(["-c", "user.name=t", "-c", "user.email=t@t.test"]).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn claude_session_is_read_incrementally() {
        let (dir, mut store) = setup("claude");
        let at = now(&store);
        let path = dir.join(format!("{A}.jsonl"));
        write(&path, &[
            user(&at, "<system-reminder>x</system-reminder>Add coupon support"),
            json!({"type":"user","isMeta":true,"timestamp":at,"message":{"content":"hidden meta"}}),
            json!({"type":"ai-title","aiTitle":"Coupon support"}),
            assistant(&at, json!({"type":"text","text":"Coupons now work at checkout"})),
            edit(&at, "/none/shop/src/cart.rs"),
            bash(&at, "c1", Path::new("/none/shop"), "git commit -m x"),
            result(&at, "c1", "[main 1a2b3c4] Add coupons\n 1 file changed"),
            result(&at, "c2", "[main 9999999] Printed by something else"),
        ]);
        let half = assistant(&at, json!({"type":"text","text":"Expiry dates too"})).to_string();
        append(&path, &half.as_bytes()[..40]);

        let mut ingester = Ingester::new();
        assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap());
        let recent = store.recent("shop", 24).unwrap();
        for want in ["Coupon support", "local/shop", "1a2b3c4 Add coupons", "src/cart.rs", "Coupons now work"] {
            assert!(recent.contains(want), "missing {want} in {recent}");
        }
        assert!(!recent.contains("9999999"));
        assert!(store.search("hidden", "").unwrap().contains("Nothing found"));
        assert!(store.search("expiry", "").unwrap().contains("Nothing found"));
        assert!(!ingester.file(&mut store, Agent::Claude, &path).unwrap(), "a half-written row is not progress");

        append(&path, format!("{}\n", &half[40..]).as_bytes());
        assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap());
        assert!(store.search("expiry", "shop").unwrap().contains("Expiry dates too"));
        assert!(store.search("expiry", "other-project").unwrap().contains("Nothing found"));
        let log = store.session(&format!("session:{A}"), 50).unwrap();
        assert_eq!(log.matches("assistant:").count(), 2);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn codex_session_is_read() {
        let (dir, mut store) = setup("codex");
        let at = now(&store);
        let path = dir.join("rollout-2026-12-24T01-02-03-22222222-2222-2222-2222-222222222222.jsonl");
        let mut rows = vec![json!({"type":"session_meta","timestamp":at,"payload":{"cwd":"/none/web"}})];
        rows.extend(
            [
                json!({"type":"message","role":"developer","content":[{"text":"system text"}]}),
                json!({"type":"message","role":"user","content":[{"text":"<environment_context>x</environment_context>"}]}),
                json!({"type":"message","role":"user","content":[{"text":"Fix the login bug"}]}),
                json!({"type":"custom_tool_call","call_id":"c","input":"*** Begin Patch\n*** Update File: src/login.rs\n+x"}),
                json!({"type":"custom_tool_call","call_id":"d","input":"git commit -m 'Fix login'"}),
                json!({"type":"custom_tool_call_output","call_id":"d","output":[{"type":"text","text":"[fix/login abcdef1] Fix login"}]}),
            ]
            .map(|payload| json!({"type":"response_item","timestamp":at,"payload":payload})),
        );
        write(&path, &rows);
        assert!(Ingester::new().file(&mut store, Agent::Codex, &path).unwrap());
        let recent = store.recent("", 1).unwrap();
        for want in ["Fix the login bug", "session:22222222-2222-2222-2222-222222222222", "local/web", "src/login.rs", "abcdef1 Fix login"] {
            assert!(recent.contains(want), "missing {want} in {recent}");
        }
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_transcript_says_why_the_next_follow_up_has_to_wait() {
        use crate::turns::{Why::*, paused};
        let (dir, mut store) = setup("turns");
        let mut ingester = Ingester::new();
        let clock = std::cell::Cell::new(0);
        // Each row a second later than the one before.
        let mut read = |agent: Agent, id: &str, path: &Path, row: Value| {
            clock.set(clock.get() + 1);
            let mut row = row;
            row["timestamp"] = json!(format!("2026-12-24T01:{:02}:{:02}.000Z", clock.get() / 60, clock.get() % 60));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            File::options().append(true).create(true).open(path).unwrap().write_all(format!("{row}\n").as_bytes()).unwrap();
            ingester.file(&mut store, agent, path).unwrap();
            paused(&store.conn).unwrap().remove(id).map(|pause| (pause.why, pause.until))
        };

        let claude = dir.join(format!("{A}.jsonl"));
        let mut read_claude = |row| read(Agent::Claude, A, &claude, row);
        let said = |text: &str| assistant("", json!({"type":"text","text":text}));
        let failed = |error: &str, more: Value| {
            let mut row = said("made up");
            (row["isApiErrorMessage"], row["error"], row["quotaLimits"]) = (json!(true), json!(error), more);
            row
        };
        assert_eq!(read_claude(user("", "Fix the cart")), None);
        assert_eq!(read_claude(user("", "[Request interrupted by user]")), Some((Stopped, None)));
        assert_eq!(read_claude(user("", "Go on")), Some((Stopped, None)), "nothing was answered yet");
        assert_eq!(read_claude(said("Done")), None);
        assert_eq!(read_claude(failed("rate_limit", json!({"status":"rejected","resetsAt":4102444800_i64}))), Some((Credit, Some(4102444800))));
        assert_eq!(read_claude(failed("rate_limit", Value::Null)), Some((Error, None)), "only too busy for a moment");
        assert_eq!(read_claude(failed("billing_error", Value::Null)), Some((Credit, None)));
        let mut helper = said("words of a helper");
        helper["isSidechain"] = json!(true);
        assert_eq!(read_claude(helper), Some((Credit, None)));

        let id = "22222222-2222-2222-2222-222222222222";
        let codex = dir.join(format!("rollout-2026-12-24T01-02-03-{id}.jsonl"));
        let mut read_codex = |payload: Value| read(Agent::Codex, id, &codex, json!({"type":"event_msg","payload":payload}));
        let limits = |used: f64| json!({"type":"token_count","rate_limits":{"primary":{"used_percent":used,"resets_at":4102444800_i64},"secondary":{"used_percent":7.0,"resets_at":4102444900_i64}}});
        let ends = |error: &str| json!({"type":"task_complete","error":{"message":"made up","codex_error_info":error}});
        assert_eq!(read_codex(json!({"type":"task_started","started_at":1})), None);
        assert_eq!(read_codex(json!({"type":"turn_aborted","reason":"interrupted"})), Some((Stopped, None)));
        assert_eq!(read_codex(json!({"type":"task_complete"})), None);
        assert_eq!(read_codex(json!({"type":"turn_aborted","reason":"replaced"})), None);
        assert_eq!(read_codex(limits(100.)), None);
        assert_eq!(read_codex(ends("usage_limit_exceeded")), Some((Credit, Some(4102444800))));
        assert_eq!(read_codex(ends("server_overloaded")), Some((Error, None)));
        read_codex(limits(12.));
        assert_eq!(read_codex(ends("api_key_spend_limit_exceeded")), Some((Credit, None)));
        let context = json!({"type":"turn_context","timestamp":"2026-12-24T01:30:00.000Z","payload":{"sandbox_policy":{"type":"workspace-write"}}});
        File::options().append(true).open(&codex).unwrap().write_all(format!("{context}\n").as_bytes()).unwrap();

        let (id, copilot) = ("c1", dir.join("session-state/c1/events.jsonl"));
        let mut read_copilot = |kind: &str, data: Value| read(Agent::Copilot, id, &copilot, json!({"type":kind,"data":data}));
        assert_eq!(read_copilot("abort", json!({"reason":"user_initiated"})), Some((Stopped, None)));
        assert_eq!(read_copilot("assistant.message", json!({"content":"Done"})), None);
        assert_eq!(read_copilot("session.error", json!({"errorType":"quota"})), Some((Credit, None)));
        assert_eq!(read_copilot("session.error", json!({"errorType":"query"})), Some((Error, None)));

        // A graph from before the turns were kept looks for the last one once, and stores no message again.
        let kept = "SELECT session || why || rights || started || ended FROM turn WHERE started <> ''";
        ingester.file(&mut store, Agent::Codex, &codex).unwrap();
        let before = column(&store, kept);
        assert!(before[0].contains("creditwrite2026"), "{before:?}");
        store.conn.execute_batch("DELETE FROM turn WHERE started <> ''").unwrap();
        assert!(Ingester::new().file(&mut store, Agent::Codex, &codex).is_ok() && column(&store, kept) == before);
        let looked = store.conn.total_changes();
        assert!(!Ingester::new().file(&mut store, Agent::Codex, &codex).unwrap() && store.conn.total_changes() == looked);

        // A transcript that is written anew says all of it again.
        std::fs::write(&claude, format!("{}\n", user("2026-12-24T02:00:00.000Z", "Fix the cart"))).unwrap();
        ingester.file(&mut store, Agent::Claude, &claude).unwrap();
        assert!(!paused(&store.conn).unwrap().contains_key(A));
        assert_eq!(column(&store, "SELECT substr(started, 12, 8) || ' ' || substr(ended, 12, 8) FROM turn WHERE started <> ''"), ["01:00:09 01:00:17"]);

        // The last permission mode counts, also one that was chosen and not used yet.
        let mut goes_on_with = |row: Value| {
            File::options().append(true).open(&claude).unwrap().write_all(format!("{row}\n").as_bytes()).unwrap();
            ingester.file(&mut store, Agent::Claude, &claude).unwrap();
            crate::turns::rights(&store.conn).unwrap().get(A).copied()
        };
        let mut asked = user("2026-12-24T02:00:01.000Z", "Go on");
        asked["permissionMode"] = json!("acceptEdits");
        assert_eq!(goes_on_with(asked), Some(Rights::Write));
        assert_eq!(goes_on_with(json!({"type":"permission-mode","permissionMode":"plan"})), Some(Rights::Read));
        assert_eq!(goes_on_with(said("Done")), Some(Rights::Read));
        for judged in ["auto", "default", "dontAsk", "bypassPermissions"] {
            assert_eq!(goes_on_with(json!({"type":"permission-mode","permissionMode":judged})), None, "{judged}");
        }
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn copilot_sessions_keep_apart_what_a_person_typed() {
        let (dir, mut store) = setup("copilot");
        let at = now(&store);
        let path = dir.join("session-state").join(A).join("events.jsonl");
        let row = |kind: &str, data: Value| json!({"type":kind,"timestamp":at,"data":data});
        let mut helper = row("assistant.message", json!({"content":"words of a helper"}));
        helper["agentId"] = json!("h1");
        write(&path, &[
            row("session.start", json!({"sessionId":A,"context":{"cwd":"/none/shop"}})),
            row("user.message", json!({"content":"Add coupon support","transformedContent":"hidden"})),
            row("user.message", json!({"content":"from another agent","source":"agent-7"})),
            row("user.message", json!({"content":"go on","isAutopilotContinuation":true})),
            helper,
            row("assistant.message", json!({"content":"Coupons work now"})),
            row("tool.execution_start", json!({"toolCallId":"c1","toolName":"bash","arguments":{"command":"git commit -m x"}})),
        ]);
        assert_eq!(transcripts(&[(Agent::Copilot, &dir)]), [(Agent::Copilot, path.clone())]);
        let mut ingester = Ingester::new();
        ingester.file(&mut store, Agent::Copilot, &path).unwrap();
        let printed = "[main (root-commit) 1a2b3c4] Add coupons\n<exited with exit code 0>";
        let done = [
            row("tool.execution_complete", json!({"toolCallId":"c0","success":true,"fileEdits":[{"path":"/none/shop/src/cart.rs","kind":"edit"}]})),
            row("tool.execution_complete", json!({"toolCallId":"c1","success":true,"result":{"content":printed}})),
        ];
        append(&path, done.map(|r| format!("{r}\n")).concat().as_bytes());
        ingester.file(&mut store, Agent::Copilot, &path).unwrap();
        assert_eq!(messages(&store), ["Add coupon support", "Coupons work now"]);
        let session = column(&store, "SELECT DISTINCT src FROM edge WHERE rel IN ('committed', 'edited')");
        assert_eq!(session, [format!("session:{A}")]);
        assert_eq!(column(&store, "SELECT label FROM node WHERE kind IN ('commit', 'file') ORDER BY kind"), ["1a2b3c4 Add coupons", "src/cart.rs"]);
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_session_knows_the_model_it_last_used() {
        let (dir, mut store) = setup("models");
        let at = "2026-01-02T03:04:05.000Z";
        let used = |store: &Store| column(store, "SELECT replace(body, char(10), ' ') FROM node WHERE kind = 'session'").remove(0);
        let mut ingester = Ingester::new();
        let answer = |model: &str, effort: Option<&str>| {
            let mut row = assistant(at, json!({"type":"text","text":"Done."}));
            (row["message"]["model"], row["effort"]) = (json!(model), json!(effort));
            row
        };
        let claude = dir.join(format!("projects/shop/{A}.jsonl"));
        write(&claude, &[user(at, "Fix it"), answer("claude-opus-5-5", Some("high"))]);
        assert!(ingester.file(&mut store, Agent::Claude, &claude).unwrap());
        assert_eq!(used(&store), "claude-opus-5-5 high");
        // Claude Code's own words name no model, and a helper's model is not that of the session.
        let mut helper = answer("claude-haiku-5-5", None);
        helper["isSidechain"] = json!(true);
        append(&claude, format!("{}\n{helper}\n", answer("<synthetic>", None)).as_bytes());
        ingester.file(&mut store, Agent::Claude, &claude).unwrap();
        assert_eq!(used(&store), "claude-opus-5-5 high");
        append(&claude, format!("{}\n", answer("claude-sonnet-5-5", None)).as_bytes());
        ingester.file(&mut store, Agent::Claude, &claude).unwrap();
        assert_eq!(used(&store), "claude-sonnet-5-5");

        // A graph from before it knew models looks for them once, and stores nothing else again.
        store.conn.execute_batch("UPDATE node SET body = ''; ALTER TABLE source DROP COLUMN used;").unwrap();
        drop(store);
        let mut store = Store::open(&dir.join("t.db")).unwrap();
        // Only now: a graph that opens with an empty list of changes shares everything for the first time.
        store.conn.execute_batch("DELETE FROM change").unwrap();
        assert!(Ingester::new().file(&mut store, Agent::Claude, &claude).unwrap());
        assert_eq!(used(&store), "claude-sonnet-5-5");
        assert_eq!(column(&store, "SELECT id FROM change"), [format!("session:{A}")], "only this goes to teammates");
        assert!(!Ingester::new().file(&mut store, Agent::Claude, &claude).unwrap());
        drop(store);

        let (_, mut store) = setup("models");
        let codex = dir.join(format!("sessions/2026/01/02/rollout-2026-01-02T03-04-05-{A}.jsonl"));
        let turn = |model: &str, effort: Option<&str>| json!({"type":"turn_context","timestamp":at,"payload":{"cwd":"/none/shop","model":model,"effort":effort}});
        let said = json!({"type":"response_item","timestamp":at,"payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Fix it"}]}});
        write(&codex, &[turn("gpt-6-sol", Some("low")), said]);
        ingester.file(&mut store, Agent::Codex, &codex).unwrap();
        assert_eq!(used(&store), "gpt-6-sol low");
        append(&codex, format!("{}\n", turn("gpt-6.3-astra", None)).as_bytes());
        ingester.file(&mut store, Agent::Codex, &codex).unwrap();
        assert_eq!(used(&store), "gpt-6.3-astra", "also before anything is said in the new turn");
        drop(store);

        let (_, mut store) = setup("models");
        let copilot = dir.join(format!("session-state/{A}/events.jsonl"));
        let row = |kind: &str, data: Value| json!({"type":kind,"timestamp":at,"data":data});
        write(
            &copilot,
            &[
                row("session.start", json!({"context":{"cwd":"/none/shop"},"selectedModel":"auto","reasoningEffort":"medium"})),
                row("user.message", json!({"content":"Fix it"})),
                row("assistant.message", json!({"content":"Done.","model":"gpt-6-sol"})),
            ],
        );
        ingester.file(&mut store, Agent::Copilot, &copilot).unwrap();
        assert_eq!(used(&store), "gpt-6-sol medium");
        append(&copilot, format!("{}\n", row("session.model_change", json!({"newModel":"claude-opus-5-5"}))).as_bytes());
        ingester.file(&mut store, Agent::Copilot, &copilot).unwrap();
        assert_eq!(used(&store), "claude-opus-5-5");
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn antigravity_steps_can_repeat_and_the_uncut_log_is_preferred() {
        let (dir, mut store) = setup("antigravity");
        let logs = dir.join("antigravity-cli").join("brain").join(A).join(".system_generated").join("logs");
        let (short, full) = (logs.join("transcript.jsonl"), logs.join("transcript_full.jsonl"));
        let step = |n: u8, source: &str, kind: &str, content: &str| {
            json!({"step_index":n,"source":source,"type":kind,"created_at":now(&store),"content":content})
        };
        let mut works = step(1, "MODEL", "PLANNER_RESPONSE", "Working on it");
        works["tool_calls"] = json!([
            {"name":"run_command","args":{"CommandLine":"git commit -m x","Cwd":"/none/shop"},"output":"[main 1a2b3c4] Add coupons"},
            {"name":"write_file","args":{"Path":"/none/shop/src/cart.rs"}},
        ]);
        let rows = [
            step(0, "USER_EXPLICIT", "USER_INPUT", "Add coupon support"),
            works,
            step(2, "MODEL", "VIEW_FILE", "text of a file"),
            step(3, "SYSTEM", "NOTE", "text of the program"),
            step(1, "MODEL", "PLANNER_RESPONSE", "Coupons work now"),
        ];
        write(&short, &rows[..1]);
        assert_eq!(transcripts(&[(Agent::Antigravity, &dir)]), [(Agent::Antigravity, short)]);
        write(&full, &rows[..1]);
        assert_eq!(transcripts(&[(Agent::Antigravity, &dir)]), [(Agent::Antigravity, full.clone())]);
        let mut ingester = Ingester::new();
        let projects = |store: &Store| column(store, "SELECT p.label FROM edge e JOIN node p ON p.id = e.dst WHERE e.rel = 'in'");
        ingester.file(&mut store, Agent::Antigravity, &full).unwrap();
        assert_eq!(projects(&store), ["local/unknown"]);
        append(&full, rows[1..].iter().map(|r| format!("{r}\n")).collect::<String>().as_bytes());
        ingester.file(&mut store, Agent::Antigravity, &full).unwrap();
        assert_eq!(projects(&store), ["local/shop"]);
        assert_eq!(messages(&store), ["Add coupon support", "Coupons work now"]);
        assert_eq!(column(&store, "SELECT label FROM node WHERE kind IN ('commit', 'file') ORDER BY kind"), ["1a2b3c4 Add coupons", "src/cart.rs"]);
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_patch_names_its_files_however_it_is_escaped() {
        let raw = "*** Begin Patch\n*** Update File: src\\new.rs\n+x\n*** Add File: b c.rs\n+y\n*** End Patch";
        let once = json!({"input": raw}).to_string();
        let twice = json!({"code": once}).to_string();
        for input in [raw, &raw.replace('\n', "\r\n"), &once, &twice, "a('*** Begin Patch' + '\\n*** Update File: src/new.rs\\n+x')"] {
            let row = json!({"type":"response_item","payload":{"type":"function_call","call_id":"c","arguments":input}});
            let mut pass = Pass { session: "s".into(), ..Pass::new(Source::default(), None) };
            let files = codex_events(&row, &mut pass).into_iter().filter_map(|e| if let Event::Edited(file) = e { Some(file.replace('\\', "/")) } else { None });
            assert_eq!(files.collect::<Vec<_>>(), ["src/new.rs", "b c.rs"][..if input.starts_with('a') { 1 } else { 2 }], "{input}");
        }
    }

    #[test]
    fn a_transcript_goes_on_after_codex_compresses_and_unpacks_it() {
        let (dir, mut store) = setup("compressed");
        let day = ["sessions", "2026", "12", "24"].iter().fold(dir.clone(), |folder, part| folder.join(part));
        let plain = day.join("rollout-2026-12-24T01-02-03-22222222-2222-2222-2222-222222222222.jsonl");
        let zst = plain.with_extension("jsonl.zst");
        let at = now(&store);
        let row = |payload: Value| format!("{}\n", json!({"type":"response_item","timestamp":at,"payload":payload}));
        let say = |text: &str| row(json!({"type":"message","role":"user","content":[{"text":text}]}));
        let pack = |text: &str| compress_to_vec(text.as_bytes(), CompressionLevel::Fastest);
        let mut ingester = Ingester::new();
        let mut scan = |store: &mut Store| {
            let found = transcripts(&[(Agent::Codex, &dir)]);
            assert_eq!(found.len(), 1);
            ingester.file(store, found[0].0, &found[0].1)
        };
        let commit = row(json!({"type":"custom_tool_call","call_id":"d","input":"git commit -m 'Fix login'"}));
        let mut text = say("one") + &say(&"long ".repeat(500_000)) + &commit;
        write(&plain, &[]);
        std::fs::write(&plain, &text).unwrap();
        assert!(scan(&mut store).unwrap());
        let before = messages(&store);

        std::fs::write(&zst, pack("not this one")).unwrap();
        assert!(!scan(&mut store).unwrap(), "the plain file comes first");
        std::fs::write(&zst, pack(&text)).unwrap();
        std::fs::remove_file(&plain).unwrap();
        assert!(!scan(&mut store).unwrap(), "nothing new");
        assert_eq!(messages(&store), before);

        // More was said before the file was compressed than was read.
        text += &row(json!({"type":"custom_tool_call_output","call_id":"d","output":"[main abcdef1] Fix login"}));
        text += &say("two");
        std::fs::write(&zst, pack(&text)).unwrap();
        assert!(scan(&mut store).unwrap());
        assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'commit'"), ["abcdef1 Fix login"]);

        std::fs::write(&plain, text + &say("three")).unwrap();
        std::fs::remove_file(&zst).unwrap();
        assert!(scan(&mut store).unwrap());
        let mut said = messages(&store);
        said.retain(|m| !before.contains(m));
        assert_eq!(said, ["two", "three"]);
        assert_eq!(messages(&store).len(), 4);
        assert_eq!(column(&store, "SELECT id FROM node WHERE kind = 'session'").len(), 1);
        assert_eq!(column(&store, "SELECT path FROM source"), [plain.to_string_lossy()]);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_compressed_transcript_is_an_error_until_it_changes() {
        let (dir, mut store) = setup("damaged");
        let zst = dir.join("rollout-2026-12-24T01-02-03-22222222-2222-2222-2222-222222222222.jsonl.zst");
        let row = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"hello"}]}});
        let good = compress_to_vec(format!("{row}\n").as_bytes(), CompressionLevel::Fastest);
        let mut ingester = Ingester::new();
        for bad in [&good[..good.len() - 9], b"no zstd", &[&good[..], b"more"].concat()] {
            std::fs::write(&zst, bad).unwrap();
            assert!(ingester.file(&mut store, Agent::Codex, &zst).is_err());
            assert!(messages(&store).is_empty());
        }
        std::fs::write(&zst, &good).unwrap();
        assert!(ingester.file(&mut store, Agent::Codex, &zst).unwrap());
        assert_eq!(messages(&store), ["hello"]);

        let read = |left| {
            let frame = StreamingDecoder::new(&good[..]).unwrap();
            Unpacked { frame, left }.read_to_end(&mut Vec::new())
        };
        let size = read(UNPACKED).unwrap() as u64;
        assert!(read(size).is_ok() && read(size - 1).is_err());
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn threads_codex_imported_are_not_read_twice() {
        let (dir, mut store) = setup("imports");
        let thread = |n: u8| format!("{n}2222222-2222-2222-2222-222222222222");
        std::fs::write(dir.join("original.jsonl"), "").unwrap();
        let record = |n, file: &str| json!({"imported_thread_id": thread(n), "source_path": dir.join(file)});
        let list = json!({"records": [record(1, "original.jsonl"), record(2, "deleted.jsonl")]});
        std::fs::write(dir.join("external_agent_session_imports.json"), list.to_string()).unwrap();
        let imported_at = "2026-12-24T00:00:00.000Z";
        let message = |id: Value, text: &str| {
            json!({"type":"response_item","timestamp":imported_at,"payload":{"type":"message","role":"user","id":id,"content":[{"text":text}]}})
        };
        for n in [1, 2] {
            let path = dir.join(format!("sessions/2026/12/24/rollout-2026-12-24T00-00-00-{}.jsonl", thread(n)));
            write(&path, &[
                json!({"type":"event_msg","timestamp":imported_at,"payload":{"type":"task_started","started_at":1767225600}}),
                message(Value::Null, &format!("copied {n}")),
                message(Value::Null, "[external_agent_tool_call: Bash]"),
                message(json!("m1"), &format!("continued {n}")),
            ]);
            Ingester::new().file(&mut store, Agent::Codex, &path).unwrap();
        }
        assert_eq!(messages(&store), ["continued 1", "copied 2", "continued 2"]);
        assert_eq!(column(&store, "SELECT at FROM node WHERE body = 'copied 2'"), ["2026-01-01T00:00:00.000Z"]);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_what_a_person_typed_is_theirs() {
        let (dir, mut store) = setup("typed");
        let at = now(&store);
        let path = dir.join(format!("{A}.jsonl"));
        let queued = |kind: &str, text: &str| {
            json!({"type":"attachment","timestamp":at,"attachment":{"type":"queued_command","commandMode":"prompt","origin":{"kind":kind},"prompt":[{"type":"text","text":text}]}})
        };
        let bare = |text: &str| json!({"type":"user","timestamp":at,"message":{"content":text}});
        let mut summary = bare("This session is being continued");
        summary["isCompactSummary"] = json!(true);
        write(&path, &[
            user(&at, "<pasted_content id=\"1\">log</pasted_content> what is this?"),
            user(&at, "<ide_opened_file>x</ide_opened_file>"),
            queued("human", "also this"),
            queued("peer", "from another agent"),
            summary,
            bare("[Request interrupted by user]"),
            bare("<command-name>/clear</command-name>"),
            bare("typed in an older version"),
        ]);
        Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
        let mut typed = messages(&store);
        typed.sort();
        assert_eq!(typed, ["<pasted_content id=\"1\">log</pasted_content> what is this?", "also this", "typed in an older version"]);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn follow_ups_through_the_mod_are_theirs() {
        let (dir, mut store) = setup("mod");
        let at = now(&store);
        let path = dir.join(format!("{A}.jsonl"));
        let framed = |text: &str| format!("The agentmind plugin sent a message:\n{text}\n\nThis is how Claude Code surfaces a prompt a plugin submits.");
        let row = |origin: Value, text: &str| json!({"type":"user","timestamp":at,"origin":origin,"message":{"content":text}});
        let queued = |origin: Value, text: &str| {
            json!({"type":"attachment","timestamp":at,"attachment":{"type":"queued_command","commandMode":"prompt","origin":origin,"prompt":text}})
        };
        let ours = || json!({"kind":"plugin","name":"agentmind"});
        write(&path, &[
            row(json!({"kind":"plugin","name":"agentmind","asUser":true}), "a my own"),
            row(ours(), &framed("b of Ben\n\nin two parts")),
            queued(ours(), &framed("c of Ben, while it works")),
            row(json!({"kind":"plugin","name":"other"}), "d of another mod"),
        ]);
        Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
        let mut typed = messages(&store);
        typed.sort();
        assert_eq!(typed, ["a my own", "b of Ben\n\nin two parts", "c of Ben, while it works"]);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_teammates_task_is_named_by_its_own_words() {
        let (dir, mut store) = setup("teammate");
        let at = now(&store);
        let mut ingester = Ingester::new();
        let mut title = |agent: Agent, texts: &[&str]| {
            let (path, row): (_, &dyn Fn(&str) -> Value) = match agent {
                Agent::Codex => (dir.join(format!("rollout-2026-12-24T01-02-03-{A}.jsonl")), &|text| {
                    json!({"type":"response_item","timestamp":at,"payload":{"type":"message","role":"user","content":[{"text":text}]}})
                }),
                Agent::Copilot => (dir.join(A).join("events.jsonl"), &|text| json!({"type":"user.message","timestamp":at,"data":{"content":text}})),
                Agent::Antigravity => (dir.join(A).join("x/logs/transcript.jsonl"), &|text| {
                    json!({"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":at,"content":text})
                }),
                Agent::Kiro => (dir.join("sess_a").join("messages.jsonl"), &|text| json!({"timestamp":at,"payload":{"type":"user","content":text}})),
                _ => (dir.join(format!("{A}.jsonl")), &|text| user(&at, text)),
            };
            store.conn.execute_batch("DELETE FROM source; DELETE FROM node; DELETE FROM edge;").unwrap();
            write(&path, &texts.iter().map(|text| row(text)).collect::<Vec<_>>());
            ingester.file(&mut store, agent, &path).unwrap();
            assert_eq!(messages(&store), texts.iter().map(|text| clean(text)).collect::<Vec<_>>(), "who sent it stays in the conversation");
            column(&store, "SELECT label FROM node WHERE kind = 'session'").remove(0)
        };
        let from = |what: &str, words: &str| format!("{what} from Ana{SIGNED}{words}");
        let new = |what: &str, words: &str| format!("{NOT_TYPED}{what} from \"Ana (8ef6 0283 990a 053e){BELOW}{words}");
        for form in [&from as &dyn Fn(&str, &str) -> String, &new] {
            let (task, more) = (form("Task", "\nAdd a picture\nand a caption"), form("Follow-up", "Make it wider"));
            for agent in [Agent::Claude, Agent::Codex, Agent::Copilot, Agent::Antigravity, Agent::Kiro] {
                assert_eq!(title(agent, &[&task, &more]), "Add a picture");
                assert_eq!(title(agent, &[&more, "Check the page"]), "Check the page");
            }
            assert_eq!(title(Agent::Claude, &[&more]), "Untitled session");
        }
        assert_eq!(title(Agent::Claude, &[&from("Task", "password=zebrafish1 is wrong")]), "password=[secret removed: password] is wrong");
        // Typed by a person: only the beginning of the text counts, on one line, and with words after it.
        for typed in [from("My task", "x"), from("Task from a list\nTask", "x"), from("Task", "").trim().into(), "Task from Ana".into(), new("Task", "").trim().into(), new("My task", "x")] {
            assert_eq!(title(Agent::Claude, &[&typed]), clip(typed.lines().next().unwrap(), 80));
        }
        assert_eq!(title(Agent::Claude, &[&from("Task", &from("Task", "x"))]), from("Task", "").trim());
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn quiet_commits_are_found_and_those_of_others_are_not() {
        let (dir, mut store) = setup("commits");
        let repo = dir.join("repo");
        run_git(&repo, &["init", "-q"]);
        let path = dir.join(format!("{A}.jsonl"));
        write(&path, &[bash(&now(&store), "c1", &repo, "cargo test && git commit -qam \"Add the \\\"big\\\" coupon\"")]);
        let mut ingester = Ingester::new();
        ingester.file(&mut store, Agent::Claude, &path).unwrap();
        run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "Add the \"big\" coupon"]);
        run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "Work of another agent"]);
        append(&path, format!("{}\n", result(&now(&store), "c1", "abc Work of another agent")).as_bytes());
        ingester.file(&mut store, Agent::Claude, &path).unwrap();
        let commits = |store: &Store| column(store, "SELECT label FROM node WHERE kind = 'commit'");
        assert_eq!(commits(&store).len(), 1, "{:?}", commits(&store));
        assert!(commits(&store)[0].ends_with(" Add the \"big\" coupon"));

        let elsewhere = bash(&now(&store), "c2", &dir, &format!("cd {}; git commit -qm 'Fix the login page'", repo.display()));
        append(&path, format!("{elsewhere}\n").as_bytes());
        run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "Fix the login page"]);
        append(&path, format!("{}\n", result(&now(&store), "c2", "")).as_bytes());
        ingester.file(&mut store, Agent::Claude, &path).unwrap();
        assert_eq!(commits(&store).len(), 2, "{:?}", commits(&store));
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_in_quotes_can_have_a_space() {
        let named = |command| folders(command).collect::<Vec<_>>();
        assert_eq!(named(r#"cd "/work/my shop" && git -C 'my blog' commit; cd shop/ && cd "$HOME"/x"#), ["/work/my shop", "my blog", "shop/", "$HOME"]);
        assert_eq!(named(r#"{"cmd":"cd \"/work/my shop\" && git commit","workdir":"C:\\my work\\shop"}"#), ["/work/my shop", r"C:\\my work\\shop"]);
        assert_eq!(named(r#"echo "a cd" && cd /work/shop && git commit -m "Add it""#), ["/work/shop"]);
        assert_eq!(named(r#"workdir: 'shop', cd C:\work\shop; cd "/work"#), ["shop", r"C:\work\shop", "/work"]);

        let (dir, mut store) = setup("space");
        let (shop, path) = (dir.join("my shop"), dir.join(format!("{A}.jsonl")));
        run_git(&shop, &["init", "-q"]);
        let at = now(&store);
        write(&path, &[bash(&at, "c1", &dir, "cd \"my shop\" && git commit -qm 'Add the first coupon'"), result(&at, "c1", "")]);
        run_git(&shop, &["commit", "-q", "--allow-empty", "-m", "Add the first coupon"]);
        Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
        assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'commit'").len(), 1);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_of_git_bash_is_the_one_that_windows_means() {
        let known = |path| from_git_bash(path).map(|path| tidy(&path));
        assert_eq!(known("/C/Users/me/shop"), Some("c:/Users/me/shop".into()));
        assert_eq!(["/cart/shop", "c/shop", "/", "/é/shop", "../c/shop"].map(known), [None, None, None, None, None]);
        let joined = if cfg!(windows) { "c:/work/shop" } else { "/c/work/shop" };
        assert_eq!(join("c:/work", "/c/work/shop"), joined);
    }

    #[test]
    fn a_folder_can_become_a_repository_and_get_a_remote_while_it_is_read() {
        let (dir, mut store) = setup("becomes");
        let (shop, path) = (dir.join("shop"), dir.join(format!("{A}.jsonl")));
        std::fs::create_dir_all(&shop).unwrap();
        write(&path, &[bash(&now(&store), "c1", &shop, "git init -q && git commit -qm 'Add the first coupon'")]);
        let mut ingester = Ingester::new();
        ingester.file(&mut store, Agent::Claude, &path).unwrap();
        let labels = |store: &Store, kind: &str| column(store, &format!("SELECT label FROM node WHERE kind = '{kind}'"));
        let goes_on = |store: &mut Store, ingester: &mut Ingester| {
            append(&path, format!("{}\n", result(&now(store), "c1", "")).as_bytes());
            append(&path, format!("{}\n", json!({"type":"user","timestamp":now(store),"cwd":&shop,"message":{"content":"Go on"}})).as_bytes());
            ingester.file(store, Agent::Claude, &path).unwrap();
        };
        run_git(&shop, &["init", "-q"]);
        run_git(&shop, &["commit", "-q", "--allow-empty", "-m", "Add the first coupon"]);
        goes_on(&mut store, &mut ingester);
        assert_eq!(labels(&store, "commit").len(), 1);
        run_git(&shop, &["remote", "add", "origin", "https://github.com/me/shop.git"]);
        goes_on(&mut store, &mut ingester);
        assert_eq!(labels(&store, "project"), ["local/shop"], "git is not asked each time");
        ingester.projects.values_mut().for_each(|(_, asked)| *asked = asked.checked_sub(ASK_AGAIN).unwrap());
        goes_on(&mut store, &mut ingester);
        assert_eq!(labels(&store, "project"), ["github.com/me/shop"]);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_commit_is_not_lost_when_git_does_not_answer() {
        let (dir, mut store) = setup("stuck");
        let (at, repo, path) = (now(&store), dir.join("shop"), dir.join(format!("{A}.jsonl")));
        run_git(&repo, &["init", "-q"]);
        write(&path, &[bash(&at, "c1", &repo, "git commit -m x"), result(&at, "c1", "[main 1a2b3c4] Add coupons")]);
        let mut ingester = Ingester::new();
        ingester.stuck.insert(tidy(&repo.to_string_lossy()), Instant::now());
        assert!(ingester.file(&mut store, Agent::Claude, &path).is_err());
        assert!(!store.recent("", 24).unwrap().contains("1a2b3c4"));
        ingester.stuck.clear();
        assert!(ingester.file(&mut store, Agent::Claude, &path).unwrap(), "it is read again");
        assert!(store.recent("", 24).unwrap().contains("1a2b3c4 Add coupons"));
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_does_not_answer_is_stopped() {
        let begun = Instant::now();
        let cut = output(Command::new("sleep").arg("20"), Duration::from_millis(100)).unwrap_err();
        assert!(cut.kind() == io::ErrorKind::TimedOut && begun.elapsed() < Duration::from_secs(5));
        assert_eq!(output(Command::new("echo").arg("hi"), Duration::from_secs(5)).unwrap().stdout, b"hi\n");
    }

    #[test]
    fn subagents_add_edits_to_the_session_that_started_them() {
        let (dir, mut store) = setup("subagents");
        let at = now(&store);
        let main = dir.join(format!("projects/p/{A}.jsonl"));
        let sub = dir.join(format!("projects/p/{A}/subagents/workflows/w/agent-1.jsonl"));
        write(&main, &[user(&at, "Build it")]);
        write(&sub, &[user(&at, "Write the cart"), assistant(&at, json!({"type":"text","text":"Done"})), edit(&at, "/none/shop/cart.rs")]);
        let mut ingester = Ingester::new();
        let mut scan = |store: &mut Store| {
            let found = transcripts(&[(Agent::Claude, &dir)]);
            assert_eq!(found.iter().map(|f| &f.1).collect::<Vec<_>>(), [&main, &sub]);
            for (agent, path) in found {
                ingester.file(store, agent, &path).unwrap();
            }
        };
        let edited = "SELECT s.label || ' ' || n.label FROM edge e JOIN node n ON n.id = e.dst JOIN node s ON s.id = e.src WHERE rel = 'edited' AND s.kind = 'session'";
        scan(&mut store);
        assert_eq!(messages(&store), ["Build it"]);
        assert_eq!(column(&store, edited), ["Build it cart.rs"]);
        write(&main, &[user(&at, "Build it well")]);
        scan(&mut store);
        assert_eq!(column(&store, edited), ["Build it well cart.rs"], "a rewritten session keeps its subagents' edits");
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Every sub-agent: its task, its state and what it was started as, when it started, and which one started it.
    fn agents(store: &Store) -> Vec<String> {
        column(
            store,
            "SELECT n.label || '|' || replace(n.body, char(10), '|') || '|' || substr(e.at, 12, 5) || '|' || coalesce((SELECT p.label FROM edge s
               JOIN node p ON p.id = s.dst WHERE s.src = n.id AND s.rel = 'started_by'), '')
             FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'part_of' WHERE n.kind = 'subagent' ORDER BY n.label",
        )
    }

    fn said_by_agents(store: &Store) -> Vec<String> {
        column(store, "SELECT n.label || ': ' || n.body FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' WHERE n.kind = 'submessage' ORDER BY n.rowid")
    }

    #[test]
    fn subagents_are_kept_with_their_task_state_and_words() {
        let (dir, mut store) = setup("agents");
        let folder = dir.join(format!("projects/p/{A}/subagents"));
        let at = |minute: u8| format!("2026-01-01T10:{minute:02}:00.000Z");
        let (lead, helper) = (folder.join("agent-a11.jsonl"), folder.join("agent-acompact-0123456789abcdef.jsonl"));
        let about = |path: &Path, about: Value| std::fs::write(path.with_extension("meta.json"), about.to_string()).unwrap();
        write(&dir.join(format!("projects/p/{A}.jsonl")), &[user(&at(0), "Build it")]);
        let mut prompt = user(&at(1), "<task>Look at the cart</task>");
        prompt["origin"] = json!({"kind": "coordinator"});
        write(&lead, &[prompt, edit(&at(2), "/none/shop/cart.rs")]);
        about(&lead, json!({"description": "Find\nthe cart, token=quokka77", "agentType": "Explore", "spawnDepth": 1}));
        // Started by the other one, in a workflow that wants an answer in a fixed form.
        let below = folder.join("workflows/w/agent-aname-b22.jsonl");
        let form = json!({"type":"tool_use","id":"s","name":"StructuredOutput","input":{}});
        write(&below, &[user(&at(3), "Check it"), assistant(&at(4), form), result(&at(5), "s", "Structured output provided successfully")]);
        about(&below, json!({"description": "Check", "parentAgentId": "a11", "stoppedByUser": "maybe"}));
        write(&below.with_file_name("journal.jsonl"), &[user(&at(6), "not an agent")]);
        // Nobody started this one, and the last one is from before Claude Code wrote anything beside it.
        write(&helper, &[user(&at(6), "Shorten the session"), edit(&at(6), "/none/shop/notes.md")]);
        write(&folder.join("agent-0a1b2c3d.jsonl"), &[user(&at(7), "Old\nprompt"), assistant(&at(8), json!({"type":"text","text":"Maybe done"}))]);

        let mut ingester = Ingester::new();
        let mut scan = |store: &mut Store| {
            let found = transcripts(&[(Agent::Claude, &dir)]);
            found.into_iter().filter(|(agent, path)| ingester.file(store, *agent, path).unwrap()).count()
        };
        assert_eq!(scan(&mut store), 6);
        assert_eq!(scan(&mut store), 0, "nothing new");
        let task = "Find the cart, token=[secret removed: token]";
        assert_eq!(agents(&store), [&format!("Check|ended||10:03|{task}"), &format!("{task}|1|Explore|10:01|"), "Old|0||10:07|"]);
        assert_eq!(said_by_agents(&store), ["user: Old\nprompt", "assistant: Maybe done", "user: <task>Look at the cart</task>", "user: Check it"]);
        let edits = |store: &Store| column(store, "SELECT src || ' ' || dst FROM edge WHERE rel = 'edited' ORDER BY 1").into_iter().map(|e| e.replace(A, "S").split(':').take(2).collect::<Vec<_>>().join(":")).collect::<Vec<_>>();
        assert_eq!(edits(&store).iter().filter(|e| e.starts_with("session:S ")).count(), 2, "both count for the session");
        assert_eq!(edits(&store).iter().filter(|e| e.starts_with("subagent:S/agent-a11 ")).count(), 1);

        // Nothing about sessions changes.
        assert_eq!((messages(&store).len(), column(&store, "SELECT id FROM node WHERE kind = 'session'").len()), (1, 1));
        assert!(["cart", "Explore"].iter().all(|word| !store.search(word, "").unwrap().contains("Look at")));
        let recent = store.recent("", 1_000_000).unwrap();
        assert!(recent.matches("## ").count() == 1 && !recent.contains("Maybe done"), "{recent}");

        // It goes on, and ends without another row. Only the file beside it says so.
        append(&lead, format!("{}\n", result(&at(9), "e", "ok")).as_bytes());
        assert_eq!(scan(&mut store), 1);
        assert_eq!(agents(&store)[1], format!("{task}|0|Explore|10:01|"));
        about(&lead, json!({"description": "Find the cart", "agentType": "Explore", "finished": true}));
        assert_eq!(scan(&mut store), 1);
        assert_eq!(agents(&store)[1], "Find the cart|ended|Explore|10:01|");
        // Then its lead asks for more.
        about(&lead, json!({"description": "Find the cart", "agentType": "Explore", "revivedAt": 1}));
        append(&lead, format!("{}\n", user(&at(20), "And the tests")).as_bytes());
        assert_eq!(scan(&mut store), 1);
        assert_eq!(agents(&store)[1], "Find the cart|0|Explore|10:01|");

        // A transcript written anew replaces what this agent said and edited, but not what the session edited.
        write(&lead, &[user(&at(1), "Look again")]);
        scan(&mut store);
        assert!(said_by_agents(&store).contains(&"user: Look again".into()) && !said_by_agents(&store).iter().any(|s| s.contains("tests")));
        assert_eq!(edits(&store).len(), 2, "{:?}", edits(&store));
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_subagent_ended_or_waits_for_its_tools() {
        let tool = |id: &str| json!({"type":"tool_use","id":id,"name":"Bash","input":{}});
        let done = |id: &str| result("", id, "ok");
        let mut last = assistant("", json!({"type":"text","text":"All done"}));
        last["message"]["stop_reason"] = json!("end_turn");
        let stopped = json!({"type":"user","message":{"content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}});
        let mut running = Some(0);
        let mut states = Vec::new();
        for row in [user("", "Go"), assistant("", tool("a")), assistant("", tool("b")), done("a"), json!({"type":"progress"}), done("b"), last, user("", "More"), assistant("", tool("c")), stopped] {
            running = claude_running(&row, running);
            states.push(running);
        }
        assert_eq!(states, [Some(0), Some(1), Some(2), Some(1), Some(1), Some(0), None, Some(0), Some(1), None]);
    }

    #[test]
    fn a_graph_from_before_subagents_reads_only_them_again() {
        let (dir, mut store) = setup("before-agents");
        let at = now(&store);
        let sub = dir.join(format!("projects/p/{A}/subagents/agent-a11.jsonl"));
        write(&dir.join(format!("projects/p/{A}.jsonl")), &[user(&at, "Build it")]);
        write(&sub, &[user(&at, "Find the cart"), edit(&at, "/none/shop/cart.rs")]);
        let mut ingester = Ingester::new();
        let mut scan = |store: &mut Store| {
            let found = transcripts(&[(Agent::Claude, &dir)]);
            found.into_iter().map(|(agent, path)| ingester.file(store, agent, &path).unwrap()).collect::<Vec<_>>()
        };
        scan(&mut store);
        // As that version left it.
        store
            .conn
            .execute_batch(
                "DELETE FROM edge WHERE src GLOB 'sub*'; DELETE FROM node WHERE kind GLOB 'sub*'; UPDATE source SET size = size - 1 WHERE path LIKE '%agent-a11%';
                 DELETE FROM meta WHERE key = 'knows_subagents'; INSERT INTO computer(id, cursor) VALUES ('ben', 7);
                 DROP TRIGGER search_ai; DROP TRIGGER search_ad; DROP TRIGGER search_au; DROP TRIGGER change_agents_node_ai;
                 CREATE TRIGGER node_ai AFTER INSERT ON node BEGIN INSERT INTO node_fts(rowid, label, body) VALUES (new.rowid, new.label, new.body); END;",
            )
            .unwrap();
        drop(store);
        let mut store = Store::open(&dir.join("t.db")).unwrap();
        assert_eq!(store.cursor("ben").unwrap(), 0, "teammates are asked for theirs");
        assert_eq!(scan(&mut store), [false, true]);
        assert_eq!(scan(&mut store), [false, false], "only once");
        assert_eq!(agents(&store).len(), 1);
        assert_eq!(said_by_agents(&store), ["user: Find the cart"]);
        let hits = |word: &str| -> i64 { store.conn.query_row("SELECT count(*) FROM node_fts WHERE node_fts MATCH ?1", [word], |r| r.get(0)).unwrap() };
        assert_eq!((hits("build"), hits("find")), (2, 0), "a title and a message, and nothing of the sub-agent");
        assert!(column(&store, "SELECT id FROM change").iter().any(|id| id.starts_with("subagent:")), "teammates get it");
        store.conn.execute("UPDATE meta SET value = '0' WHERE key = 'secret_rules'", []).unwrap();
        drop(store);
        let store = Store::open(&dir.join("t.db")).unwrap();
        let found: i64 = store.conn.query_row("SELECT count(*) FROM node_fts WHERE node_fts MATCH 'find OR build'", [], |r| r.get(0)).unwrap();
        assert_eq!(found, 2, "also after the index was made again");
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_rewritten_transcript_replaces_what_it_said() {
        let (dir, mut store) = setup("rewritten");
        let at = now(&store);
        let path = dir.join(format!("{A}.jsonl"));
        let mut ingester = Ingester::new();
        for texts in [&["one", "two"][..], &["one", "six"], &["zero", "one and more", "three"], &["zero"], &["zero", "appended"]] {
            write(&path, &texts.iter().map(|t| user(&at, t)).collect::<Vec<_>>());
            ingester.file(&mut store, Agent::Claude, &path).unwrap();
            let (mut found, mut want) = (messages(&store), texts.to_vec());
            found.sort();
            want.sort();
            assert_eq!(found, want);
        }
        assert!(store.search("three", "").unwrap().contains("Nothing found"));

        append(&path, b"{\"type\":\"user\",\"timestamp\":\"2026-01-01\",\"message\":{\"content\":\"caf\xff\"}}\n");
        ingester.file(&mut store, Agent::Claude, &path).unwrap();
        assert!(messages(&store).contains(&"caf\u{fffd}".to_string()), "a broken character must not lose the row");
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_edit_keeps_its_own_time() {
        let (dir, mut store) = setup("times");
        let at = now(&store);
        let (old, new) = (dir.join(format!("{A}.jsonl")), dir.join("33333333-3333-3333-3333-333333333333.jsonl"));
        write(&old, &[edit("2026-01-01T00:00:00.000Z", "/none/shop/cart.rs"), user(&at, "Still here")]);
        write(&new, &[edit(&at, "/none/shop/cart.rs")]);
        for path in [&old, &new] {
            Ingester::new().file(&mut store, Agent::Claude, path).unwrap();
        }
        assert_eq!(store.recent("", 24).unwrap().matches("cart.rs").count(), 1);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sessions_move_with_the_name_of_their_project_and_with_nothing_else() {
        let (dir, mut store) = setup("renamed");
        let (shop, other) = (dir.join("shop"), dir.join("other"));
        std::fs::create_dir_all(shop.join("api")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let said = |cwd: &Path, text: &str| json!({"type":"user","timestamp":now(&store),"cwd":cwd,"message":{"content":text}});
        let file = |name: &str, n: u8| dir.join(name).join(format!("{n}{}.jsonl", &A[1..]));
        // The third worked in two folders, and has a transcript for each.
        write(&file("shop", 1), &[said(&shop, "one")]);
        write(&file("shop", 2), &[said(&shop.join("api"), "two")]);
        write(&file("shop", 3), &[said(&shop, "three")]);
        write(&file("other", 3), &[said(&other, "three")]);
        let more = said(&shop, "more");
        let read = |store: &mut Store, ingester: &mut Ingester, path: &Path| ingester.file(store, Agent::Claude, path).unwrap();
        for path in [file("shop", 1), file("shop", 2), file("shop", 3), file("other", 3)] {
            read(&mut store, &mut Ingester::new(), &path);
        }
        append(&file("shop", 3), format!("{more}\n").as_bytes());
        read(&mut store, &mut Ingester::new(), &file("shop", 3));
        let filed = |store: &Store| column(store, "SELECT substr(e.src, 9, 1) || ' ' || p.label FROM edge e JOIN node p ON p.id = e.dst WHERE e.rel = 'in' ORDER BY 1");
        assert_eq!(filed(&store), ["1 local/shop", "2 local/api", "3 local/other", "3 local/shop"]);
        // What an older AgentMind left behind: the first stands under both names.
        let origin = |folder: &Path, url: &str| run_git(folder, &["remote", "add", "origin", url]);
        run_git(&shop, &["init", "-q"]);
        origin(&shop, "https://github.com/me/shop.git");
        let at = now(&store);
        let tx = store.conn.transaction().unwrap();
        put_node(&tx, "project:github.com/me/shop", "project", "github.com/me/shop", "", &at).unwrap();
        put_edge(&tx, &format!("session:1{}", &A[1..]), "in", "project:github.com/me/shop", &at).unwrap();
        tx.commit().unwrap();
        let before = store.changes(0).unwrap().cursor;

        // Stopped in the middle, nothing has changed.
        let tx = store.conn.transaction().unwrap();
        Ingester::new().project(&tx, &shop.to_string_lossy()).unwrap();
        drop(tx);
        assert_eq!(filed(&store).len(), 5);
        Ingester::new().move_quiet(&mut store).unwrap();
        assert_eq!(filed(&store), ["1 github.com/me/shop", "2 github.com/me/shop", "3 github.com/me/shop", "3 local/other"]);
        assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'project' ORDER BY label"), ["github.com/me/shop", "local/other"]);
        // A teammate hears of it as of any other change.
        let sent = store.changes(before).unwrap().rows;
        assert_eq!(sent.iter().filter(|(id, _, links)| id.starts_with("session:") && links.iter().any(|[rel, to, _]| rel == "in" && to == "project:github.com/me/shop")).count(), 3);
        assert!(sent.iter().any(|(id, text, _)| id.starts_with("project:local/") && text.is_none()));

        // Another name later. A second checkout keeps the old one, and so does the session that worked in both.
        run_git(&other, &["init", "-q"]);
        origin(&other, "https://github.com/me/shop.git");
        Ingester::new().move_quiet(&mut store).unwrap();
        run_git(&shop, &["remote", "set-url", "origin", "https://github.com/we/shop.git"]);
        append(&file("shop", 1), format!("{more}\n").as_bytes());
        read(&mut store, &mut Ingester::new(), &file("shop", 1));
        assert_eq!(filed(&store), ["1 github.com/we/shop", "2 github.com/we/shop", "3 github.com/me/shop"]);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn files_have_one_id_on_every_system() {
        assert_eq!(tidy("C:\\Me\\.\\app\\"), "c:/Me/app");
        assert_eq!(join("c:/Me/app", "src\\cart.rs"), "c:/Me/app/src/cart.rs");
        assert_eq!(join("/n/app", "../app-two/./a//b.rs"), "/n/app-two/a/b.rs");

        let (dir, mut store) = setup("ids");
        for folder in ["one/app", "two/app", "two/app-two"] {
            run_git(&dir.join(folder), &["init", "-q"]);
        }
        run_git(&dir.join("one/app"), &["remote", "add", "origin", "git@github.com:me/app.git"]);
        let mut ingester = Ingester::new();
        let tx = store.conn.transaction().unwrap();
        let mut id = |cwd: &str, file: &str| {
            let src = Source { cwd: dir.join(cwd).to_string_lossy().into(), ..Source::default() };
            let mut pass = Pass { session: "s".into(), ..Pass::new(src, None) };
            ingester.edited(&tx, &mut pass, &dir.join(file).to_string_lossy(), "").unwrap();
            tx.query_row("SELECT id FROM node ORDER BY rowid DESC LIMIT 1", [], |r| r.get::<_, String>(0)).unwrap()
        };
        assert_eq!(id("one/app/src", "one/app/src/a.rs"), "file:github.com/me/app:src/a.rs");
        assert_eq!(id("one/app", "one/app/.claude/worktrees/w/src/b.rs"), "file:github.com/me/app:src/b.rs");
        let (local, other) = (id("two/app", "two/app/c.rs"), id("two/app", "two/app-two/d.rs"));
        assert!(local.starts_with("file:local/") && local.ends_with(":c.rs") && other.ends_with(":d.rs"), "{local} {other}");
        assert_ne!(local.split(':').nth(1), other.split(':').nth(1));
        assert_eq!(ingester.project(&tx, "").unwrap().label, "local/unknown", "an empty folder is not our own repository");
        drop(tx);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_session_in_a_worktree_belongs_to_the_repository() {
        let (dir, mut store) = setup("in worktrees");
        let dir = if cfg!(unix) { dir.canonicalize().unwrap() } else { dir };
        let (shop, own, inner) = (dir.join("shop"), dir.join("far/shop"), dir.join("shop/.claude/worktrees/cart"));
        run_git(&shop, &["init", "-q", "-b", "main"]);
        run_git(&shop, &["commit", "-q", "--allow-empty", "-m", "first"]);
        let at = now(&store);
        let said = |folder: &Path| {
            let mut row = user(&at, "Go on");
            row["cwd"] = json!(folder);
            row
        };
        let (moves, starts) = (dir.join(format!("{A}.jsonl")), dir.join("33333333-3333-3333-3333-333333333333.jsonl"));
        write(&moves, &[said(&shop)]);
        let mut ingester = Ingester::new();
        ingester.file(&mut store, Agent::Claude, &moves).unwrap();
        run_git(&shop, &["worktree", "add", "-q", "-b", "cart", ".claude/worktrees/cart"]);
        run_git(&shop, &["worktree", "add", "-q", "-b", "own", "../far/shop"]);
        write(&moves, &[said(&shop), said(&inner.join("src"))]);
        write(&starts, &[said(&own)]);
        let places = |store: &Store| -> Vec<(String, String)> {
            let mut stmt = store.conn.prepare("SELECT cwd, worktree FROM source ORDER BY session").unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap()
        };
        let text = |path: &Path| tidy(&path.to_string_lossy());
        let count = |store: &Store, sql: &str| store.conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        for path in [&moves, &starts] {
            ingester.file(&mut store, Agent::Claude, path).unwrap();
        }
        let found = places(&store);
        assert_eq!((tidy(&found[0].0), tidy(&found[0].1)), (text(&shop), text(&inner)), "it moved, and is resumed where it began");
        assert_eq!((tidy(&found[1].0), found[1].1.as_str()), (text(&own), ""));

        // A graph from before this looks at the end of the transcript once more.
        store.conn.execute("UPDATE source SET worktree = '', used = NULL", []).unwrap();
        ingester = Ingester::new();
        ingester.file(&mut store, Agent::Claude, &moves).unwrap();
        assert_eq!(tidy(&places(&store)[0].1), text(&inner));

        // Removed, and the session is read once more.
        run_git(&shop, &["worktree", "remove", "../far/shop"]);
        for mut ingester in [ingester, Ingester::new()] {
            write(&starts, &[said(&own), said(&own), said(&own)]);
            store.conn.execute("DELETE FROM source WHERE cwd LIKE '%far%'", []).unwrap();
            ingester.file(&mut store, Agent::Claude, &starts).unwrap();
            assert_eq!(count(&store, "SELECT count(DISTINCT dst) FROM edge WHERE rel = 'in'"), 1);
            assert_eq!(count(&store, "SELECT count(*) FROM node WHERE kind = 'project' AND label = 'local/shop'"), 1);
        }
        let main = |folder: &Path| main_of_removed(&store.conn, folder.to_str().unwrap()).unwrap().map(|main| Path::new(&main).canonicalize().unwrap());
        assert_eq!([main(&own.join("src")), main(&dir)], [Some(shop.canonicalize().unwrap()), None]);
        drop(store); // Windows does not delete an open file.
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn remotes_match_across_computers() {
        let hosts = parse_ssh_hosts("Host work other\n  User git\n  HostName github.com\nHost *\n  Port 22\n");
        for url in [
            "git@github.com:Me/App.git",
            "https://user:p@ss@github.com/me/app/",
            "ssh://git@github.com:22/me/app.git",
            "ssh://git@ssh.github.com:443/me/app.git",
            "git@github.com-work:me/app.git",
            "work:me/app",
        ] {
            assert_eq!(normalize_remote(url, &hosts).as_deref(), Some("github.com/me/app"), "{url}");
        }
        for url in ["/srv/app.git", "../app", "file:///srv/app.git", "C:\\repos\\app"] {
            assert_eq!(normalize_remote(url, &hosts), None, "{url}");
        }
    }
}
