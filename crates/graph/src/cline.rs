//! Cline's sessions, from the files of its command line, its desktop app and the new code of its extension. The format is
//! read from Cline's public source, see `docs/agents.md`, and was never tried with a real Cline.
//!
//! A conversation is one JSON document that is written anew after every step. `open` gives it as rows in the form of Claude
//! Code's transcripts, one for each message. A document that only grew begins with the same rows, so the reader goes on
//! where it stopped, as with any other transcript.

use crate::ingest::{Event, Pass, claude_events, iso};
use crate::kiro::{Beside, name};
use crate::live;
use crate::steps::{Kind, tool};
use regex::{Captures, Regex};
use rusqlite::{Result, Transaction};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, BufRead, Cursor, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// `sessions/<id>/<id>.messages.json`, and `sessions/<id>/<its own id>.messages.json` for a sub-agent.
const END: &str = ".messages.json";

/// `depth` counts the folders below `sessions`.
pub(crate) fn wanted_file(path: &Path, depth: u8) -> bool {
    let id = |name: &str| !name.is_empty() && !name.contains(':');
    depth == 1 && name(path, 0).strip_suffix(END).is_some_and(id) && id(&name(path, 1))
}

pub fn owns(path: &str) -> bool {
    path.ends_with(END)
}

pub(crate) fn session_id(path: &Path) -> String {
    name(path, 0).trim_end_matches(END).into()
}

/// The session that started a sub-agent, for the sub-agent's transcript.
pub(crate) fn parent(path: &Path) -> Option<String> {
    Some(name(path, 1)).filter(|session| *session != session_id(path))
}

/// The file with the title, the folder and the state of a session.
pub fn manifest(path: &Path) -> PathBuf {
    path.with_file_name(format!("{}.json", name(path, 1)))
}

/// It is written anew each time too, so it can be caught half written. Then what is known stays.
fn about(path: &Path) -> Value {
    std::fs::read(manifest(path)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

/// What no message says: the title and the folder of a session, and what a member of a team is.
pub(crate) fn beside(tx: &Transaction, path: &Path, pass: &mut Pass) -> Result<()> {
    let about = about(path);
    let title = &about["metadata"]["title"];
    Beside::of(tx, &json!({"title": title, "cwd": about["cwd"]}), 0, pass)?;
    match &mut pass.agent {
        // `<agent>__<task>`
        Some(agent) => agent.role = session_id(path).split_once("__").map_or("", |(role, _)| role).into(),
        // It can change without a message.
        None if title.is_string() => pass.names.push(pass.src.title.clone()),
        None => {}
    }
    Ok(())
}

/// The text of a conversation as rows, from `offset` on. None for a transcript of another agent.
// shortcut: all of it is read and parsed after each step, look for what is new if sessions of many MB get slow.
pub(crate) fn open(path: &Path, offset: u64) -> io::Result<Option<Box<dyn BufRead>>> {
    if !owns(&path.to_string_lossy()) {
        return Ok(None);
    }
    // Half a document is damaged until the rest is there.
    let document: Value =
        serde_json::from_slice(&std::fs::read(path)?).map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
    // Cline can import sessions of agents that AgentMind reads itself. Only what was said since is Cline's.
    let since = if document["origin"]["mode"] == "import" {
        let at = &about(path)["metadata"]["importedFrom"]["importedAt"];
        at.as_str().and_then(live::seconds).map_or(i64::MAX, |at| at * 1000)
    } else {
        0
    };
    let mut parts = HashMap::new();
    let rows = document["messages"].as_array().into_iter().flatten();
    let rows = rows.filter(|message| since == 0 || message["ts"].as_i64().is_some_and(|at| at >= since));
    let text: String = rows.filter_map(|message| row(message, &mut parts)).map(|row| format!("{row}\n")).collect();
    let mut text = Cursor::new(text.into_bytes());
    text.set_position(offset);
    Ok(Some(Box::new(text)))
}

/// One message as a row of Claude Code. `parts` has how many steps each call of a tool became. None for what Cline wrote to
/// itself.
fn row(message: &Value, parts: &mut HashMap<String, usize>) -> Option<Value> {
    const OWN: [&str; 9] = [
        "auto_compaction",
        "compaction",
        "compaction_budget_emergency",
        "compaction_summary",
        "completion_reminder",
        "loop_detection_notice",
        "manual_compaction",
        "mistake_stop_notice",
        "recovery_notice",
    ];
    let (about, shown) = (&message["metadata"], message["metadata"]["displayRole"].as_str());
    if about["kind"].as_str().is_some_and(|kind| OWN.contains(&kind)) || matches!(shown, Some("status" | "system")) {
        return None;
    }
    let person = message["role"] == "user";
    let text = json!([{"type": "text", "text": message["content"]}]);
    let content = message["content"].as_array().or(text.as_array()).into_iter().flatten();
    let mut now = Vec::new();
    for part in content {
        match part["type"].as_str() {
            Some("text") if person => {
                let words = words(part["text"].as_str().unwrap_or_default());
                now.extend((!words.is_empty()).then(|| json!({"type": "text", "text": words})));
            }
            Some("text") => now.push(json!({"type": "text", "text": part["text"]})),
            Some("image") if person => now.push(json!({"type": "image", "source": {"data": part["data"]}})),
            Some("thinking" | "redacted_thinking") => {
                now.push(json!({"type": "thinking", "thinking": part["thinking"]}));
            }
            // The answer of a run without a window. It ends the turn.
            Some("tool_use") if part["name"] == "submit_and_exit" => {
                parts.insert(part["id"].as_str().unwrap_or_default().into(), 0);
                now.push(json!({"type": "text", "text": part["input"]["summary"]}));
            }
            Some("tool_use") => now.extend(uses(part, parts)),
            Some("tool_result") => now.extend(results(part, parts)),
            _ => {}
        }
    }
    if now.is_empty() && person {
        return None;
    }
    let at = message["ts"].as_i64();
    let ends = !now.iter().any(|part| part["type"] == "tool_use");
    let mut row = json!({
        "type": if person { "user" } else { "assistant" },
        "timestamp": at.and_then(live::written),
        "message": {"content": now},
    });
    if person {
        row["origin"] = json!({"kind": "human"});
        return Some(row);
    }
    let n = |name: &str| message["metrics"][name].as_i64().unwrap_or_default();
    let (input, read, written, output) =
        (n("inputTokens"), n("cacheReadTokens"), n("cacheWriteTokens"), n("outputTokens"));
    // The id of a message can be another one each time. A copy of a session keeps the times.
    row["message"]["id"] = format!("{}-{output}", at.unwrap_or_default()).into();
    row["message"]["model"] = message["modelInfo"]["id"].clone();
    row["message"]["stop_reason"] = if ends { "end_turn" } else { "tool_use" }.into();
    // Cline counts the cache as a part of the input.
    row["message"]["usage"] = json!({"input_tokens": input.saturating_sub(read).saturating_sub(written).max(0),
        "cache_read_input_tokens": read, "cache_creation_input_tokens": written, "output_tokens": output});
    row["cost"] = message["metrics"]["cost"].clone();
    row["isApiErrorMessage"] = (shown == Some("error")).into();
    Some(row)
}

/// What a person typed, without what Cline puts around it. Empty when Cline wrote it itself.
fn words(text: &str) -> String {
    static TAGS: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        ["mode_notice", "user_input", "user_command"].map(|tag| {
            Regex::new(&format!(r#"(?s)<{tag}\b(?:[^>]*?\bslash="([^"]+)")?[^>]*>(.*?)</{tag}>"#))
                .expect("a valid pattern")
        })
    });
    let [notice, input, command] = &*TAGS;
    let text = notice.replace_all(text, "");
    let text = input.replace_all(&text, |found: &Captures| found[2].to_string());
    let text = command.replace_all(&text, |found: &Captures| match found.get(1) {
        Some(slash) => format!("/{} {}", slash.as_str(), &found[2]),
        None => found[2].to_string(),
    });
    let text = text.trim();
    let own = text.starts_with("[TASK RESUMPTION]")
        || text == "The user approved switching to act mode. Continue with the approved plan now.";
    if own { String::new() } else { text.into() }
}

/// The id of one of the steps that a call became.
fn numbered(id: &str, n: usize) -> String {
    if n == 0 { id.into() } else { format!("{id}.{n}") }
}

/// One call can run several commands or read several files. Each becomes a step, by the name that Claude Code's tool has.
fn uses(part: &Value, parts: &mut HashMap<String, usize>) -> Vec<Value> {
    let (id, tool, input) = (part["id"].as_str().unwrap_or_default(), part["name"].as_str(), &part["input"]);
    // A model may give one without a list, or the list alone.
    let each = |names: &[&str]| {
        let list = names.iter().map(|name| &input[*name]).find(|list| !list.is_null()).unwrap_or(input);
        list.as_array().map_or_else(|| vec![list], |list| list.iter().collect())
    };
    let field = |one: &Value, names: &[&str]| {
        one.as_str().or_else(|| names.iter().find_map(|name| one[*name].as_str())).unwrap_or_default().to_string()
    };
    let mut steps: Vec<(&str, Value)> = match tool.unwrap_or_default() {
        "run_commands" => each(&["commands", "cmd"])
            .into_iter()
            .map(|one| {
                let args = one["args"].as_array().into_iter().flatten().filter_map(Value::as_str);
                let whole: Vec<_> = std::iter::once(&*field(one, &["command"])).chain(args).map(String::from).collect();
                ("Bash", json!({"command": whole.join(" ")}))
            })
            .collect(),
        "read_files" => each(&["files", "file_paths", "paths"])
            .into_iter()
            .map(|one| ("Read", json!({"file_path": field(one, &["path", "file_path", "filePath"])})))
            .collect(),
        "search_codebase" => {
            each(&["queries"]).into_iter().map(|one| ("Grep", json!({"pattern": field(one, &[])}))).collect()
        }
        "fetch_web_content" => {
            each(&["requests"]).into_iter().map(|one| ("WebFetch", json!({"url": field(one, &["url"])}))).collect()
        }
        // shortcut: what goes in by the number of a line has no place in `edits`, count lines if that ever looks wrong.
        "editor" => {
            let (path, new) = (&input["path"], &input["new_text"]);
            let old = input["old_text"].as_str().filter(|old| !old.is_empty());
            vec![if old.is_some() || !input["insert_line"].is_null() {
                ("Edit", json!({"file_path": path, "old_string": old.unwrap_or_default(), "new_string": new}))
            } else {
                ("Write", json!({"file_path": path, "content": new}))
            }]
        }
        "skills" => vec![("Skill", input.clone())],
        "ask_question" => vec![("AskUserQuestion", json!({"questions": [input]}))],
        _ => Vec::new(),
    };
    if steps.is_empty() {
        steps.push((tool.unwrap_or("a tool"), input.clone()));
    }
    parts.insert(id.into(), steps.len());
    let steps = steps.into_iter().enumerate();
    steps
        .map(|(n, (name, input))| json!({"type": "tool_use", "id": numbered(id, n), "name": name, "input": input}))
        .collect()
}

/// What came back from the steps of one call: a list of `{"query", "result", "success", "error"}`, or only one of these as a
/// text, or anything else as it is.
fn results(part: &Value, parts: &HashMap<String, usize>) -> Vec<Value> {
    let (id, content) = (part["tool_use_id"].as_str().unwrap_or_default(), &part["content"]);
    let object = content.as_str().and_then(|text| serde_json::from_str::<Value>(text).ok()).filter(Value::is_object);
    let one = object.as_ref().map(std::slice::from_ref);
    let known: Vec<&Value> = one.or(content.as_array().map(Vec::as_slice)).unwrap_or_default().iter().collect();
    let known = if known.iter().all(|one| one["success"].is_boolean()) { known } else { Vec::new() };
    let back = |n: usize| match known.get(n).or(known.last()) {
        Some(one) => {
            let texts = [&one["result"], &one["error"]].into_iter().filter_map(Value::as_str);
            let text = texts.filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
            (if one["result"].is_array() { one["result"].clone() } else { text.into() }, one["success"] == false)
        }
        // A sub-agent gives its answer as `text`, with numbers beside it.
        None => (object.as_ref().and_then(|object| object.get("text")).unwrap_or(content).clone(), false),
    };
    let each = 0..parts.get(id).copied().unwrap_or(1);
    each.map(|n| {
        let (content, failed) = back(n);
        let failed = failed || part["is_error"] == true;
        json!({"type": "tool_result", "tool_use_id": numbered(id, n), "content": content, "is_error": failed})
    })
    .collect()
}

/// The rows of `open`.
pub(crate) fn events(row: &Value, pass: &mut Pass) -> Vec<Event> {
    let mut out = claude_events(row, pass);
    // Claude Code has no such tool.
    let patches =
        row["message"]["content"].as_array().into_iter().flatten().filter(|part| part["name"] == "apply_patch");
    for patch in patches {
        if let (Kind::Changed, files) = tool("apply_patch", &patch["input"]) {
            out.extend(files.split(", ").filter(|file| !file.is_empty()).map(|file| Event::Edited(file.into())));
        }
    }
    out
}

/// The file of a sub-agent is there from its start, but Cline fills it only at the end. Until then this is all that tells
/// when it began.
pub(crate) fn seen(tx: &Transaction, modified: i64, pass: &mut Pass) -> Result<()> {
    if let Some(agent) = pass.agent.as_mut().filter(|_| pass.src.offset == 0) {
        agent.seen(&iso(tx, &(modified / 1_000_000).into())?);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
