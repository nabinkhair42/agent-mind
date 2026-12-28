//! Version 2 has Cursor's transcripts in a folder of its own, so `crate::cursor` reads its rows. Version 1 writes down
//! what it tells over the Agent Client Protocol. Neither was tried with a real Grok Build, see `docs/agents.md`.

use crate::cursor::{self, Tool};
use crate::ingest::{Event, Pass, can_commit, edited, iso, open_alone, read_json, said};
use crate::kiro::{Beside, name};
use crate::models::Choice;
use crate::turns::Why;
use regex::bytes::Regex;
use rusqlite::{Result, Transaction};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The transcript of version 1, in `sessions/<folder>/<id>`.
const LOG: &str = "updates.jsonl";

pub(crate) fn sessions(home: &Path) -> PathBuf {
    home.join("sessions")
}

pub(crate) fn logs(home: &Path) -> Vec<PathBuf> {
    cursor::logs(&home.join("agent-host")).collect()
}

/// `depth` counts the folders below `sessions`, or below `agent-transcripts`.
pub(crate) fn wanted_file(path: &Path, depth: u8) -> bool {
    if name(path, 0) == LOG { depth == 2 } else { cursor::wanted_file(path, depth) }
}

/// From a path in the form of any system.
pub(crate) fn owns(path: &str) -> bool {
    let path = path.replace('\\', "/");
    path.ends_with(&format!("/{LOG}")) || (path.contains("/agent-host/projects/") && cursor::owns(&path))
}

fn first_version(path: &Path) -> bool {
    name(path, 0) == LOG
}

pub(crate) fn session_id(path: &Path) -> String {
    if first_version(path) {
        name(path, 1)
    } else {
        path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
    }
}

/// For a sub-agent. In version 1 its transcript lies beside all others.
pub(crate) fn parent(path: &Path) -> Option<String> {
    if !first_version(path) {
        return cursor::parent(path);
    }
    let (mut about, mut lead) = (read_json(&path.with_file_name("summary.json")), None);
    // One can start others.
    for _ in 0..5 {
        let helper = about["session_kind"].as_str().is_some_and(|kind| kind.starts_with("subagent"));
        let Some(id) = about["parent_session_id"].as_str().filter(|id| helper && !id.contains(['/', '\\', ':'])) else {
            break;
        };
        lead = Some(id.to_string());
        about = read_json(&path.parent()?.with_file_name(id).join("summary.json"));
    }
    lead
}

/// What version 2 keeps about a session: `agent-host/sessions/<id>`.
fn folder(path: &Path, id: &str) -> PathBuf {
    let projects = path.ancestors().find(|folder| folder.ends_with("projects")).unwrap_or(path);
    projects.with_file_name("sessions").join(id)
}

/// A change of one of them is something new too.
pub(crate) fn besides(path: &Path) -> Vec<PathBuf> {
    if first_version(path) {
        return vec![path.with_file_name("summary.json")];
    }
    let folder = folder(path, &session_id(path));
    vec![folder.join("meta.json"), folder.join("usage.json")]
}

/// The rows of version 2 have no times.
pub(crate) fn beside(tx: &Transaction, path: &Path, modified: i64, pass: &mut Pass) -> Result<(Beside, Choice)> {
    if first_version(path) {
        let about = read_json(&path.with_file_name("summary.json"));
        let title = about["generated_title"].as_str().or(about["session_summary"].as_str());
        let beside = Beside::of(tx, &json!({"title": title, "cwd": about["info"]["cwd"]}), modified, pass)?;
        return Ok((beside, Choice::new(about["current_model_id"].as_str(), about["reasoning_effort"].as_str())));
    }
    let id = parent(path).unwrap_or_else(|| pass.src.session.clone());
    let about = read_json(&folder(path, &id).join("meta.json"));
    let known = json!({"title": about["title"], "workspacePaths": about["workspacePaths"], "createdAt": about["createdAtMs"], "updated_at": about["updatedAtMs"]});
    let mut beside = Beside::of(tx, &known, modified, pass)?;
    beside.until = Some(beside.changed.clone());
    let turns = turns(path);
    // The turns of a sub-agent stand there too.
    let last = turns.iter().rev().find(|turn| !turn["turnId"].as_str().is_some_and(|id| id.starts_with("usage:")));
    Ok((beside, Choice::new(last.and_then(|turn| turn["primaryModelId"].as_str()), None)))
}

/// Those of its sub-agents too. Only version 2 has them.
pub(crate) fn turns(path: &Path) -> Vec<Value> {
    if first_version(path) {
        return Vec::new();
    }
    match read_json(&folder(path, &session_id(path)).join("usage.json")).get_mut("turns").map(Value::take) {
        Some(Value::Array(turns)) => turns,
        _ => Vec::new(),
    }
}

pub(crate) fn wanted(line: &[u8]) -> bool {
    static ROWS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""role"\s*:|"sessionUpdate"\s*:\s*"(?:(?:user_message|agent_message|agent_thought)_chunk|tool_call|tool_call_update|turn_completed)""#).expect("a valid pattern")
    });
    ROWS.is_match(line)
}

/// The oldest rows of version 1 lack the outer part.
fn inner(row: &Value) -> &Value {
    row.get("params").unwrap_or(row)
}

pub(crate) fn update(row: &Value) -> &Value {
    &inner(row)["update"]
}

pub(crate) fn window(row: &Value) -> Option<i64> {
    inner(row)["_meta"]["totalTokens"].as_i64()
}

/// In milliseconds since 1970.
pub(crate) fn at(row: &Value) -> Option<i64> {
    inner(row)["_meta"]["agentTimestampMs"].as_i64().or(row["timestamp"].as_i64().map(|at| at.saturating_mul(1000)))
}

pub(crate) fn complete(tx: &Transaction, row: &mut Value) -> Result<()> {
    if row["role"].is_string() {
        return cursor::complete(tx, row);
    }
    if update(row).is_object() {
        let at = iso(tx, &at(row).into())?;
        row["timestamp"] = at.into();
    }
    Ok(())
}

/// The message or the thought that the last rows of version 1 made up together.
pub(crate) struct Run {
    /// Where its first row stands.
    start: u64,
    text: String,
    last: Value,
}

fn same(one: &Value, next: &Value) -> bool {
    let kind = |row| update(row)["sessionUpdate"].as_str().filter(|kind| kind.ends_with("_chunk"));
    let meta = |row| &update(row)["_meta"];
    kind(one).is_some()
        && kind(one) == kind(next)
        && meta(one)["promptIndex"] == meta(next)["promptIndex"]
        && meta(next)["interjection"] != true
}

/// Gives a row the whole text of its message up to here, and the key of that message.
pub(crate) fn join(pass: &mut Pass, start: u64, row: &mut Value) {
    let last = pass.run.take();
    let Some(text) = update(row)["content"]["text"].as_str().map(String::from) else { return };
    let run = match last.filter(|run| same(&run.last, row)) {
        Some(run) => Run { text: run.text + &text, last: row.clone(), ..run },
        None => Run { start, text, last: row.clone() },
    };
    let inner = if row["params"].is_object() { &mut row["params"] } else { row };
    inner["update"]["content"]["text"] = run.text.clone().into();
    pass.key = Some(format!("{}.0", run.start));
    pass.run = Some(run);
}

/// Finds the message that the part already read ends with. The next row can go on with it.
pub(crate) fn resume(pass: &mut Pass, path: &Path, tail: &[u8]) -> io::Result<()> {
    let (end, mut read) = (pass.src.offset, Cow::from(tail));
    let mut from = end.saturating_sub(tail.len() as u64);
    let mut rows = loop {
        let (mut start, mut rows) = (end, Vec::<(u64, Value)>::new());
        for line in read.split_inclusive(|b| *b == b'\n').rev() {
            start = start.saturating_sub(line.len() as u64);
            if !wanted(line) {
                continue;
            }
            let row: Value = serde_json::from_slice(line).unwrap_or_default();
            if !same(&row, rows.last().map_or(&row, |(_, next)| next)) {
                break;
            }
            rows.push((start, row));
        }
        if from == 0 || start > from {
            break rows;
        }
        // The message can begin before this part.
        from = from.saturating_sub(end - from);
        let mut more = Vec::new();
        open_alone(path, from)?.take(end - from).read_to_end(&mut more)?;
        read = more.into();
    };
    rows.iter_mut().rev().for_each(|(start, row)| join(pass, *start, row));
    pass.key = None;
    Ok(())
}

/// The program writes some prompts itself, for example when a command in the background ended.
fn typed(row: &Value) -> bool {
    const OWN: [&str; 6] = [
        "task-completed-",
        "subagent-completed-",
        "workflow-completed-",
        "notifications-",
        "goal-summary-",
        "goal-classifier-nudge-",
    ];
    let (meta, prompt) = (&update(row)["_meta"], inner(row)["_meta"]["promptId"].as_str().unwrap_or_default());
    meta["hideFromScrollback"] != true && meta["hostTurn"] != true && !OWN.iter().any(|own| prompt.starts_with(own))
}

/// Without what a copy or a sub-agent begins with: the conversation that it goes on from.
fn words(text: &str) -> String {
    let mut text = text.to_string();
    for tag in ["fork-context", "resume-context"] {
        if let Some((before, rest)) = text.split_once(&format!("<{tag}>"))
            && let Some((_, after)) = rest.split_once(&format!("</{tag}>"))
        {
            text = format!("{before}{}", after.trim_start());
        }
    }
    text
}

/// One row can hold only a part of it.
pub(crate) fn thought(row: &Value) -> Option<&str> {
    let update = update(row);
    update["content"]["text"].as_str().filter(|_| update["sessionUpdate"] == "agent_thought_chunk")
}

/// After `complete` and `join`.
pub(crate) fn events(row: &Value, pass: &mut Pass) -> Vec<Event> {
    let (u, at) = (update(row), row["timestamp"].as_str().unwrap_or_default());
    let text = u["content"]["text"].as_str().unwrap_or_default();
    let mut out = Vec::new();
    match u["sessionUpdate"].as_str() {
        None => return cursor::events(row, &pass.src.calls),
        Some("user_message_chunk") if typed(row) => out.extend(said("user", &words(text), true)),
        Some("agent_message_chunk") => {
            pass.last.answers(at);
            out.extend(said("assistant", text, false));
        }
        Some("turn_completed") => {
            match u["stop_reason"].as_str() {
                Some("cancelled") => pass.last.stops(at, Why::Stopped, None),
                Some("error") => pass.last.stops(at, Why::Error, None),
                // It names no time when it is over.
                Some("rate_limit") => pass.last.stops(at, Why::Credit, None),
                _ => {}
            }
            out.push(Event::Ended(u["elapsed_ms"].as_i64()));
        }
        _ => {}
    }
    out.extend(thought(row).map(|text| Event::Thought(text.into(), None)));
    if let Some(Tool { id, name, input }) = used(row) {
        out.push(Event::Worked);
        out.extend(edited(name, input));
        // Its row comes again with more about the same call.
        let known = pass.src.calls.iter().any(|(call, _)| call == id);
        let commits = input["command"].as_str().is_some_and(can_commit);
        out.extend((commits && !known).then(|| Event::Called(id.into())));
    }
    out.extend(ended(row).map(|end| Event::Returned { id: end.id.into(), output: end.output }));
    out
}

/// The first row can lack the input.
fn used(row: &Value) -> Option<Tool<'_>> {
    let u = update(row);
    let first = u["sessionUpdate"] == "tool_call";
    if !first && (u["sessionUpdate"] != "tool_call_update" || !u["rawInput"].is_object()) {
        return None;
    }
    let input = &u["rawInput"];
    let named = u["_meta"]["x.ai/tool"]["name"].as_str().or(u["title"].as_str());
    // It has had more than one name.
    let name = if input["subagent_type"].is_string() { "task" } else { named.unwrap_or("a tool") };
    Some(Tool { id: u["toolCallId"].as_str().unwrap_or_default(), name, input })
}

pub(crate) fn command(row: &Value) -> Option<(&str, &str)> {
    used(row).and_then(|tool| Some((tool.id, tool.input["command"].as_str()?)))
}

/// Those of version 2 have no ids that count.
pub(crate) fn tools(row: &Value) -> impl Iterator<Item = Tool<'_>> {
    cursor::tools(row).map(|tool| Tool { id: "", ..tool }).chain(used(row))
}

pub(crate) struct End<'a> {
    pub id: &'a str,
    pub failed: bool,
    pub output: String,
}

/// Only version 1 says it.
pub(crate) fn ended(row: &Value) -> Option<End<'_>> {
    let u = update(row);
    let over = u["sessionUpdate"] == "tool_call_update" && matches!(u["status"].as_str(), Some("completed" | "failed"));
    let failed = u["status"] == "failed" || u["rawOutput"]["exit_code"].as_i64().is_some_and(|code| code != 0);
    let parts = u["content"].as_array().into_iter().flatten().filter_map(|part| part["content"]["text"].as_str());
    let output = parts.collect::<Vec<_>>().join("\n");
    u["toolCallId"].as_str().filter(|_| over).map(|id| End { id, failed, output })
}

/// How many tools a sub-agent of version 1 waits for after this row, or None once it ended.
pub(crate) fn running(row: &Value, before: Option<u32>) -> Option<u32> {
    match update(row)["sessionUpdate"].as_str() {
        Some("user_message_chunk") => Some(0),
        Some("turn_completed") => None,
        Some("tool_call") => Some(before.unwrap_or(0) + 1),
        _ if ended(row).is_some() => before.map(|n| n.saturating_sub(1)),
        _ => before,
    }
}

#[cfg(test)]
mod tests;
