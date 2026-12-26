//! The rows of Codex.

use super::{Event, calls, returned, said, texts, with_pictures};
use crate::ingest::files::{Agent, open};
use crate::ingest::{Pass, Res};
use crate::steps::{thought, thought_id};
use crate::store::Source;
use crate::turns::{Rights, Turn, Why};
use regex::{Regex, bytes};
use serde_json::Value;
use std::io::{BufRead, Read};
use std::path::Path;
use std::sync::LazyLock;

pub(in crate::ingest) fn codex_events(row: &Value, pass: &mut Pass) -> Vec<Event> {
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
                Some("task_started" | "turn_started") => {
                    (pass.turn, pass.last.started) = (p["started_at"].as_i64(), at.into())
                }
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
                    let full =
                        limits.iter().filter(|limit| limit["used_percent"].as_f64().is_some_and(|used| used >= 100.));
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
            // What another agent wrote to this one. Codex can encrypt it.
            Some("agent_message") if pass.subagent => {
                out.extend(texts(&p["content"]).filter_map(|text| said("user", text, false)));
            }
            Some("custom_tool_call" | "function_call") => {
                out.push(Event::Worked);
                let input = p["input"].as_str().or(p["arguments"].as_str()).unwrap_or_default();
                out.extend(patched(&unescape_patch(input)).map(Event::Edited));
                out.extend(calls(row).map(|(id, _)| Event::Called(id.to_string())));
            }
            Some("custom_tool_call_output" | "function_call_output") => {
                out.extend(returned(&p["call_id"], &p["output"]))
            }
            _ => {}
        },
        _ => {}
    }
    out
}

/// How the last turn went, from the part of a transcript that was read when nobody kept it.
pub(in crate::ingest) fn codex_turns(path: &Path, end: u64) -> Res<Turn> {
    static TURNS: LazyLock<bytes::Regex> = LazyLock::new(|| {
        bytes::Regex::new(r#""(?:turn_context|(?:task|turn)_(?:started|complete)|turn_aborted|token_count)""#)
            .expect("a valid pattern")
    });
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
    let credit = error["codex_error_info"]
        .as_str()
        .is_some_and(|kind| kind == "usage_limit_exceeded" || kind.ends_with("_spend_limit_exceeded"));
    let until = pass.last.full.filter(|_| credit);
    pass.last.stops(at, if credit { Why::Credit } else { Why::Error }, until);
}

/// Whether Codex imported this thread from Claude Code and, if so, whether the original still exists.
pub(in crate::ingest) fn imported(path: &Path, thread: &str) -> Option<bool> {
    let list = path.ancestors().nth(5)?.join("external_agent_session_imports.json");
    let list: Value = serde_json::from_str(&std::fs::read_to_string(list).ok()?).ok()?;
    let record = list["records"].as_array()?.iter().find(|r| r["imported_thread_id"] == thread)?;
    Some(record["source_path"].as_str().is_some_and(|p| Path::new(p).exists()))
}

/// The files a patch in Codex's format changes.
pub(crate) fn patched(patch: &str) -> impl Iterator<Item = String> + '_ {
    static PATCH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\*\*\* (?:Add|Update|Delete) File: ([^\n"]+)"#).expect("a valid pattern"));
    PATCH.captures_iter(patch).map(|c| c[1].trim().to_string())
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
