//! A fork of Codex, and a session after an edit in Codex, have only their new rows, and their first row says where the
//! ones before them are. Here such a file reads as a whole copy: its first row, the part of the other file, its other
//! rows. So a place in it is one number, as in any transcript. The transcript of a sub-agent is the other way round: it
//! can begin with a copy of the thread that started it, and here it reads without it.

use crate::ingest::{open_alone, packed, plain};
use crate::store::{held, take_out};
use rusqlite::Transaction;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, BufRead, Read};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// Most files that one session goes back through. Nothing rules out a circle.
const DEEPEST: usize = 64;

struct Part {
    path: PathBuf,
    from: u64,
    to: u64,
}

/// `rollout-<time>-<thread>.jsonl`, or `rollout-<time>-<thread>_<segment>.jsonl` where Codex went on after an edit.
fn name(path: &Path) -> Option<String> {
    Some(plain(path).file_stem()?.to_str()?.strip_prefix("rollout-")?.into())
}

pub(crate) fn edited(path: &Path) -> Option<String> {
    let name = name(path)?;
    let (before, _) = name.split_once('_')?;
    before.get(before.len().checked_sub(36)?..).map(String::from)
}

/// `others` are the files that are known of its session.
pub(crate) fn replaced(path: &Path, others: impl Iterator<Item = String>) -> bool {
    others.map(PathBuf::from).any(|other| edited(&other).is_some() && name(&other) > name(path))
}

pub(crate) struct Helper {
    pub id: String,
    pub lead: String,
    /// None when the session did.
    pub parent: Option<String>,
    pub task: String,
    pub role: String,
    /// False for Codex's own helpers, such as the one that reviews. Codex lists these nowhere.
    pub listed: bool,
}

impl Helper {
    /// An older AgentMind took it for a session. What it used was counted right, only not for its lead.
    pub fn no_session(&self, tx: &Transaction) -> rusqlite::Result<()> {
        let session = format!("session:{}", self.id);
        if tx.prepare_cached("SELECT 1 FROM node WHERE id = ?1")?.exists([&session])? {
            take_out(tx, &self.id)?;
            tx.execute("UPDATE usage SET session = 'session:' || ?2 WHERE session = ?1", [&session, &self.lead])?;
        }
        Ok(())
    }
}

/// Takes those out that Codex moved to its archive before they were known as sub-agents. The reader finds the others.
pub(crate) fn forget_archived(tx: &Transaction) -> rusqlite::Result<()> {
    let known = tx
        .prepare("SELECT s.path, s.session FROM source s JOIN node n ON n.id = 'session:' || s.session WHERE s.path LIKE '%rollout-%.jsonl'")?
        .query_map([], |r| Ok((PathBuf::from(r.get::<_, String>(0)?), r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (path, id) in known.into_iter().filter(|(path, _)| !path.exists() && !path.with_extension("jsonl.zst").exists())
    {
        if let Some(Ok(Some(helper))) = find(&path, &id).map(|file| helper(&file)) {
            Helper { id, ..helper }.no_session(tx)?;
        }
    }
    Ok(())
}

/// Codex moves the file of a thread between `sessions/<year>/<month>/<day>` and `archived_sessions` when somebody archives
/// or unarchives it, by a rename that keeps its content. A session that is known follows its file, so that what was
/// read is not read again and the file opens by its path. Returns the new paths, which lie where nobody collects them
/// if they are in the archive. One that is not known is no row and stays out.
pub fn follow_moves(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<PathBuf>> {
    let rows = conn
        .prepare_cached("SELECT path FROM source WHERE path LIKE '%rollout-%.jsonl'")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut now = Vec::new();
    for old in rows.into_iter().map(PathBuf::from).filter(|path| !path.exists()) {
        let Some(new) = moved(&old) else { continue };
        // Another row can have it already, for example after an import.
        if conn.execute(
            "UPDATE OR IGNORE source SET path = ?1 WHERE path = ?2",
            [new.to_string_lossy(), old.to_string_lossy()],
        )? > 0
        {
            now.push(new);
        }
    }
    Ok(now)
}

/// Where the file of `old` is now, in the other one of the two places.
fn moved(old: &Path) -> Option<PathBuf> {
    let file = old.file_name()?;
    let (home, archived) = old.ancestors().find_map(|folder| {
        let name = folder.file_name()?;
        (name == "sessions" || name == "archived_sessions").then(|| (folder.parent(), name == "archived_sessions"))
    })?;
    let home = home?;
    let now = if archived {
        // `rollout-2026-01-02T03-04-05-<id>`: Codex puts it back below its day.
        let day = file.to_str()?.strip_prefix("rollout-")?.get(..10)?;
        let (year, month, day) = (day.get(..4)?, day.get(5..7)?, day.get(8..10)?);
        home.join("sessions").join(year).join(month).join(day).join(file)
    } else {
        home.join("archived_sessions").join(file)
    };
    now.exists().then_some(now)
}

pub(crate) fn first_row(path: &Path) -> io::Result<Vec<u8>> {
    let mut first = Vec::new();
    open_alone(path, 0)?.read_until(b'\n', &mut first)?;
    Ok(first)
}

fn started(first: &[u8]) -> Option<(Value, String)> {
    if !first.windows(10).any(|part| part == b"\"subagent\"") {
        return None;
    }
    let mut row: Value = serde_json::from_slice(first).ok()?;
    let about = row.get_mut("payload")?.take();
    let by = &about["source"]["subagent"];
    let parent = about["parent_thread_id"].as_str().or(by["thread_spawn"]["parent_thread_id"].as_str());
    let parent = parent.filter(|id| !by.is_null() && is_id(id) && about["id"] != **id)?.to_string();
    Some((about, parent))
}

pub(crate) fn is_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(crate) fn is_helper(path: &Path) -> bool {
    first_row(path).is_ok_and(|first| started(&first).is_some())
}

/// None for a session.
pub(crate) fn helper(path: &Path) -> io::Result<Option<Helper>> {
    let Some((about, parent)) = started(&first_row(path)?) else { return Ok(None) };
    let id = about["id"].as_str().filter(|id| is_id(id)).unwrap_or_default().to_string();
    let spawn = &about["source"]["subagent"]["thread_spawn"];
    // Older versions name only the thread above, which can be a sub-agent itself.
    let lead = match about["session_id"].as_str().filter(|lead| is_id(lead) && *lead != id) {
        Some(lead) => lead.to_string(),
        None => {
            let mut lead = parent.clone();
            for _ in 0..DEEPEST {
                let above = find(path, &lead).and_then(|file| started(&first_row(&file).ok()?));
                let Some((_, above)) = above.filter(|_| spawn["depth"] != 1) else { break };
                lead = above;
            }
            lead
        }
    };
    let text = |name: &str| spawn[name].as_str().unwrap_or_default().trim();
    let role = match (text("agent_nickname"), text("agent_role")) {
        (name, "" | "default") => name.to_string(),
        ("", role) => role.to_string(),
        (name, role) => format!("{name} [{role}]"),
    };
    // The name that its lead gave the task, `/root/count_pears`.
    let task = text("agent_path").rsplit('/').next().unwrap_or_default().replace('_', " ");
    Ok(Some(Helper {
        id,
        parent: Some(parent).filter(|parent| *parent != lead),
        lead,
        task,
        role,
        listed: spawn.is_object(),
    }))
}

/// None while only the copy of the other thread is there.
fn own(path: &Path, first: &[u8], about: &Value) -> io::Result<Option<u64>> {
    static KNOWN: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Mutex::default);
    if let Some(at) = held(&KNOWN).get(&plain(path)) {
        return Ok(Some(*at));
    }
    let from = about["subagent_history_start_ordinal"].as_u64();
    let id = about["id"].as_str().unwrap_or_default();
    let (mut rows, mut line, mut at, mut turns) =
        (open_alone(path, first.len() as u64)?, Vec::new(), first.len() as u64, false);
    while rows.read_until(b'\n', &mut line)? > 0 && line.ends_with(b"\n") {
        let row = || serde_json::from_slice::<Value>(&line).unwrap_or_default();
        let begins = match from {
            Some(from) => row()["ordinal"].as_u64().is_some_and(|n| n >= from),
            // A copy begins with the first row of the other thread. Ids of Codex grow with the time.
            None if at == first.len() as u64 => {
                let row = row();
                row["type"] != "session_meta" || row["payload"]["id"] == id
            }
            None if line.windows(9).any(|part| part == b"_started\"") => {
                let row = row();
                let turn = row["payload"]["turn_id"]
                    .as_str()
                    .filter(|_| matches!(row["payload"]["type"].as_str(), Some("task_started" | "turn_started")));
                turns |= turn.is_some();
                turn.is_some_and(|turn| turn > id)
            }
            None => false,
        };
        if begins {
            held(&KNOWN).insert(plain(path), at);
            return Ok(Some(at));
        }
        at += line.len() as u64;
        line.clear();
    }
    // An old copy whose turns have no ids cannot be told from the rest.
    Ok((from.is_none() && !turns).then_some(first.len() as u64))
}

/// How many bytes of other files a transcript begins with. One more for an edit in the same session and for a
/// sub-agent: an older AgentMind took it for a session of its own, and so reads it again.
pub(crate) fn before(path: &Path) -> io::Result<u64> {
    if edited(path).is_none() && is_helper(path) {
        return Ok(1);
    }
    let parts = parts(path, 0)?;
    let others = parts.iter().filter(|part| part.path != path).map(|part| part.to - part.from).sum::<u64>();
    Ok(others + edited(path).is_some() as u64)
}

/// None for a transcript that is whole.
pub(crate) fn open(path: &Path, mut offset: u64) -> io::Result<Option<Box<dyn BufRead>>> {
    let parts = parts(path, 0)?;
    if parts.len() < 2 {
        return Ok(None);
    }
    let mut text: Box<dyn BufRead> = Box::new(io::empty());
    for Part { path, from, to } in parts {
        let skipped = offset.min(to - from);
        offset -= skipped;
        if from + skipped < to {
            text = Box::new(text.chain(open_alone(&path, from + skipped)?.take(to - from - skipped)));
        }
    }
    Ok(Some(text))
}

fn parts(path: &Path, depth: usize) -> io::Result<Vec<Part>> {
    let whole = || vec![Part { path: path.into(), from: 0, to: u64::MAX }];
    if name(path).is_none() || depth > DEEPEST {
        return Ok(whole());
    }
    let first = first_row(path)?;
    let helper = started(&first);
    let own = match &helper {
        Some((about, _)) => own(path, &first, about)?.unwrap_or(u64::MAX),
        None => first.len() as u64,
    };
    let first_part = Part { path: path.into(), from: 0, to: first.len() as u64 };
    let rest = Part { path: path.into(), from: own, to: u64::MAX };
    if helper.is_some() && edited(path).is_none() {
        return Ok(vec![first_part, rest]);
    }
    if !first.windows(14).any(|part| part == b"\"history_base\"") {
        return Ok(whole());
    }
    let row: Value = serde_json::from_slice(&first).unwrap_or_default();
    let base = &row["payload"]["history_base"];
    let (Some(id), Some(end)) = (base["thread_id"].as_str(), base["end_byte_offset"].as_u64()) else {
        return Ok(whole());
    };
    let Some(other) = find(path, id) else { return Ok(whole()) };
    let mut parts = parts(&other, depth + 1)?;
    // The end counts only the bytes of that file itself.
    parts
        .iter_mut()
        .filter(|part| part.path == other)
        .for_each(|part| (part.from, part.to) = (part.from.min(end), part.to.min(end)));
    parts.insert(0, first_part);
    parts.push(rest);
    Ok(parts)
}

fn find(path: &Path, id: &str) -> Option<PathBuf> {
    static KNOWN: LazyLock<Mutex<HashMap<PathBuf, PathBuf>>> = LazyLock::new(Mutex::default);
    fn search(folder: &Path, id: &str, depth: usize) -> Option<PathBuf> {
        std::fs::read_dir(folder).ok()?.flatten().find_map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => (depth < 3).then(|| search(&entry.path(), id, depth + 1))?,
            _ => {
                let file = entry.path();
                let named = name(&file).and_then(|name| Some(name.strip_suffix(id)?.ends_with(['-', '_'])));
                (named == Some(true) && !(packed(&file) && plain(&file).exists())).then_some(file)
            }
        })
    }
    // `<home>/sessions/<year>/<month>/<day>/<file>`, or `<home>/archived_sessions/<file>`.
    let home = path
        .ancestors()
        .find(|folder| folder.file_name().is_some_and(|name| name == "sessions" || name == "archived_sessions"))?
        .parent()?;
    let mut known = held(&KNOWN);
    let key = home.join(id);
    if let Some(file) = known.get(&key).filter(|file| file.exists()) {
        return Some(file.clone());
    }
    let file = ["sessions", "archived_sessions"].iter().find_map(|folder| search(&home.join(folder), id, 0))?;
    known.insert(key, file.clone());
    Some(file)
}

#[cfg(test)]
mod tests;
