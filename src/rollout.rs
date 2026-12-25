//! Codex transcripts that go on from another one. A fork, and a session after an edit in Codex, have only their new rows,
//! and their first row says where the ones before them are. Here such a file reads as Codex writes a whole copy: its first
//! row, the part of the other file, its other rows. So a place in it is one number, as in any transcript.

use crate::ingest::{open_alone, packed, plain};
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

/// How many bytes of other files a transcript begins with. One more for an edit in the same session: an older AgentMind
/// took it for a session of its own, and so reads it again.
pub(crate) fn before(path: &Path) -> io::Result<u64> {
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
    let mut first = Vec::new();
    open_alone(path, 0)?.read_until(b'\n', &mut first)?;
    if !first.windows(14).any(|part| part == b"\"history_base\"") {
        return Ok(whole());
    }
    let row: serde_json::Value = serde_json::from_slice(&first).unwrap_or_default();
    let base = &row["payload"]["history_base"];
    let (Some(id), Some(end)) = (base["thread_id"].as_str(), base["end_byte_offset"].as_u64()) else { return Ok(whole()) };
    // Without it the rest is still a conversation.
    let Some(other) = find(path, id) else { return Ok(whole()) };
    let mut parts = parts(&other, depth + 1)?;
    // The end counts only the bytes of that file itself.
    parts.iter_mut().filter(|part| part.path == other).for_each(|part| (part.from, part.to) = (part.from.min(end), part.to.min(end)));
    let own = first.len() as u64;
    parts.insert(0, Part { path: path.into(), from: 0, to: own });
    parts.push(Part { path: path.into(), from: own, to: u64::MAX });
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
    let home = path.ancestors().find(|folder| folder.file_name().is_some_and(|name| name == "sessions" || name == "archived_sessions"))?.parent()?;
    let mut known = crate::store::held(&KNOWN);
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
    use crate::steps;
    use crate::store::Store;
    use serde_json::{Value, json};

    const A: &str = "0a0a0a0a-0000-7000-8000-000000000001";
    const B: &str = "0b0b0b0b-0000-7000-8000-000000000002";
    const EDIT: &str = "0c0c0c0c-0000-7000-8000-000000000003";

    fn row(at: u32, kind: &str, payload: Value) -> String {
        format!("{}\n", json!({ "timestamp": format!("2026-01-01T00:00:{at:02}Z"), "type": kind, "payload": payload }))
    }

    fn turn(at: u32, ask: &str, answer: &str) -> String {
        let said = |role: &str, text: &str| json!({ "type": "message", "role": role, "content": [{ "text": text }] });
        let ran = json!({ "type": "function_call", "call_id": format!("call-{at}"), "name": "shell", "arguments": r#"{"command":"ls"}"# });
        let rows = [("event_msg", json!({ "type": "task_started", "turn_id": format!("turn-{at}") })), ("response_item", said("user", ask)), ("response_item", ran), ("response_item", said("assistant", answer))];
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
            let sql = "SELECT n.rowid FROM node n JOIN edge e ON e.src = n.id WHERE e.dst = 'session:' || ?1 AND n.body = ?2";
            let message: i64 = store.conn.query_row(sql, [B, answer], |r| r.get(0)).unwrap();
            assert_eq!(steps::stretch(&store.conn, message).unwrap().unwrap().steps().unwrap().unwrap().len(), 1);
            assert!(pictures::place(&store.conn, message).unwrap().unwrap().read().unwrap().is_empty());
        }
        // It grows as any other transcript.
        std::fs::write(&fork, first(B, Some((A, kept.len()))) + &turn(20, "Other", "Third.") + &turn(30, "More", "Fourth.")).unwrap();
        assert!(read(&mut store, &fork));
        assert_eq!(said(&store, B).len(), 6);

        // An edit in Codex itself: the same session, in a new file.
        let edited = file("00-02-00", &format!("{A}_{EDIT}"));
        std::fs::write(&edited, first(A, Some((A, kept.len()))) + &turn(40, "Two, better", "Fifth.")).unwrap();
        assert!(read(&mut store, &edited));
        assert_eq!(said(&store, A), ["One", "First.", "Two, better", "Fifth."]);
        assert!(!Ingester::new().file(&mut store, Agent::Codex, &whole).unwrap(), "the older file has nothing to say");
        assert_eq!(said(&store, B).len(), 6, "the fork stays as it is");
        let sessions: i64 = store.conn.query_row("SELECT count(*) FROM node WHERE kind = 'session'", [], |r| r.get(0)).unwrap();
        assert_eq!(sessions, 2);
        std::fs::remove_dir_all(home).unwrap();
    }
}
