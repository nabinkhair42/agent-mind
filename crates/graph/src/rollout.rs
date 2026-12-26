//! Codex transcripts that go on from another one. A fork, and a session after an edit in Codex, have only their new rows,
//! and their first row says where the ones before them are. Here such a file reads as Codex writes a whole copy: its first
//! row, the part of the other file, its other rows. So a place in it is one number, as in any transcript.
//! The transcript of a sub-agent is the other way round: it can begin with a copy of the thread that started it, and here it
//! reads without it.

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

/// The rows of one file from one byte to another.
struct Part {
    path: PathBuf,
    from: u64,
    to: u64,
}

/// `rollout-<time>-<thread>.jsonl`, or `rollout-<time>-<thread>_<segment>.jsonl` where Codex went on after an edit.
fn name(path: &Path) -> Option<String> {
    Some(plain(path).file_stem()?.to_str()?.strip_prefix("rollout-")?.into())
}

/// The session of a file that Codex began for an edit in that same session.
pub(crate) fn edited(path: &Path) -> Option<String> {
    let name = name(path)?;
    let (before, _) = name.split_once('_')?;
    before.get(before.len().checked_sub(36)?..).map(String::from)
}

/// Whether Codex went on with this session in a newer file. `others` are the files that are known of it.
pub(crate) fn replaced(path: &Path, others: impl Iterator<Item = String>) -> bool {
    others.map(PathBuf::from).any(|other| edited(&other).is_some() && name(&other) > name(path))
}

/// A thread that another thread of Codex started, as the first row of its transcript tells it.
pub(crate) struct Helper {
    /// Its own id.
    pub id: String,
    /// The session that all of it belongs to.
    pub lead: String,
    /// The sub-agent that started it. None when the session did.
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

fn first_row(path: &Path) -> io::Result<Vec<u8>> {
    let mut first = Vec::new();
    open_alone(path, 0)?.read_until(b'\n', &mut first)?;
    Ok(first)
}

/// What the first row says, if it is that of a sub-agent, and the thread that started it.
fn started(first: &[u8]) -> Option<(Value, String)> {
    if !first.windows(10).any(|part| part == b"\"subagent\"") {
        return None;
    }
    let mut row: Value = serde_json::from_slice(first).ok()?;
    let about = row["payload"].take();
    let by = &about["source"]["subagent"];
    let parent = about["parent_thread_id"].as_str().or(by["thread_spawn"]["parent_thread_id"].as_str());
    let parent = parent.filter(|id| !by.is_null() && is_id(id) && about["id"] != **id)?.to_string();
    Some((about, parent))
}

fn is_id(id: &str) -> bool {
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

/// Where the rows of a sub-agent itself begin. None while only the copy of the other thread is there.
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

/// How many bytes of other files a transcript begins with. One more for an edit in the same session and for a sub-agent: an
/// older AgentMind took it for a session of its own, and so reads it again.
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
    // Without it the rest is still a conversation.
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

/// The file beside this one, or in the archive, whose name ends with an id.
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
mod tests {
    use super::*;
    use crate::ingest::{Agent, Ingester};
    use crate::pictures;
    use crate::store::Store;
    use crate::{edits, steps, usage};
    use serde_json::json;

    const A: &str = "0a0a0a0a-0000-7000-8000-000000000001";
    const B: &str = "0b0b0b0b-0000-7000-8000-000000000002";
    const EDIT: &str = "0c0c0c0c-0000-7000-8000-000000000003";

    fn row(at: u32, kind: &str, payload: Value) -> String {
        format!("{}\n", json!({ "timestamp": format!("2026-01-01T00:00:{at:02}Z"), "type": kind, "payload": payload }))
    }

    fn turn(at: u32, ask: &str, answer: &str) -> String {
        let said = |role: &str, text: &str| json!({ "type": "message", "role": role, "content": [{ "text": text }] });
        let ran = json!({ "type": "function_call", "call_id": format!("call-{at}"), "name": "shell", "arguments": r#"{"command":"ls"}"# });
        let rows = [
            ("event_msg", json!({ "type": "task_started", "turn_id": format!("turn-{at}") })),
            ("response_item", said("user", ask)),
            ("response_item", ran),
            ("response_item", said("assistant", answer)),
        ];
        rows.into_iter().enumerate().map(|(i, (kind, payload))| row(at + i as u32, kind, payload)).collect()
    }

    fn first(id: &str, base: Option<(&str, usize)>) -> String {
        let base = base.map(|(id, end)| json!({ "thread_id": id, "end_ordinal_exclusive": 1, "end_byte_offset": end }));
        row(0, "session_meta", json!({ "id": id, "cwd": "/none/shop", "history_base": base }))
    }

    #[test]
    fn a_fork_has_what_was_said_before_it_and_an_edit_takes_messages_away() {
        let home = std::env::temp_dir().join(format!("agentmind-rollout-{}", std::process::id()));
        let folder = home.join("sessions/2026/01/01");
        std::fs::create_dir_all(&folder).unwrap();
        let file = |time: &str, id: &str| folder.join(format!("rollout-2026-01-01T{time}-{id}.jsonl"));
        let kept = first(A, None) + &turn(1, "One", "First.");
        let whole = file("00-00-00", A);
        std::fs::write(&whole, kept.clone() + &turn(10, "Two", "Second.")).unwrap();
        let (mut store, mut ingester) = (Store::open(Path::new(":memory:")).unwrap(), Ingester::new());
        let mut read = |store: &mut Store, path: &Path| ingester.file(store, Agent::Codex, path).unwrap();
        let said = |store: &Store, id: &str| -> Vec<String> {
            let sql = "SELECT n.body FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' ORDER BY e.at";
            store.conn.prepare(sql).unwrap().query_map([id], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
        };
        assert!(read(&mut store, &whole));

        let fork = file("00-01-00", B);
        std::fs::write(&fork, first(B, Some((A, kept.len()))) + &turn(20, "Other", "Third.")).unwrap();
        assert!(read(&mut store, &fork) && !read(&mut store, &fork));
        assert_eq!(said(&store, B), ["One", "First.", "Other", "Third."]);
        // What the agent did there is found too, on both sides of the seam.
        for answer in ["First.", "Third."] {
            let sql =
                "SELECT n.rowid FROM node n JOIN edge e ON e.src = n.id WHERE e.dst = 'session:' || ?1 AND n.body = ?2";
            let message: i64 = store.conn.query_row(sql, [B, answer], |r| r.get(0)).unwrap();
            assert_eq!(steps::stretch(&store.conn, message).unwrap().unwrap().steps().unwrap().unwrap().len(), 1);
            assert!(pictures::place(&store.conn, message).unwrap().unwrap().read().unwrap().is_empty());
        }
        // It grows as any other transcript.
        std::fs::write(
            &fork,
            first(B, Some((A, kept.len()))) + &turn(20, "Other", "Third.") + &turn(30, "More", "Fourth."),
        )
        .unwrap();
        assert!(read(&mut store, &fork));
        assert_eq!(said(&store, B).len(), 6);

        // An edit in Codex itself: the same session, in a new file.
        let edited = file("00-02-00", &format!("{A}_{EDIT}"));
        std::fs::write(&edited, first(A, Some((A, kept.len()))) + &turn(40, "Two, better", "Fifth.")).unwrap();
        assert!(read(&mut store, &edited));
        assert_eq!(said(&store, A), ["One", "First.", "Two, better", "Fifth."]);
        assert!(!Ingester::new().file(&mut store, Agent::Codex, &whole).unwrap(), "the older file has nothing to say");
        assert_eq!(said(&store, B).len(), 6, "the fork stays as it is");
        let sessions: i64 =
            store.conn.query_row("SELECT count(*) FROM node WHERE kind = 'session'", [], |r| r.get(0)).unwrap();
        assert_eq!(sessions, 2);
        std::fs::remove_dir_all(home).unwrap();
    }

    /// The first row of a sub-agent. `more` stands beside what every version writes.
    fn sub(id: &str, by: &str, about: Value, more: Value) -> String {
        let mut spawn = json!({ "parent_thread_id": by, "depth": 1 });
        spawn.as_object_mut().unwrap().extend(about.as_object().unwrap().clone());
        let mut p = json!({ "id": id, "cwd": "/none/shop", "source": { "subagent": { "thread_spawn": spawn } } });
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        row(0, "session_meta", p)
    }

    fn rows(store: &Store, sql: &str) -> Vec<String> {
        store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    fn agents(store: &Store) -> Vec<String> {
        rows(
            store,
            "SELECT n.id || '|' || n.label || '|' || replace(n.body, char(10), '|') || '|' || coalesce((SELECT dst FROM edge WHERE src = n.id AND rel = 'started_by'), '') FROM node n WHERE kind = 'subagent' ORDER BY id",
        )
    }

    const LEAD: &str = "0a0a0a0a-0000-7000-8000-00000000000a";
    const PLAIN: &str = "0b0b0b0b-0000-7000-8000-00000000000b";
    const FORKED: &str = "0c0c0c0c-0000-7000-8000-00000000000c";
    const BELOW: &str = "0d0d0d0d-0000-7000-8000-00000000000d";
    const REVIEW: &str = "0e0e0e0e-0000-7000-8000-00000000000e";

    /// A session, a sub-agent of it, one that begins with a copy of it, one that the first one started, and a review.
    fn family(folder: &Path) -> Vec<PathBuf> {
        std::fs::create_dir_all(folder).unwrap();
        let used = |at: u32, thread: &str, n: u32| {
            let usage = json!({ "input_tokens": n, "output_tokens": 1, "total_tokens": n + 1 });
            let record = row(
                at,
                "token_usage_record",
                json!({ "thread_id": thread, "response_id": format!("r{n}"), "model": "gpt-6", "usage": usage }),
            );
            record
                + &row(
                    at,
                    "event_msg",
                    json!({ "type": "token_count", "info": { "last_token_usage": usage, "total_token_usage": usage, "model_context_window": 1000 } }),
                )
        };
        let begins = |at: u32, id: &str| {
            row(
                at,
                "event_msg",
                json!({ "type": "task_started", "turn_id": format!("{}-0000-7000-9000-000000000000", &id[..8]) }),
            )
        };
        let done = |at: u32| row(at, "event_msg", json!({ "type": "task_complete" }));
        let patch = |at: u32, file: &str| {
            row(
                at,
                "response_item",
                json!({ "type": "custom_tool_call", "call_id": "p", "input": format!("*** Begin Patch\n*** Add File: /none/shop/{file}\n+one\n*** End Patch") }),
            )
        };
        let said = |at: u32, role: &str, text: &str| {
            row(at, "response_item", json!({ "type": "message", "role": role, "content": [{ "text": text }] }))
        };
        let lead = first(LEAD, None) + &begins(1, LEAD) + &said(1, "user", "Build it") + &used(2, LEAD, 10);
        let files = [
            (LEAD, lead.clone()),
            (
                PLAIN,
                sub(PLAIN, LEAD, json!({ "agent_nickname": "Rawls", "agent_role": "explorer" }), json!({}))
                    + &begins(3, PLAIN)
                    + &said(3, "user", "Look at the cart")
                    + &patch(4, "cart.rs")
                    + &used(4, PLAIN, 20),
            ),
            (
                FORKED,
                sub(
                    FORKED,
                    LEAD,
                    json!({ "agent_path": "/root/count_pears" }),
                    json!({ "session_id": LEAD, "forked_from_id": LEAD }),
                ) + &lead
                    + &begins(5, FORKED)
                    + &said(6, "assistant", "Three pears")
                    + &used(6, FORKED, 30)
                    + &done(7),
            ),
            (
                BELOW,
                sub(BELOW, PLAIN, json!({ "depth": 2 }), json!({})) + &begins(8, BELOW) + &said(8, "user", "And below"),
            ),
            (
                REVIEW,
                row(
                    0,
                    "session_meta",
                    json!({ "id": REVIEW, "cwd": "/none/shop", "parent_thread_id": LEAD, "source": { "subagent": "review" } }),
                ) + &said(9, "user", "Review it")
                    + &patch(9, "notes.md")
                    + &used(9, REVIEW, 40),
            ),
        ];
        files
            .iter()
            .enumerate()
            .map(|(n, (id, text))| {
                let path = folder.join(format!("rollout-2026-01-01T00-0{n}-00-{id}.jsonl"));
                std::fs::write(&path, text).unwrap();
                path
            })
            .collect()
    }

    #[test]
    fn a_sub_agent_belongs_to_the_session_that_started_it() {
        let home = std::env::temp_dir().join(format!("agentmind-codex-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let files = family(&home.join("sessions/2026/01/01"));
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        // How many had something new, for a program that has just started.
        let read = |store: &mut Store| {
            files.iter().filter(|path| Ingester::new().file(store, Agent::Codex, path).unwrap()).count()
        };
        let all = |store: &Store| {
            assert_eq!(
                rows(store, "SELECT id || ' ' || label FROM node WHERE kind = 'session'"),
                [format!("session:{LEAD} Build it")]
            );
            assert_eq!(
                agents(store),
                [
                    format!("subagent:{LEAD}/{PLAIN}|Look at the cart|1|Rawls [explorer]|"),
                    format!("subagent:{LEAD}/{FORKED}|count pears|ended||"),
                    format!("subagent:{LEAD}/{BELOW}|And below|0||subagent:{LEAD}/{PLAIN}"),
                ]
            );
            let said = rows(store, "SELECT body FROM node WHERE kind IN ('message', 'submessage') ORDER BY body");
            assert_eq!(
                said,
                ["And below", "Build it", "Look at the cart", "Three pears"],
                "no copy, and nothing of the review"
            );
            let edited = rows(store, "SELECT dst FROM edge WHERE rel = 'edited' AND src LIKE 'session:%' ORDER BY dst");
            assert!(
                edited.len() == 2 && edited[0].ends_with("cart.rs") && edited[1].ends_with("notes.md"),
                "{edited:?}"
            );
            let used = usage::of(&store.conn, &format!("session:{LEAD}")).unwrap().unwrap();
            assert_eq!(
                (used.total.total(), used.window.unwrap().used),
                (104, 11),
                "each answer once, and the window of the session alone"
            );
            assert_eq!(rows(store, "SELECT DISTINCT session FROM usage"), [format!("session:{LEAD}")]);
        };
        assert_eq!((read(&mut store), read(&mut store)), (5, 0));
        all(&store);
        // The steps before its answer, without those of the copy.
        let answer: i64 =
            store.conn.query_row("SELECT rowid FROM node WHERE body = 'Three pears'", [], |r| r.get(0)).unwrap();
        assert!(steps::stretch(&store.conn, answer).unwrap().unwrap().steps().unwrap().unwrap().is_empty());
        assert_eq!(edits::wrote(&store.conn, &[format!("session:{LEAD}")]).unwrap().read().unwrap().len(), 1);

        // As an older AgentMind left them: each a session of its own.
        let before = |store: &Store| {
            for id in [PLAIN, FORKED, BELOW, REVIEW] {
                store.conn.execute_batch(&format!(
                "UPDATE source SET size = size - 1 WHERE session = '{id}'; DELETE FROM edge WHERE src LIKE 'sub%/{id}%' OR dst LIKE 'sub%/{id}%'; DELETE FROM node WHERE id LIKE 'sub%/{id}%';
                 INSERT INTO node(id, kind, label, body, at) VALUES ('session:{id}', 'session', 'Build it', '', '2026-01-01'), ('message:{id}:1.0', 'message', 'user', 'Build it', '2026-01-01');
                 INSERT INTO edge(src, rel, dst, at) VALUES ('message:{id}:1.0', 'said_in', 'session:{id}', '2026-01-01');"
            )).unwrap();
            }
        };
        before(&store);
        store
            .conn
            .execute("UPDATE usage SET session = 'session:' || ?1 WHERE key = 'record/codex/r20'", [PLAIN])
            .unwrap();
        assert_eq!((read(&mut store), read(&mut store)), (4, 0), "the session itself is not read again");
        all(&store);

        // Codex put this one away.
        before(&store);
        let archive = home.join("archived_sessions");
        std::fs::create_dir_all(&archive).unwrap();
        std::fs::rename(&files[4], archive.join(files[4].file_name().unwrap())).unwrap();
        let tx = store.conn.transaction().unwrap();
        forget_archived(&tx).unwrap();
        tx.commit().unwrap();
        assert_eq!(
            rows(&store, "SELECT id FROM node WHERE kind = 'session'").len(),
            4,
            "the others are for the reader"
        );
        std::fs::rename(archive.join(files[4].file_name().unwrap()), &files[4]).unwrap();
        assert_eq!((read(&mut store), read(&mut store)), (4, 0));
        all(&store);

        store.delete(&[LEAD.into()]).unwrap();
        assert_eq!(rows(&store, "SELECT id FROM node"), Vec::<String>::new());
        assert_eq!((read(&mut store), read(&mut store)), (0, 0), "and they do not come back");
        std::fs::remove_dir_all(home).unwrap();
    }
}
