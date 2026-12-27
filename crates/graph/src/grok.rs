//! Sessions of Grok Build's command line, in two forms. Version 2 has Cursor's transcripts in a folder of its own, so
//! `crate::cursor` reads its rows. Version 1 writes down what it tells over the Agent Client Protocol. The reader was never
//! tried with a real Grok Build: it knows what `docs/agents.md` lists, and leaves out everything else.

use crate::cursor::{self, Tool};
use crate::ingest::{Event, Pass, can_commit, iso, said};
use crate::kiro::{Beside, name};
use crate::models::Choice;
use crate::steps::{Kind, tool};
use crate::turns::Why;
use regex::bytes::Regex;
use rusqlite::{Result, Transaction};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The transcript of version 1, in `sessions/<folder>/<id>`.
const LOG: &str = "updates.jsonl";

/// Where version 1 has its sessions.
pub(crate) fn sessions(home: &Path) -> PathBuf {
    home.join("sessions")
}

/// The folders with transcripts of version 2.
pub(crate) fn logs(home: &Path) -> Vec<PathBuf> {
    cursor::logs(&home.join("agent-host")).collect()
}

/// `depth` counts the folders below `sessions`, or below `agent-transcripts`.
pub(crate) fn wanted_file(path: &Path, depth: u8) -> bool {
    if name(path, 0) == LOG { depth == 2 } else { cursor::wanted_file(path, depth) }
}

/// Whether a transcript is one of Grok Build's, from its path in the form of any system.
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

/// What a file of JSON says. It is written anew each time, so it can be caught half written. Then what is known stays.
fn read(path: &Path) -> Value {
    std::fs::read(path).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// The session that started a sub-agent, for the sub-agent's transcript. In version 1 it lies beside all others.
pub(crate) fn parent(path: &Path) -> Option<String> {
    if !first_version(path) {
        return cursor::parent(path);
    }
    let (mut about, mut lead) = (read(&path.with_file_name("summary.json")), None);
    // One can start others.
    for _ in 0..5 {
        let helper = about["session_kind"].as_str().is_some_and(|kind| kind.starts_with("subagent"));
        let Some(id) = about["parent_session_id"].as_str().filter(|id| helper && !id.contains(['/', '\\', ':'])) else {
            break;
        };
        lead = Some(id.to_string());
        about = read(&path.parent()?.with_file_name(id).join("summary.json"));
    }
    lead
}

/// What version 2 keeps about a session: `agent-host/sessions/<id>`.
fn folder(path: &Path, id: &str) -> PathBuf {
    let projects = path.ancestors().find(|folder| folder.ends_with("projects")).unwrap_or(path);
    projects.with_file_name("sessions").join(id)
}

/// The files beside a transcript that say more than its rows. A change of one of them is something new too.
pub(crate) fn besides(path: &Path) -> Vec<PathBuf> {
    if first_version(path) {
        return vec![path.with_file_name("summary.json")];
    }
    let folder = folder(path, &session_id(path));
    vec![folder.join("meta.json"), folder.join("usage.json")]
}

/// What no row says: the title, the folder and the model of a session. The rows of version 2 have no times either.
pub(crate) fn beside(tx: &Transaction, path: &Path, modified: i64, pass: &mut Pass) -> Result<(Beside, Choice)> {
    if first_version(path) {
        let about = read(&path.with_file_name("summary.json"));
        let title = about["generated_title"].as_str().or(about["session_summary"].as_str());
        let beside = Beside::of(tx, &json!({"title": title, "cwd": about["info"]["cwd"]}), modified, pass)?;
        return Ok((beside, Choice::new(about["current_model_id"].as_str(), about["reasoning_effort"].as_str())));
    }
    let id = parent(path).unwrap_or_else(|| pass.src.session.clone());
    let about = read(&folder(path, &id).join("meta.json"));
    let known = json!({"title": about["title"], "workspacePaths": about["workspacePaths"], "createdAt": about["createdAtMs"], "updated_at": about["updatedAtMs"]});
    let mut beside = Beside::of(tx, &known, modified, pass)?;
    beside.until = Some(beside.changed.clone());
    let turns = turns(path);
    // The turns of a sub-agent stand there too.
    let last = turns.iter().rev().find(|turn| !turn["turnId"].as_str().is_some_and(|id| id.starts_with("usage:")));
    Ok((beside, Choice::new(last.and_then(|turn| turn["primaryModelId"].as_str()), None)))
}

/// What each turn of version 2 used, those of its sub-agents too.
pub(crate) fn turns(path: &Path) -> Vec<Value> {
    if first_version(path) {
        return Vec::new();
    }
    match read(&folder(path, &session_id(path)).join("usage.json"))["turns"].take() {
        Value::Array(turns) => turns,
        _ => Vec::new(),
    }
}

/// Cheap check, as for the other agents.
pub(crate) fn wanted(line: &[u8]) -> bool {
    static ROWS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""role"\s*:|"sessionUpdate"\s*:\s*"(?:(?:user_message|agent_message|agent_thought)_chunk|tool_call|tool_call_update|turn_completed)""#).expect("a valid pattern")
    });
    ROWS.is_match(line)
}

/// What a row of version 1 tells, and what stands beside that. The oldest rows lack the outer part.
fn inner(row: &Value) -> &Value {
    row.get("params").unwrap_or(row)
}

pub(crate) fn update(row: &Value) -> &Value {
    &inner(row)["update"]
}

/// How many tokens stood in the window at this row.
pub(crate) fn window(row: &Value) -> Option<i64> {
    inner(row)["_meta"]["totalTokens"].as_i64()
}

/// In milliseconds since 1970.
pub(crate) fn at(row: &Value) -> Option<i64> {
    inner(row)["_meta"]["agentTimestampMs"].as_i64().or(row["timestamp"].as_i64().map(|at| at.saturating_mul(1000)))
}

/// Gives a row its time as the graph writes it.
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
    /// The text so far.
    text: String,
    last: Value,
}

/// Whether two rows are parts of one message.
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
pub(crate) fn resume(pass: &mut Pass, tail: &[u8]) {
    let (mut start, mut rows) = (pass.src.offset, Vec::<(u64, Value)>::new());
    for line in tail.split_inclusive(|b| *b == b'\n').rev() {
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
    rows.iter_mut().rev().for_each(|(start, row)| join(pass, *start, row));
    pass.key = None;
}

/// Whether a prompt is the person's. The program writes some itself, for example when a command in the background ended.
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

/// What the agent thought in one row, which can be a part of it.
pub(crate) fn thought(row: &Value) -> Option<&str> {
    let update = update(row);
    update["content"]["text"].as_str().filter(|_| update["sessionUpdate"] == "agent_thought_chunk")
}

/// The rows of both versions, after `complete` and `join`.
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
                _ => {}
            }
            out.push(Event::Ended(u["elapsed_ms"].as_i64()));
        }
        _ => {}
    }
    out.extend(thought(row).map(|text| Event::Thought(text.into(), None)));
    if let Some(Tool { id, name, input }) = used(row) {
        out.push(Event::Worked);
        if let (Kind::Changed, files) = tool(name, input) {
            out.extend(files.split(", ").filter(|file| !file.is_empty()).map(|file| Event::Edited(file.into())));
        }
        // Its row comes again with more about the same call.
        let known = pass.src.calls.iter().any(|(call, _)| call == id);
        let commits = input["command"].as_str().is_some_and(can_commit);
        out.extend((commits && !known).then(|| Event::Called(id.into())));
    }
    out.extend(ended(row).map(|end| Event::Returned { id: end.id.into(), output: end.output }));
    out
}

/// The tool that a row of version 1 is about. The first row can lack the input.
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

/// The command in one row of version 1, with its id.
pub(crate) fn command(row: &Value) -> Option<(&str, &str)> {
    used(row).and_then(|tool| Some((tool.id, tool.input["command"].as_str()?)))
}

/// The tools that one row of either version says were used. Those of version 2 have no ids that count.
pub(crate) fn tools(row: &Value) -> impl Iterator<Item = Tool<'_>> {
    cursor::tools(row).map(|tool| Tool { id: "", ..tool }).chain(used(row))
}

/// How a tool ended.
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
