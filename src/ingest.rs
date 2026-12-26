//! Reads the transcripts agents already write to disk and turns them into graph nodes.
//! It never contacts an agent, so it costs no credit and interrupts nothing.

mod commits;
mod copilot;
mod files;
mod project;
mod rows;

use commits::{Log, seconds};
pub use commits::output;
pub(crate) use commits::{Run, can_commit};
pub use copilot::helper as copilot_helper;
pub use files::{ANTIGRAVITY, Agent, open, transcripts};
pub(crate) use files::{open_alone, packed, parent_session, plain, session_id};
pub use project::main_of_removed;
pub(crate) use project::Project;
use rows::{antigravity_events, claude_events, codex_events, codex_turns, copilot_events, imported, named, running, wanted};
pub(crate) use rows::{Event, calls, claude_running, last_used, patched, returned, said, texts, unescape_patch};

use crate::cursor;
use crate::kiro;
use crate::live::{self, Doing, LONGEST_TOOL};
use crate::models::Choice;
use crate::pictures;
use crate::rollout;
use crate::secrets::clean;
use crate::steps::{self, end_turn, put_thought, put_worked};
use crate::store::{GOES_ON, Source, Store, clip, index_later, index_now, is_deleted, load_source, put_edge, put_names, put_node, save_source};
use crate::subagents::Subagent;
use crate::team::sent_by;
use crate::turns::Turn;
use crate::usage::Meter;
use rusqlite::{Transaction, TransactionBehavior};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hasher};
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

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
    /// Every name that its rows gave the session.
    names: Vec<String>,
    /// What a rewritten transcript said before and has not repeated yet.
    stale: HashSet<[String; 3]>,
    /// The agent's own key for the row being read, when it has one, so a row written twice is one message.
    key: Option<String>,
    /// It is noted that the agent used a tool since the last message.
    worked: bool,
    /// Where Claude Code was at the last row that says it.
    now_in: Option<String>,
    /// Whose row it is now, in a transcript of Copilot: the id of a sub-agent, or empty for the session.
    whose: String,
    /// The others of the same transcript.
    aside: HashMap<String, copilot::Aside>,
    /// The call that starts the sub-agent of this row, and the first words of each, which Copilot can write twice.
    asked: Value,
    prompts: HashMap<String, String>,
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
        let helper = match agent {
            Agent::Claude => parent_session(path).is_some(),
            Agent::Codex => rollout::is_helper(path),
            _ => false,
        };
        if store.conn.prepare_cached(same)?.query_row((&key, state.0 as i64, state.1, helper, agent != Agent::Codex || helper), |r| r.get(0))? {
            self.seen.insert(path.into(), found);
            return Ok(false);
        }
        let changed = self.read(store, agent, path, &plain, state, found);
        if changed.is_err() {
            self.projects.clear(); // It can hold ids that were rolled back.
        }
        changed
    }

    fn read(&mut self, store: &mut Store, agent: Agent, path: &Path, plain: &Path, state: (u64, i64), found: (u64, i64)) -> Res<bool> {
        let key = plain.to_string_lossy();
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut started = if agent == Agent::Codex { rollout::helper(path)? } else { None };
        if let Some(helper) = &mut started {
            // The file name is what the rest of the graph goes by.
            helper.id = session_id(agent, plain);
            helper.no_session(&tx)?;
        }
        let gone = started.as_ref().is_some_and(|helper| is_deleted(&tx, &helper.id).unwrap_or_default());
        let parent = match agent {
            Agent::Claude => parent_session(path),
            Agent::Codex => started.as_ref().map(|helper| helper.lead.clone()),
            Agent::Kiro => kiro::parent(path),
            Agent::Cursor => cursor::parent(path),
            _ => None,
        };
        if gone || is_deleted(&tx, &parent.clone().unwrap_or_else(|| session_id(agent, plain)))? {
            self.seen.insert(path.into(), found);
            return Ok(false);
        }
        let mut src = load_source(&tx, &key)?;
        // The end of the part already read tells whether that part is still the same.
        let mut tail = std::mem::take(&mut self.tail);
        tail.clear();
        let from = src.offset.saturating_sub(TAIL as u64);
        let mut reader = open(path, from)?;
        reader.by_ref().take(src.offset - from).read_to_end(&mut tail)?;
        let mut subagent = match agent {
            Agent::Claude => parent.as_ref().and_then(|session| Subagent::claude(plain, session)),
            Agent::Kiro | Agent::Cursor => parent.as_ref().map(|session| Subagent::new(session, &session_id(agent, plain), None)),
            _ => started.and_then(Subagent::codex),
        };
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
        let (start, before) = (src.offset, src.cwd.clone());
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
            let mut within = tx.prepare("SELECT src FROM edge WHERE dst = ?1 AND rel = 'part_of'")?;
            let within = within.query_map([&owner], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            for owner in std::iter::once(owner).chain(wrong).chain(within.into_iter().filter(|_| agent == Agent::Copilot)) {
                steps::forget(&tx, &owner)?;
                let stale = tx
                    .prepare("SELECT src, rel, dst FROM edge WHERE (src = ?1 AND rel IN ('in', 'edited', 'committed')) OR (dst = ?1 AND rel = 'said_in')")?
                    .query_map([owner], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]))?
                    .collect::<Result<Vec<[String; 3]>, _>>()?;
                // The first message of a sub-agent of Kiro comes from the transcript of its session.
                pass.stale.extend(stale.into_iter().filter(|[said, ..]| !said.ends_with(&format!(":{}", kiro::PROMPT))));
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
            if agent == Agent::Codex {
                let all = "DELETE FROM source WHERE session IN (SELECT substr(src, instr(src, '/') + 1) FROM edge WHERE dst = ?1 AND rel = 'part_of')";
                tx.execute(all, [&pass.session])?;
            }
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
        if agent == Agent::Claude && pass.src.size == u64::MAX {
            // From a graph that did not know all the names.
            let rows = tail.split(|b| *b == b'\n').filter(|line| wanted(agent, line));
            rows.for_each(|line| named(&serde_json::from_slice(line).unwrap_or_default(), &mut pass));
        }
        if agent == Agent::Kiro {
            // Only the transcript of the session says what one is for.
            if let Some(helper) = &pass.agent {
                pass.src.title = helper.known.clone();
            }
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
        let mut rows: HashMap<u64, Vec<u8>> = HashMap::new(); // The commands of `calls` that this pass read itself.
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
            if agent == Agent::Copilot {
                pass.turns_to(&tx, copilot_helper(&row))?;
                if row["type"] == "subagent.started"
                    && let Some((_, offset)) = pass.src.calls.iter().find(|call| row["data"]["toolCallId"] == *call.0)
                {
                    let asked = match rows.get(offset) {
                        Some(asked) => asked.clone(),
                        None => row_at(path, *offset)?,
                    };
                    pass.asked = serde_json::from_slice(&asked).unwrap_or_default();
                }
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
            if agent == Agent::Kiro && !pass.subagent {
                kiro::starts(&tx, &mut pass, &row)?;
            }
            if let Some(helper) = &mut pass.agent {
                let at = row["timestamp"].as_str().unwrap_or_default();
                helper.running = running(agent, &row, helper.running);
                helper.seen(at);
                let turn = self.turns.entry(helper.id.clone()).or_default();
                live::told(agent, &row, true).into_iter().for_each(|did| turn.take(did, live::seconds(at).unwrap_or_default()));
            }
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
                            None => row_at(path, offset)?,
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
                if !pass.subagent {
                    last_at = last_at.max(at.clone());
                }
            }
        }
        if agent == Agent::Copilot {
            pass.turns_to(&tx, None)?;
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
            if before != pass.src.cwd {
                // It was filed under an unknown project until it told its folder, or under that of the folder it left.
                let left = tx
                    .prepare_cached("DELETE FROM edge WHERE src = ?1 AND rel = 'in' AND dst <> ?2 RETURNING dst")?
                    .query_map([&session, &project_id], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                for project in left {
                    tx.execute("DELETE FROM node WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM edge WHERE dst = ?1)", [project])?;
                }
            }
        }
        if let Some(agent) = &mut pass.agent {
            if let Some(beside) = &pass.beside {
                agent.seen(&beside.changed); // Rows of Cursor have no time.
            }
            agent.save(&tx, &pass.src.title)?;
        }
        for aside in pass.aside.values() {
            aside.agent.iter().try_for_each(|agent| agent.save(&tx, &aside.title))?;
        }
        if !pass.subagent {
            tx.execute("UPDATE node SET body = ?2 WHERE id = ?1 AND body <> ?2", [&pass.session, &used.body()])?;
            if !pass.names.is_empty() && !self.only_notes {
                // The person can rename a session without a word in it.
                tx.execute("UPDATE node SET label = ?2 WHERE id = ?1 AND label <> ?2 AND ?2 <> ''", [&pass.session, &pass.src.title])?;
                put_names(&tx, &pass.session, &pass.names)?;
            }
        }
        pass.src.used = Some(used);
        pass.src.noted |= start == 0;
        if let Some(meter) = meter {
            meter.save(&tx)?;
        }
        if agent == Agent::Codex && !pass.subagent && pass.last.rights.is_none() {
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
        if start == 0 && agent == Agent::Claude && !pass.subagent {
            // Where the transcript lay before the session moved to another folder.
            let others = tx
                .prepare_cached("SELECT path FROM source WHERE session = ?1 AND path <> ?2")?
                .query_map([pass.src.session.as_str(), &*key], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            for gone in others.iter().filter(|path| !Path::new(path).exists()) {
                tx.execute("DELETE FROM source WHERE path = ?1", [gone])?;
            }
        }
        tx.commit()?;
        Ok(changed)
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
        Self { subagent: parent.is_some(), agent: None, session, imported: None, turn: None, last: Turn::default(), names: Vec::new(), stale: HashSet::new(), key: None, worked: false, now_in: None, whose: String::new(), aside: HashMap::new(), asked: Value::Null, prompts: HashMap::new(), beside: None, src }
    }
}

fn row_at(path: &Path, offset: u64) -> std::io::Result<Vec<u8>> {
    let mut row = Vec::new();
    open(path, offset)?.read_until(b'\n', &mut row)?;
    Ok(row)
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

pub(crate) fn said_in(tx: &Transaction, pass: &mut Pass, who: &str, text: &str, at: &str, n: &str) -> rusqlite::Result<()> {
    // A teammate's task is named by its own words, and a follow-up names no session.
    if pass.src.title.is_empty() && who == "user" && sent_by("Follow-up", text).is_none() {
        let text = pictures::noted(text);
        let text = pictures::words(&text);
        let words = sent_by("Task", text).map_or(text, |(_, words)| words.trim_start());
        // Work that goes on in another session keeps its name.
        let first = words.lines().next().unwrap_or_default();
        let first = first.strip_prefix(GOES_ON).map_or(first, |name| name.trim().trim_start_matches('@').trim_matches('"'));
        pass.src.title = clip(&clean(first), 80);
    }
    let (id, kind, whose) = match &pass.agent {
        Some(agent) => (format!("{}:{n}", agent.id.replacen("subagent", "submessage", 1)), "submessage", agent.id.clone()),
        None => (format!("message:{}:{n}", pass.src.session), "message", pass.session.clone()),
    };
    put_node(tx, &id, kind, who, text, at)?;
    pass.link(tx, &id, "said_in", &whose, at)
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

#[cfg(test)]
mod tests;
