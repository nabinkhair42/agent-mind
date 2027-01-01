//! Goes on from one message of a session, for a branch and for an edit. Every agent does that in a copy that ends
//! there, so the session itself stays whole (`docs/adr/0015-a-copy-goes-on.md`). The new words wait in the queue of the
//! copy, so what holds there for rights, pictures and the model holds here too.

use crate::accounts;
use crate::agents::ask_codex;
use crate::ask::run;
use crate::delivery::with_pictures;
use crate::local::uuid;
use crate::vscode::{self, Keep, Said};
use crate::{
    Agent, Blocked, Homes, Res, check, claude, codex, enqueue_with, free, goes_on, has_transcript, is_id,
    known_project, opencode, start_in,
};
use agentmind::ingest::{Ingester, open};
use agentmind::models::Choice;
use agentmind::pictures::{self, Picture};
use agentmind::steps;
use agentmind::store::{Store, clip};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const GONE: &str = "Its agent no longer has this message.";
/// A copy asks no model, but a long session takes a few seconds to read.
const LIMIT: Duration = Duration::from_secs(60);
/// As for the pictures in a row.
const ROW: u64 = 200_000_000;
/// Claude Code saves a copy only when something is written into it. It marks this as not from the person, asks no model,
/// and the reader leaves it out.
const NOTE: &str = "This is a copy of the conversation up to here. The person goes on in it.";

struct Message<'a> {
    session: &'a str,
    /// As the agent or the place of its row names it.
    key: &'a str,
    node: i64,
    who: String,
    at: String,
    path: String,
    cwd: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Ends {
    With,
    Before,
}

pub fn fork_at(store: &Store, homes: &Homes, session: &str, at: &str, text: &str) -> Res<String> {
    cut(store, homes, &message(store, session, at)?, text, &Choice::default(), Ends::With)
}

/// The copy ends before the person's message `at`, whose pictures go along with the new `text`.
pub fn edit(store: &Store, homes: &Homes, session: &str, at: &str, text: &str, choice: &Choice) -> Res<String> {
    let message = message(store, session, at)?;
    if message.who != "user" {
        return Err("Only a message of yours can be changed.".into());
    }
    choice.check()?;
    if !text.trim().is_empty() {
        check(text)?;
    }
    let mut copies = Vec::new();
    for picture in pictures::place(&store.conn, message.node)?.ok_or(GONE)?.read()? {
        let copy = match picture {
            Picture::Bytes(bytes) => pictures::keep(&homes.data, &bytes[..])?,
            Picture::File(path) => pictures::keep(&homes.data, File::open(path)?)?,
            Picture::Gone => None,
        };
        copies.push(copy.ok_or("A picture of this message is gone, so it cannot be sent again.")?);
    }
    cut(store, homes, &message, &pictures::with(text, &copies), choice, Ends::Before)
}

fn message<'a>(store: &Store, session: &'a str, key: &'a str) -> Res<Message<'a>> {
    let owner = format!("session:{session}");
    let path = steps::transcript(&store.conn, &owner)?
        .0
        .filter(|_| is_id(session))
        .ok_or("That session is not on this computer.")?;
    let cwd = store.conn.query_row("SELECT cwd FROM source WHERE path = ?1", [&path], |r| r.get(0))?;
    let found = store
        .conn
        .query_row(
            "SELECT n.rowid, n.label, e.at FROM node n JOIN edge e ON e.src = n.id WHERE n.id = ?1 AND e.rel = 'said_in' AND e.dst = ?2",
            [format!("message:{session}:{key}"), owner],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (node, who, at) = found.ok_or(GONE)?;
    Ok(Message { session, key, node, who, at, path, cwd })
}

fn cut(store: &Store, homes: &Homes, message: &Message, text: &str, choice: &Choice, ends: Ends) -> Res<String> {
    check(text)?;
    let agent = Agent::of_source(&message.path);
    let choice = &free::copied(&homes.data, agent, message.session, Path::new(&message.path), choice);
    if matches!(agent, Agent::Claude | Agent::Codex) && !goes_on(agent)? {
        return Err(format!(
            "{} is not on this computer.",
            if agent == Agent::Claude { "Claude Code" } else { "Codex" }
        )
        .into());
    }
    let account = accounts::of(&homes.data, Path::new(&message.path))?;
    let (copy, transcript) = match agent {
        Agent::Claude => {
            if !has_transcript(store, message.session)? {
                return Err(Blocked::TranscriptGone.into());
            }
            let folder = known_project(store, &message.cwd)?;
            match claude_copy(store, homes, message, &folder, ends)? {
                Some((copy, transcript)) => (copy, Some(transcript)),
                None => return start_in(store, homes, agent, &folder, account.as_ref(), text, choice),
            }
        }
        Agent::Codex => codex_copy(store, homes, message, ends)?,
        Agent::OpenCode => {
            let (db, id) = message.path.rsplit_once('#').ok_or(GONE)?;
            let before = if ends == Ends::Before {
                Some(message.key.into())
            } else {
                agentmind::opencode::next(Path::new(db), id, message.key)?
            };
            (opencode::fork(&homes.opencode, message.session, before.as_deref())?, None)
        }
        Agent::Copilot if vscode::wrote(Path::new(&message.path)) => {
            if ends == Ends::With && message.who == "user" {
                return Err("VS Code can go on after an answer, not after a question.".into());
            }
            let row = row(message, Path::new(&message.path))?.1;
            let said = Said { at: &message.at, words: row["data"]["content"].as_str() };
            let keep = if ends == Ends::Before { Keep::Before(said) } else { Keep::With(said) };
            let (text, pictures) = with_pictures(&homes.data, text, None)?;
            // It has no name before its first answer, so the words cannot wait for it in the queue.
            return vscode::fork(
                &homes.vscode,
                message.session,
                &known_project(store, &message.cwd)?,
                keep,
                &text,
                &pictures,
                choice,
            );
        }
        Agent::Kiro if crate::acp::takes(&message.path) => {
            // Kiro keeps the whole turn of the prompt it forks at, so a question would come with its answer.
            if ends == Ends::With && message.who == "user" {
                return Err("Kiro can go on after an answer, not after a question.".into());
            }
            let folder = known_project(store, &message.cwd)?;
            let Some(at) = kiro_prompt(message)? else {
                return start_in(store, homes, agent, &folder, account.as_ref(), text, choice);
            };
            let path = Path::new(&message.path);
            let (own, home) = (accounts::own(&homes.data, path)?, accounts::home(&homes.data, path));
            let whose = accounts::Whose { own: own.as_deref(), home: home.as_deref() };
            return crate::acp::branch(&homes.data, &folder, whose, message.session, &at, text, choice);
        }
        _ => return Err("AgentMind cannot do this with a session of this agent.".into()),
    };
    goes_on_in(store, agent, copy, transcript, text, choice)
}

fn goes_on_in(
    store: &Store,
    agent: Agent,
    copy: String,
    transcript: Option<PathBuf>,
    text: &str,
    choice: &Choice,
) -> Res<String> {
    // So that the copy is there when somebody opens it. The reader finds it too, a moment later.
    if let (Some(transcript), Some(graph)) = (transcript, store.conn.path().filter(|path| !path.is_empty())) {
        let _ = Ingester::new().file(&mut Store::open(Path::new(graph))?, agent, &transcript);
    }
    enqueue_with(store, &copy, text, choice)?;
    Ok(copy)
}

/// Of a session of Claude Code or Codex, with all that was said.
#[expect(clippy::too_many_arguments, reason = "each says something else about the one copy")]
pub(crate) fn whole(
    store: &Store,
    homes: &Homes,
    agent: Agent,
    session: &str,
    path: &str,
    folder: &Path,
    text: &str,
    choice: &Choice,
) -> Res<String> {
    let (copy, transcript) = if agent == Agent::Codex {
        codex_copied(homes, session, path, Value::Null)?
    } else {
        let (copy, transcript) = claude_copied(homes, session, Path::new(path), folder, None)?;
        (copy, Some(transcript))
    };
    goes_on_in(store, agent, copy, transcript, text, choice)
}

/// Of the last prompt before the message: Kiro forks at the id of its row, which it named `userMessageId` when it was
/// sent (from Kiro Crew's tests, never seen). None before the first prompt.
fn kiro_prompt(message: &Message) -> Res<Option<String>> {
    let start: u64 = message.key.split_once('.').and_then(|(start, _)| start.parse().ok()).ok_or(GONE)?;
    let mut last = None;
    for line in std::io::BufReader::new(File::open(&message.path)?.take(start)).split(b'\n') {
        let row: Value = serde_json::from_slice(&line?).unwrap_or_default();
        if row["payload"]["type"] == "user" {
            last = Some(row["id"].as_str().filter(|id| !id.is_empty()).ok_or(GONE)?.to_owned());
        }
    }
    Ok(last)
}

fn row(message: &Message, path: &Path) -> Res<(u64, Value)> {
    let start: u64 = message.key.split_once('.').and_then(|(start, _)| start.parse().ok()).ok_or(GONE)?;
    let mut line = Vec::new();
    open(path, start)?.take(ROW).read_until(b'\n', &mut line)?;
    // The transcript can have been written anew since it was read.
    let row = serde_json::from_slice(&line).ok().filter(|row: &Value| row["timestamp"] == *message.at);
    Ok((start, row.ok_or(GONE)?))
}

/// From `start` on. Only rows with the text `with` are looked at.
fn first<T>(path: &Path, start: u64, with: &str, wanted: impl Fn(&Value) -> Option<T>) -> Res<Option<T>> {
    let (mut rows, mut line) = (open(path, start)?, Vec::new());
    while rows.read_until(b'\n', &mut line)? > 0 {
        let text = String::from_utf8_lossy(&line);
        if text.contains(with)
            && let Some(found) = serde_json::from_str(&text).ok().as_ref().and_then(&wanted)
        {
            return Ok(Some(found));
        }
        line.clear();
    }
    Ok(None)
}

/// Anybody can have written it in the transcript.
fn id(value: &Value) -> Option<String> {
    value.as_str().filter(|id| is_id(id)).map(String::from)
}

/// None when there is nothing before the message.
// shortcut: Claude Code documents the place of the cut only for a run without a window, and says nothing when it is left
// out. So the copy is made by such a run, looked at, and then goes on like any finished session.
fn claude_copy(
    store: &Store,
    homes: &Homes,
    message: &Message,
    folder: &Path,
    ends: Ends,
) -> Res<Option<(String, PathBuf)>> {
    let path = Path::new(&message.path);
    let (start, row) = row(message, path)?;
    let this = id(&row["uuid"]).ok_or(GONE)?;
    let (keep, gone) = if ends == Ends::Before {
        let before = "SELECT EXISTS (SELECT 1 FROM edge WHERE dst = 'session:' || ?1 AND rel = 'said_in' AND CAST(substr(src, length('message:' || ?1 || ':') + 1) AS INTEGER) < ?2)";
        let before: bool = store.conn.query_row(before, params![message.session, start as i64], |r| r.get(0))?;
        let Some(keep) = id(&row["parentUuid"]).filter(|_| before) else { return Ok(None) };
        (keep, Some(this))
    } else {
        let next = first(path, start, &this, |row| if row["parentUuid"] == *this { id(&row["uuid"]) } else { None })?;
        (this, next)
    };
    let (new, copy) = claude_copied(homes, message.session, path, folder, Some(&keep))?;
    let has = |uuid: &str| first(&copy, 0, uuid, |row| (row["uuid"] == *uuid).then_some(()));
    if has(&keep)?.is_none() || gone.map_or(Ok(None), |gone| has(&gone))?.is_some() {
        std::fs::remove_file(copy)?;
        return Err("This Claude Code cannot make a copy that ends there. Update it, then try again.".into());
    }
    Ok(Some((new, copy)))
}

/// Up to and with the row `keep`, or all of it. The copy lies beside the first one and has its account. No model is asked,
/// so the login of that folder sends nothing.
fn claude_copied(
    homes: &Homes,
    session: &str,
    path: &Path,
    folder: &Path,
    keep: Option<&str>,
) -> Res<(String, PathBuf)> {
    let new = uuid()?;
    let at = keep.map(|keep| format!("--resume-session-at={keep}"));
    let mut args = vec!["--safe-mode", "-p", "--resume", session];
    args.extend(at.as_deref());
    args.extend(["--fork-session", "--session-id", &new]);
    // The copy goes on in the mode that its last row names.
    let mode = claude::last_mode(path)?;
    args.extend([
        "--permission-mode",
        &mode,
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
    ]);
    let note = json!({ "type": "user", "parent_tool_use_id": null, "isSynthetic": true, "shouldQuery": false, "message": { "role": "user", "content": NOTE } });
    let (_, err) = run(
        (Agent::Claude, accounts::home(&homes.data, path).as_deref()),
        &args,
        folder,
        &format!("{note}\n"),
        LIMIT,
        &AtomicBool::new(false),
    )?;
    let copy = path.with_file_name(format!("{new}.jsonl"));
    if !copy.exists() {
        return Err(format!("Claude Code did not make a copy that ends there. {}", clip(err.trim(), 300))
            .trim()
            .into());
    }
    if let Some(yes) = accounts::went_on(&homes.data, path) {
        let account = accounts::of(&homes.data, path)?;
        accounts::go_on_with(&homes.data, &new, account.as_ref().map(|account| &*account.id), yes.signed.as_deref())?;
    }
    Ok((new, copy))
}

/// Codex cuts only between two turns.
fn codex_copy(store: &Store, homes: &Homes, message: &Message, ends: Ends) -> Res<(String, Option<PathBuf>)> {
    let path = &steps::file(&message.path).ok_or(GONE)?;
    let start = row(message, path)?.0;
    let turn_of = |row: &Value| {
        let begins = row["type"] == "turn_context"
            || matches!(row["payload"]["type"].as_str(), Some("task_started" | "turn_started"));
        if begins { id(&row["payload"]["turn_id"]) } else { None }
    };
    let said = |place: u64| {
        let sql = "SELECT EXISTS (SELECT 1 FROM node WHERE id > ?1 || '.' AND id < ?1 || '/')";
        store.conn.query_row(sql, [format!("message:{}:{place}", message.session)], |r| r.get::<_, bool>(0))
    };
    let (mut rows, mut line, mut place) = (open(path, 0)?.take(start), Vec::new(), 0);
    let (mut turn, mut asked) = (None, false);
    while rows.read_until(b'\n', &mut line)? > 0 {
        let text = String::from_utf8_lossy(&line);
        if text.contains("\"turn_id\"") || text.contains("\"user\"") {
            let row: Value = serde_json::from_str(&text).unwrap_or_default();
            if let Some(next) = turn_of(&row).filter(|next| turn.as_ref() != Some(next)) {
                (turn, asked) = (Some(next), false);
            }
            asked |= row["payload"]["role"] == "user" && said(place)?;
        }
        place += line.len() as u64;
        line.clear();
    }
    let turn = turn.ok_or(GONE)?;
    if ends == Ends::Before && asked {
        return Err("Codex took this message into a turn that was running, so it cannot be changed alone. Change the one before it.".into());
    }
    if ends == Ends::With && message.who == "user" {
        return Err("Codex can go on after an answer, not after a question.".into());
    }
    let after = |turn: &String| first(path, start, "\"turn_id\"", |row| turn_of(row).filter(|next| next != turn));
    let (side, gone) =
        if ends == Ends::Before { ("beforeTurnId", Some(turn.clone())) } else { ("lastTurnId", after(&turn)?) };
    let (copy, transcript) = codex_copied(homes, message.session, &message.path, json!({ side: turn }))?;
    if let (Some(transcript), Some(gone)) = (&transcript, &gone)
        && first(transcript, 0, gone, |row| (turn_of(row).as_ref() == Some(gone)).then_some(()))?.is_some()
    {
        return Err("This Codex cannot make a copy that ends there. Update it, then try again.".into());
    }
    Ok((copy, transcript))
}

/// `cut` says where it ends. The copy lies beside the first one and has its account. No model is asked, so the login of
/// that folder sends nothing.
fn codex_copied(homes: &Homes, session: &str, path: &str, cut: Value) -> Res<(String, Option<PathBuf>)> {
    let mut fork = json!({ "threadId": session, "excludeTurns": true });
    cut.as_object().into_iter().flatten().for_each(|(side, turn)| fork[side] = turn.clone());
    let home = accounts::home(&homes.data, Path::new(path));
    let answer = ask_codex(home.as_deref(), "thread/fork", Some(fork), LIMIT)?;
    if let Some(why) = answer["error"]["message"].as_str() {
        return Err(format!("Codex did not make a copy that ends there: {why}").into());
    }
    let thread = &answer["result"]["thread"];
    let copy =
        id(&thread["id"]).filter(|copy| copy != session).ok_or("Codex did not say which session the copy is.")?;
    let transcript = thread["path"].as_str().map(PathBuf::from).filter(|path| path.is_file());
    // While its server ends, the copy counts as open, and Codex would keep the words in a queue that nobody reads.
    let begun = Instant::now();
    while codex::is_open(home.as_deref().unwrap_or(&homes.codex), &copy) && begun.elapsed() < LIMIT {
        std::thread::sleep(Duration::from_millis(50));
    }
    if accounts::went_on(&homes.data, Path::new(path)).is_some() {
        let account = accounts::of(&homes.data, Path::new(path))?;
        accounts::go_on_with(&homes.data, &copy, account.as_ref().map(|account| &*account.id), None)?;
    }
    Ok((copy, transcript))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kiro_forks_at_the_prompt_before_the_message() {
        let path = std::env::temp_dir().join(format!("agentmind-cut-kiro-{}.jsonl", std::process::id()));
        let rows = [
            json!({"id": "p1", "payload": {"type": "user", "content": "One"}}),
            json!({"id": "p1", "payload": {"type": "assistant", "content": "First."}}),
            json!({"id": "p2", "payload": {"type": "user", "content": "Two"}}),
        ];
        let lines: Vec<String> = rows.iter().map(|row| format!("{row}\n")).collect();
        std::fs::write(&path, lines.concat()).unwrap();
        let at = |n: usize| {
            let key = format!("{}.0", lines[..n].concat().len());
            let message = Message {
                session: "sess_a",
                key: &key,
                node: 0,
                who: String::new(),
                at: String::new(),
                path: path.to_string_lossy().into(),
                cwd: String::new(),
            };
            kiro_prompt(&message).unwrap()
        };
        assert_eq!([at(0), at(1), at(2)], [None, Some("p1".into()), Some("p1".into())]);
        let _ = std::fs::remove_file(path);
    }
}
