//! One pass over a transcript, step by step: what is new in it goes into the graph.

use super::commits::{Run, seconds};
use super::files::{Agent, open, parent_session, session_id};
use super::pass::{Pass, forget, iso, said_in};
use super::rows::{
    Event, antigravity_events, claude_events, codex_events, codex_turns, copilot_events, imported, last_used, named,
    running, wanted,
};
use super::wrap_up::wrap_up;
use super::{Ingester, Res, copilot_helper};
use crate::accounts;
use crate::cline;
use crate::cursor;
use crate::folder;
use crate::grok;
use crate::kiro;
use crate::live;
use crate::models::Choice;
use crate::pictures;
use crate::rollout;
use crate::steps::{self, end_turn, put_model, put_thought, put_worked};
use crate::store::{Source, Store, index_later, index_now, is_deleted, load_source, put_names, save_source};
use crate::subagents::Subagent;
use crate::turns::Turn;
use crate::usage::Meter;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use serde_json::Value;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};
use std::io::{BufRead, Read};
use std::path::Path;

/// One transcript, as it was found on disk.
pub(super) struct Transcript<'a> {
    pub agent: Agent,
    pub path: &'a Path,
    /// The name that the graph knows it by, see `files::plain`.
    pub plain: &'a Path,
    /// Its size and time as the graph notes them.
    pub state: (u64, i64),
    /// The same as `Ingester::seen` notes them.
    pub found: (u64, i64),
}

/// Whom a transcript is about.
struct Whose {
    /// What a sub-agent of Codex says about itself.
    helper: Option<rollout::Helper>,
    /// The session that started a sub-agent.
    parent: Option<String>,
}

/// Where a pass begins.
struct Start {
    reader: Box<dyn BufRead>,
    pass: Pass,
    /// It is read from its beginning, because it is not what was read before.
    rewritten: bool,
    /// The session that an older AgentMind took it for.
    wrong: Option<String>,
}

/// A pass while it goes through the rows.
struct Reading {
    pass: Pass,
    used: Choice,
    meter: Option<Meter>,
    /// When the session last did something, by the rows of this pass.
    last_at: String,
    /// The commands of `calls` that this pass read itself, by their place.
    commands: HashMap<u64, Vec<u8>>,
}

/// One row, and its place in the transcript.
struct Row<'a> {
    start: u64,
    line: &'a [u8],
    at: String,
}

impl Ingester {
    pub(super) fn read(&mut self, store: &mut Store, file: &Transcript) -> Res<bool> {
        let (agent, key) = (file.agent, file.plain.to_string_lossy());
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(whose) = whose(&tx, file)? else {
            self.seen.insert(file.path.into(), file.found);
            return Ok(false);
        };
        let src = load_source(&tx, &key)?;
        let mut tail = std::mem::take(&mut self.tail);
        let Start { reader, mut pass, rewritten, wrong } = begin(&tx, file, whose, src, &mut tail)?;
        let (start, before) = (pass.src.offset, pass.src.cwd.clone());
        let known = if pass.subagent { Turn::default() } else { Turn::load(&tx, &pass.src.session)? };
        if rewritten {
            self.start_over(&tx, file, &mut pass, wrong)?;
        } else {
            pass.last = known.clone();
        }
        let used = self.catch_up(&tx, file, &tail, &mut pass)?;
        // One from before tokens were counted waits for `usage::fill`, which begins at its start.
        pass.src.counted |= start == 0;
        let meter =
            if pass.src.counted { Some(Meter::new(&tx, agent, file.path, pass.lead(), pass.subagent)?) } else { None };
        index_later(&tx)?;
        let mut reading = Reading { pass, used, meter, last_at: String::new(), commands: HashMap::new() };
        self.rows(&tx, file, reader, &mut tail, &mut reading)?;
        let Reading { mut pass, used, meter, mut last_at, .. } = reading;
        if agent == Agent::Copilot {
            pass.turns_to(&tx, None)?;
        }
        if let Some(now) = pass.now_in.take() {
            pass.src.worktree = self.moved_into(&pass.src.cwd, &now).unwrap_or_default();
        }
        let writes = tx.total_changes();
        if last_at.is_empty() && before != pass.src.cwd {
            // Its folder is known now, without a new row.
            let known = tx.query_row("SELECT at FROM node WHERE id = ?1", [&pass.session], |r| r.get(0)).optional()?;
            last_at = known.unwrap_or_default();
        }
        if let Some(beside) = pass.beside.as_ref().filter(|_| !pass.subagent) {
            last_at = beside.latest(&tx, &pass.session, last_at)?;
        }
        if !last_at.is_empty() && !pass.subagent && !self.only_notes {
            let project = self.put_session(&tx, &mut pass, &used, &last_at)?;
            if before != pass.src.cwd {
                leave_others(&tx, &pass.session, &project)?;
            }
        }
        if agent == Agent::Cline {
            cline::seen(&tx, file.state.1, &mut pass)?;
        }
        save_agents(&tx, &mut pass)?;
        if !pass.subagent {
            tx.execute("UPDATE node SET body = ?2 WHERE id = ?1 AND body <> ?2", [&pass.session, &used.body()])?;
            if !pass.names.is_empty() && !self.only_notes {
                // The person can rename a session without a word in it.
                tx.execute(
                    "UPDATE node SET label = ?2 WHERE id = ?1 AND label <> ?2 AND ?2 <> ''",
                    [&pass.session, &pass.src.title],
                )?;
                put_names(&tx, &pass.session, &pass.names)?;
            }
        }
        pass.src.used = Some(used);
        pass.src.noted |= start == 0;
        if let Some(mut meter) = meter {
            if agent == Agent::Grok {
                grok::turns(file.plain).iter().for_each(|turn| meter.turn(turn));
            }
            meter.save(&tx)?;
        }
        if agent == Agent::Codex && !pass.subagent && pass.last.rights.is_none() {
            if start > 0 {
                pass.last = codex_turns(file.path, pass.src.offset)?;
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
        (pass.src.size, pass.src.modified) = file.state;
        save_source(&tx, &key, &pass.src)?;
        if start == 0 && agent == Agent::Claude && !pass.subagent {
            forget_moved(&tx, &pass.src.session, &key)?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Notes what the graph has from a rewritten transcript, and has those of its sub-agents read again.
    fn start_over(&mut self, tx: &Transaction, file: &Transcript, pass: &mut Pass, wrong: Option<String>) -> Res<()> {
        // The session keeps a subagent's old edits, because it cannot tell them from its own.
        if let Some(owner) = pass.owner() {
            let mut within = tx.prepare("SELECT src FROM edge WHERE dst = ?1 AND rel = 'part_of'")?;
            let within = within.query_map([&owner], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            for owner in
                std::iter::once(owner).chain(wrong).chain(within.into_iter().filter(|_| file.agent == Agent::Copilot))
            {
                steps::forget(tx, &owner)?;
                let stale = tx
                    .prepare("SELECT src, rel, dst FROM edge WHERE (src = ?1 AND rel IN ('in', 'edited', 'committed')) OR (dst = ?1 AND rel = 'said_in')")?
                    .query_map([owner], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]))?
                    .collect::<Result<Vec<[String; 3]>, _>>()?;
                // The first message of a sub-agent of Kiro comes from the transcript of its session.
                pass.stale
                    .extend(stale.into_iter().filter(|[said, ..]| !said.ends_with(&format!(":{}", kiro::PROMPT))));
            }
        }
        if !pass.subagent {
            // Forgetting the subagents' files has them read again, so their edits come back.
            let below = match file.agent {
                Agent::Kiro => kiro::helpers(file.plain),
                Agent::Cursor | Agent::Grok => cursor::helpers(file.plain),
                _ => file.plain.with_extension(""),
            };
            let below = format!("{}{}", below.to_string_lossy(), std::path::MAIN_SEPARATOR);
            tx.execute("DELETE FROM source WHERE substr(path, 1, length(?1)) = ?1", [below])?;
            // Theirs lie beside all others.
            if matches!(file.agent, Agent::Codex | Agent::Grok | Agent::Cline) {
                let all = "DELETE FROM source WHERE session IN (SELECT substr(src, instr(src, '/') + 1) FROM edge WHERE dst = ?1 AND rel = 'part_of')";
                tx.execute(all, [&pass.session])?;
            }
            self.seen.clear();
        }
        Ok(())
    }

    /// What has to be known before the first new row: the model that was used last, from the part already read when the
    /// graph does not know it, and what stands beside the transcript.
    fn catch_up(&self, tx: &Transaction, file: &Transcript, tail: &[u8], pass: &mut Pass) -> Res<Choice> {
        let agent = file.agent;
        let read = || {
            tail.split(|b| *b == b'\n')
                .filter(|line| wanted(agent, line))
                .map(|line| serde_json::from_slice(line).unwrap_or_default())
        };
        let mut used = pass.src.used.take().unwrap_or_else(|| {
            // shortcut: only the part that is compared anyway, read the whole transcript if the models of long turns matter.
            let mut used = Choice::default();
            for row in read() {
                last_used(agent, &row, &mut used);
                pass.moved(agent, &row);
            }
            used
        });
        if agent == Agent::Claude && pass.src.size == u64::MAX {
            // From a graph that did not know all the names.
            read().for_each(|row| named(&row, pass));
        }
        if agent == Agent::Kiro {
            // Only the transcript of the session says what one is for.
            if let Some(helper) = &pass.agent {
                pass.src.title = helper.known.clone();
            }
            pass.beside = Some(kiro::Beside::read(tx, file.plain, file.state.1, pass)?);
        }
        if agent == Agent::Cursor {
            let (beside, now) = cursor::beside(tx, file.plain, file.state.1, &self.cursor, pass)?;
            pass.beside = Some(beside);
            used = if now.model.is_some() { now } else { used };
        }
        if agent == Agent::Grok {
            let (beside, now) = grok::beside(tx, file.plain, file.state.1, pass)?;
            pass.beside = Some(beside);
            used = if now.model.is_some() { now } else { used };
            grok::resume(pass, tail);
        }
        if agent == Agent::Cline {
            cline::beside(tx, file.plain, pass)?;
        }
        if pass.src.cwd.is_empty() {
            let found = match agent {
                Agent::Cursor | Agent::Grok => folder::of_project(file.plain).or_else(|| {
                    // From a graph that did not know this. New rows are looked at one by one.
                    let old = pass.src.size == u64::MAX;
                    read().take_while(|_| old).find_map(|row| folder::of_row(file.plain, &row))
                }),
                Agent::Antigravity => folder::of_antigravity(file.plain, &pass.src.session),
                _ => None,
            };
            pass.src.cwd = found.unwrap_or_default();
        }
        Ok(used)
    }

    /// Reads up to the end, and keeps the last part of it in `tail`.
    fn rows(
        &mut self,
        tx: &Transaction,
        file: &Transcript,
        mut reader: Box<dyn BufRead>,
        tail: &mut Vec<u8>,
        reading: &mut Reading,
    ) -> Res<()> {
        let mut line = Vec::new();
        loop {
            line.clear();
            reader.read_until(b'\n', &mut line)?;
            if line.last() != Some(&b'\n') {
                return Ok(()); // End of file, or a row still being written: leave it for the next pass.
            }
            let start = reading.pass.src.offset;
            reading.pass.src.offset += line.len() as u64;
            tail.extend_from_slice(&line[line.len().saturating_sub(TAIL)..]);
            if tail.len() > 2 * TAIL {
                tail.drain(..tail.len() - TAIL);
            }
            if wanted(file.agent, &line) {
                self.row(tx, file, start, &line, reading)?;
            }
        }
    }

    fn row(&mut self, tx: &Transaction, file: &Transcript, start: u64, line: &[u8], reading: &mut Reading) -> Res<()> {
        let agent = file.agent;
        let Ok(mut row) = serde_json::from_str::<Value>(&String::from_utf8_lossy(line)) else { return Ok(()) };
        if agent == Agent::Cursor {
            cursor::complete(tx, &mut row)?;
        }
        let Reading { pass, used, meter, commands, .. } = &mut *reading;
        pass.key = None;
        if agent == Agent::Grok {
            grok::complete(tx, &mut row)?;
            grok::join(pass, start, &mut row);
        }
        if matches!(agent, Agent::Cursor | Agent::Grok) && pass.src.cwd.is_empty() {
            pass.src.cwd = folder::of_row(file.plain, &row).unwrap_or_default();
        }
        if agent == Agent::Copilot {
            pass.turns_to(tx, copilot_helper(&row))?;
            if row["type"] == "subagent.started"
                && let Some((_, offset)) = pass.src.calls.iter().find(|call| row["data"]["toolCallId"] == *call.0)
            {
                let asked = match commands.get(offset) {
                    Some(asked) => asked.clone(),
                    None => row_at(file.path, *offset)?,
                };
                pass.asked = serde_json::from_slice(&asked).unwrap_or_default();
            }
        }
        let before = used.model.clone();
        last_used(agent, &row, used);
        if let Some(meter) = meter {
            meter.row(&row, used);
        }
        pass.moved(agent, &row);
        if pass.since.as_deref().zip(row["timestamp"].as_str()).is_some_and(|(since, at)| at < since) {
            return Ok(());
        }
        if let (false, Some(at), Some(owner)) = (pass.subagent, row["timestamp"].as_str(), pass.owner()) {
            put_model(tx, &owner, at, before.as_deref(), used.model.as_deref())?;
        }
        let mut events = events(agent, &row, pass);
        if agent == Agent::Claude && !pass.subagent {
            wrap_up(&row, &mut events, &mut pass.src, |at| row_at(file.path, at))?;
        }
        if agent == Agent::Kiro && !pass.subagent {
            kiro::starts(tx, pass, &row)?;
        }
        if let Some(helper) = &mut pass.agent {
            let at = row["timestamp"].as_str().unwrap_or_default();
            helper.running = running(agent, &row, helper.running);
            helper.seen(at);
            let turn = self.turns.entry(helper.id.clone()).or_default();
            live::told(agent, &row, true)
                .into_iter()
                .for_each(|did| turn.take(did, live::seconds(at).unwrap_or_default()));
        }
        if events.is_empty() {
            return Ok(());
        }
        let row = Row { start, line, at: time(tx, agent, pass, &row)? };
        for (nr, event) in events.into_iter().enumerate() {
            let counts = self.event(tx, file.path, &row, nr, event, reading)?;
            if counts && !reading.pass.subagent && reading.last_at < row.at {
                reading.last_at.clone_from(&row.at);
            }
        }
        Ok(())
    }

    /// Stores one event, the one at the place `nr` of its row. Returns whether the session did something by it.
    fn event(
        &mut self,
        tx: &Transaction,
        path: &Path,
        row: &Row,
        nr: usize,
        event: Event,
        reading: &mut Reading,
    ) -> Res<bool> {
        let Reading { pass, commands, .. } = reading;
        let at = &row.at;
        match event {
            Event::Called(_) | Event::Returned { .. } | Event::Edited(_) | Event::Ran { .. } if self.only_notes => {}
            Event::Called(id) => {
                commands.insert(row.start, row.line.to_vec());
                pass.src.calls.push((id, row.start));
                if pass.src.calls.len() > 50 {
                    commands.remove(&pass.src.calls.remove(0).1); // Interrupted commands never end.
                }
            }
            Event::Returned { id, output } => {
                let Some(call) = pass.src.calls.iter().position(|c| c.0 == id) else { return Ok(false) };
                let (_, offset) = pass.src.calls.remove(call);
                // From an earlier pass it is read back, so its text never has to be kept in the graph.
                let asked = match commands.remove(&offset) {
                    Some(asked) => asked,
                    None => row_at(path, offset)?,
                };
                self.commits(tx, pass, &asked, &id, &output, at)?;
            }
            Event::Edited(file) => self.edited(tx, pass, &file, at)?,
            Event::Ran { command, cwd, output } => {
                let cwd = if cwd.is_empty() { pass.src.cwd.clone() } else { cwd };
                self.commits_of(
                    tx,
                    pass,
                    Run { command: &command, cwd: &cwd, from: seconds(tx, at)?, output: &output },
                    at,
                )?;
            }
            Event::Said(..) if pass.subagent && pass.agent.is_none() => {}
            Event::Said(who, text) => {
                let key = pass.key.clone().unwrap_or_else(|| format!("{}.{nr}", row.start));
                pass.worked = false;
                // Of an old message only its pictures are looked for.
                let text = if self.only_notes && who == "user" {
                    pictures::signed(pictures::split(&text).0, "")
                } else {
                    text
                };
                said_in(tx, pass, who, if self.only_notes && who != "user" { "" } else { &text }, at, &key)?;
            }
            // The others say nothing about the session itself.
            Event::Worked => {
                if let Some(owner) = pass.owner().filter(|_| !std::mem::replace(&mut pass.worked, true)) {
                    put_worked(tx, &owner, at)?;
                }
                return Ok(false);
            }
            Event::Thought(text, ms) => {
                let key = pass.key.clone().unwrap_or_else(|| row.start.to_string());
                if let Some(owner) = pass.owner() {
                    put_thought(tx, &owner, &key, at, (text.as_str(), ms))?;
                }
                return Ok(false);
            }
            Event::Ended(ms) => {
                if let Some(owner) = pass.owner() {
                    end_turn(tx, &owner, at, ms)?;
                }
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// None for one that is deleted, or whose session is.
fn whose(tx: &Transaction, file: &Transcript) -> Res<Option<Whose>> {
    let (agent, path) = (file.agent, file.path);
    let mut helper = if agent == Agent::Codex { rollout::helper(path)? } else { None };
    if let Some(helper) = &mut helper {
        // The file name is what the rest of the graph goes by.
        helper.id = session_id(agent, file.plain);
        helper.no_session(tx)?;
    }
    let gone = helper.as_ref().is_some_and(|helper| is_deleted(tx, &helper.id).unwrap_or_default());
    let parent = match agent {
        Agent::Claude => parent_session(path),
        Agent::Codex => helper.as_ref().map(|helper| helper.lead.clone()),
        Agent::Kiro => kiro::parent(path),
        Agent::Cursor => cursor::parent(path),
        Agent::Grok => grok::parent(path),
        Agent::Cline => cline::parent(path),
        _ => None,
    };
    let gone = gone || is_deleted(tx, &parent.clone().unwrap_or_else(|| session_id(agent, file.plain)))?;
    Ok((!gone).then_some(Whose { helper, parent }))
}

/// Finds the place where the last pass ended, or the beginning of a transcript that was rewritten since. `tail` gets the
/// end of the part already read, which tells whether that part is still the same.
fn begin(
    tx: &Transaction,
    file: &Transcript,
    Whose { helper, parent }: Whose,
    mut src: Source,
    tail: &mut Vec<u8>,
) -> Res<Start> {
    let &Transcript { agent, path, plain, .. } = file;
    tail.clear();
    let from = src.offset.saturating_sub(TAIL as u64);
    let mut reader = open(path, from)?;
    reader.by_ref().take(src.offset - from).read_to_end(tail)?;
    let mut subagent = match agent {
        Agent::Claude => parent.as_ref().and_then(|session| Subagent::claude(plain, session)),
        Agent::Kiro | Agent::Cursor | Agent::Grok | Agent::Cline => {
            parent.as_ref().map(|session| Subagent::new(session, &session_id(agent, plain), None))
        }
        _ => helper.and_then(Subagent::codex),
    };
    let unknown = match &mut subagent {
        Some(agent) => !agent.load(tx)?,
        None => false,
    };
    // Codex goes on in a new file after an edit, without the messages that the edit took away. An older AgentMind took
    // that file for a session of its own.
    let edited =
        rollout::edited(plain).filter(|session| agent == Agent::Codex && (src.offset == 0 || src.session != *session));
    let wrong = edited.is_some().then(|| format!("session:{}", src.session));
    let rewritten = edited.is_some() || src.offset > 0 && (unknown || fingerprint(tail) != src.hash);
    if rewritten {
        src = Source::default();
        tail.clear();
        reader = open(path, 0)?;
    }
    if src.session.is_empty() {
        src.session = session_id(agent, plain);
    }
    let imported = if agent == Agent::Codex { imported(path, &src.session) } else { None };
    let copied = if agent == Agent::Claude && parent.is_none() { accounts::copied(tx, &src.session) } else { None };
    let since = copied.map(|ms| iso(tx, &ms.into())).transpose()?;
    let pass = Pass { since, imported, agent: subagent, ..Pass::new(src, parent.as_deref()) };
    Ok(Start { reader, pass, rewritten, wrong })
}

fn events(agent: Agent, row: &Value, pass: &mut Pass) -> Vec<Event> {
    match agent {
        Agent::Claude => claude_events(row, pass),
        Agent::Codex => codex_events(row, pass),
        Agent::Copilot => copilot_events(row, pass),
        Agent::Antigravity => antigravity_events(row, pass),
        Agent::Kiro => kiro::events(row),
        Agent::Cursor => cursor::events(row, &pass.src.calls),
        Agent::Grok => grok::events(row, pass),
        Agent::Cline => cline::events(row, pass),
        Agent::OpenCode => Vec::new(),
    }
}

/// When a row was written.
fn time(tx: &Transaction, agent: Agent, pass: &mut Pass, row: &Value) -> Res<String> {
    let mut at = row["timestamp"].as_str().unwrap_or_default().to_string();
    let copied = row["type"] == "response_item" && row["payload"]["id"].is_null();
    if let (Some(_), Some(turn), true) = (pass.imported, pass.turn, copied) {
        at = tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch')", [turn], |r| r.get(0))?;
    }
    if agent == Agent::Antigravity {
        at = iso(tx, &row["created_at"])?;
    }
    if let Some(beside) = &mut pass.beside
        && grok::update(row).is_null()
    {
        at = beside.time(tx, row)?;
    }
    Ok(at)
}

/// Takes a session out of every other project: it was filed under an unknown one until it told its folder, or under that
/// of the folder it left.
fn leave_others(tx: &Transaction, session: &str, project: &str) -> Res<()> {
    let left = tx
        .prepare_cached("DELETE FROM edge WHERE src = ?1 AND rel = 'in' AND dst <> ?2 RETURNING dst")?
        .query_map([session, project], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    for project in left {
        tx.execute("DELETE FROM node WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM edge WHERE dst = ?1)", [project])?;
    }
    Ok(())
}

fn save_agents(tx: &Transaction, pass: &mut Pass) -> Res<()> {
    if let Some(agent) = &mut pass.agent {
        if let Some(beside) = &pass.beside {
            agent.seen(&beside.changed); // Rows of Cursor have no time.
        }
        agent.save(tx, &pass.src.title)?;
    }
    for aside in pass.aside.values() {
        aside.agent.iter().try_for_each(|agent| agent.save(tx, &aside.title))?;
    }
    Ok(())
}

/// Forgets where the transcript `now` lay before the session moved to another folder.
fn forget_moved(tx: &Transaction, session: &str, now: &str) -> Res<()> {
    let others = tx
        .prepare_cached("SELECT path FROM source WHERE session = ?1 AND path <> ?2")?
        .query_map([session, now], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    for gone in others.iter().filter(|path| !Path::new(path).exists()) {
        tx.execute("DELETE FROM source WHERE path = ?1", [gone])?;
    }
    Ok(())
}

fn row_at(path: &Path, offset: u64) -> std::io::Result<Vec<u8>> {
    let mut row = Vec::new();
    open(path, offset)?.read_until(b'\n', &mut row)?;
    Ok(row)
}

/// How much of the part already read is compared to see whether it is still the same.
// shortcut: edits before the last megabyte go unnoticed, compare more if edits deep inside long transcripts matter.
const TAIL: usize = 1 << 20;

fn fingerprint(tail: &[u8]) -> i64 {
    let mut hash = DefaultHasher::new();
    hash.write(&tail[tail.len().saturating_sub(TAIL)..]);
    hash.finish() as i64
}
