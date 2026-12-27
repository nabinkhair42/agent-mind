//! What an agent thought, as each one writes it.

use super::texts;
use crate::grok;
use crate::ingest::Agent;
use serde_json::Value;

/// What an agent thought in one row of its transcript, or in one part of an OpenCode message, and for how many
/// milliseconds. The text is empty when the agent keeps it to itself. None where it did not think.
pub fn thought(agent: Agent, row: &Value) -> Option<(String, Option<i64>)> {
    fn parts(list: &Value) -> impl Iterator<Item = &Value> {
        list.as_array().into_iter().flatten()
    }
    fn texts(list: &Value, name: &str) -> String {
        let texts = parts(list).filter_map(|part| part[name].as_str()).map(str::trim).filter(|text| !text.is_empty());
        texts.collect::<Vec<_>>().join("\n\n")
    }
    let lasted = |from: &Value, to: &Value| Some((to.as_f64()? - from.as_f64()?) as i64);
    match agent {
        Agent::Claude | Agent::Cline if row["type"] == "assistant" => {
            let content = &row["message"]["content"];
            let thinks =
                parts(content).any(|part| matches!(part["type"].as_str(), Some("thinking" | "redacted_thinking")));
            thinks.then(|| (texts(content, "thinking"), row["thinkingDurationMs"].as_i64()))
        }
        Agent::Codex => {
            let p = &row["payload"];
            match (row["type"].as_str(), p["type"].as_str()) {
                (Some("response_item"), Some("reasoning")) => {
                    let summary = texts(&p["summary"], "text");
                    Some((if summary.is_empty() { texts(&p["content"], "text") } else { summary }, None))
                }
                // Written right before the row with the text, and only here is the time.
                (Some("event_msg"), Some("item_completed")) if p["item"]["type"] == "Reasoning" => {
                    Some((String::new(), lasted(&p["started_at_ms"], &p["completed_at_ms"])))
                }
                _ => None,
            }
        }
        Agent::Copilot if row["type"] == "assistant.message" => {
            Some((row["data"]["reasoningText"].as_str()?.trim().into(), None))
        }
        // Google does not document this field. Several programs that read real transcripts name it.
        Agent::Antigravity if row["type"] == "PLANNER_RESPONSE" => {
            Some((row["thinking"].as_str()?.trim().into(), None))
        }
        Agent::Kiro => {
            let p = &row["payload"];
            (p["type"] == "assistant" && p["operationType"] == "Reasoning")
                .then(|| (self::texts(&p["content"]).trim().into(), None))
        }
        Agent::OpenCode if row["type"] == "reasoning" => {
            let time = &row["time"];
            // The second pair is version 1.
            let ms = lasted(&time["created"], &time["completed"]).or_else(|| lasted(&time["start"], &time["end"]));
            Some((row["text"].as_str().unwrap_or_default().trim().into(), ms))
        }
        // One thought can have several rows, so it keeps the spaces at its ends.
        Agent::Grok => Some((grok::thought(row)?.into(), None)),
        _ => None,
    }
}

/// The id of a thought that an agent writes in two rows.
pub(crate) fn thought_id(row: &Value) -> Option<&str> {
    let p = &row["payload"];
    p["item"]["id"].as_str().or(p["id"].as_str())
}

/// Splits off the title that some agents put before a thought, as `**Title**` on a line of its own.
pub fn titled(text: &str) -> (&str, &str) {
    match text.trim_start().strip_prefix("**").and_then(|text| text.split_once("**")) {
        Some((title, rest))
            if !title.trim().is_empty()
                && !title.contains(['*', '\n'])
                && (rest.is_empty() || rest.starts_with(['\n', '\r'])) =>
        {
            (title.trim(), rest.trim_start())
        }
        _ => ("", text),
    }
}
