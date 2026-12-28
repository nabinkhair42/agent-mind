//! What a session wrote into its files, taken from its transcript: for a session whose folder is gone, or whose changes
//! git no longer tells apart. It knows only what went through the agent's own tools, not what a command changed.

use crate::error::Res;
use crate::ingest::{Agent, open, unescape_patch};
use crate::steps::{copilot_end, exits_badly, file, texts, transcripts};
use regex::bytes::Regex;
use rusqlite::{Connection, Result, params};
use serde_json::Value;
use std::collections::HashSet;
use std::io::BufRead;
use std::sync::LazyLock;

/// In bytes, of all files together.
const MOST: usize = 32 << 20;

#[derive(Clone, PartialEq, Debug)]
pub struct Edited {
    /// As `Wrote::read` was told to name it.
    pub path: String,
    pub what: What,
}

#[derive(Clone, PartialEq, Debug)]
pub enum What {
    Whole(String),
    /// The places that it changed: what stood there, and what stands there now.
    Parts(Vec<(String, String)>),
    Deleted,
}

/// So that no other rows are parsed.
static TOOLS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#""(?:tool_use|tool_result|(?:custom_tool|function)_call(?:_output)?|tool\.execution_(?:start|complete))""#,
    )
    .expect("a valid pattern")
});

/// With the agents that the sessions started.
pub struct Wrote(Vec<String>);

/// `sessions` with the oldest first, because a later edit goes on from an earlier one.
pub fn wrote(conn: &Connection, sessions: &[String]) -> Result<Wrote> {
    let mut paths = Vec::new();
    for session in sessions {
        paths.extend(transcripts(conn, session)?.0.into_iter().rev());
        let id = session.strip_prefix("session:").unwrap_or(session);
        let mut agents = conn.prepare_cached(
            "SELECT id FROM node WHERE kind = 'subagent' AND substr(id, 1, length(?1)) = ?1 ORDER BY at",
        )?;
        let agents = agents
            .query_map(params![format!("subagent:{id}/")], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>>>()?;
        for agent in agents {
            paths.extend(transcripts(conn, &agent)?.0.into_iter().next().filter(|path| !paths.contains(path)));
        }
    }
    Ok(Wrote(paths))
}

enum Act {
    Write(String),
    Change { old: String, new: String, all: bool },
    Delete,
}

struct Use {
    id: String,
    path: String,
    act: Act,
}

impl Wrote {
    /// Reads the transcripts, which can take a while. Without what the agent tried and failed to change. Claude Code,
    /// Cline, Codex and Copilot say it; the others name only the file.
    // shortcut: an agent that ran beside its session comes after it, order both by their times if edits to the same file
    // are seen to come out wrong.
    /// `name` gives a file one name, because an agent can call the same one by its whole path and by a part of it.
    pub fn read(&self, name: impl Fn(&str) -> String) -> Res<Vec<Edited>> {
        let mut files: Vec<Edited> = Vec::new();
        let mut room = MOST;
        // Another account goes on in a copy, and so does Codex after an edit: it begins with all that was before.
        let mut before = HashSet::new();
        for path in &self.0 {
            let (mut acts, mut failed) = (Vec::new(), HashSet::new());
            let agent = Agent::of_source(path);
            let Some(path) =
                file(path).filter(|_| matches!(agent, Agent::Claude | Agent::Cline | Agent::Codex | Agent::Copilot))
            else {
                continue;
            };
            let (mut rows, mut line) = (open(&path, 0)?, Vec::new());
            while rows.read_until(b'\n', &mut line)? > 0 {
                if !TOOLS.is_match(&line) {
                    line.clear();
                    continue;
                }
                // Half a row is still being written.
                let row: Value = serde_json::from_slice(&line).unwrap_or_default();
                failures(agent, &row, &mut failed);
                for one in acts_of(agent, &row) {
                    let size = match &one.act {
                        Act::Write(text) => text.len(),
                        Act::Change { old, new, .. } => old.len() + new.len(),
                        Act::Delete => 0,
                    };
                    if size <= room {
                        room -= size;
                        acts.push(one);
                    }
                }
                line.clear();
            }
            let mut now = Vec::new();
            for Use { id, path, act } in acts.into_iter().filter(|one| !failed.contains(&one.id)) {
                let call = (id, path);
                if before.contains(&call) {
                    continue;
                }
                let path = name(&call.1);
                now.extend(Some(call).filter(|(id, _)| !id.is_empty()));
                match files.iter_mut().find(|known| known.path == path) {
                    Some(known) => known.what.take(act),
                    None => {
                        let mut what = What::Parts(Vec::new());
                        what.take(act);
                        files.push(Edited { path, what });
                    }
                }
            }
            before.extend(now);
        }
        files.retain(|file| !matches!(&file.what, What::Parts(parts) if parts.is_empty()));
        Ok(files)
    }
}

impl What {
    fn take(&mut self, act: Act) {
        match (act, &mut *self) {
            (Act::Write(text), _) => *self = Self::Whole(text),
            (Act::Delete, _) => *self = Self::Deleted,
            (Act::Change { old, new, all }, Self::Whole(text)) => {
                *text = if all { text.replace(&old, &new) } else { text.replacen(&old, &new, 1) }
            }
            (Act::Change { old, new, .. }, Self::Parts(parts)) => {
                // It changed again what it wrote before.
                match parts.iter_mut().find(|(_, text)| !old.is_empty() && text.contains(&old)) {
                    Some((_, text)) => *text = text.replacen(&old, &new, 1),
                    None => parts.push((old, new)),
                }
                parts.retain(|(old, new)| old != new);
            }
            (Act::Change { old, new, .. }, Self::Deleted) => *self = Self::Parts(vec![(old, new)]),
        }
    }
}

fn failures(agent: Agent, row: &Value, failed: &mut HashSet<String>) {
    match agent {
        Agent::Claude | Agent::Cline => {
            let results = row["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|part| part["type"] == "tool_result" && part["is_error"] == true);
            failed.extend(results.filter_map(|part| part["tool_use_id"].as_str().map(String::from)));
        }
        Agent::Codex => {
            let p = &row["payload"];
            let bad = matches!(p["type"].as_str(), Some("function_call_output" | "custom_tool_call_output")) && {
                let said = texts(&p["output"]);
                exits_badly(&said) || said.contains("verification failed")
            };
            failed.extend(p["call_id"].as_str().filter(|_| bad).map(String::from));
        }
        _ => {
            let d = &row["data"];
            let bad = row["type"] == "tool.execution_complete" && copilot_end(d).0;
            failed.extend(d["toolCallId"].as_str().filter(|_| bad).map(String::from));
        }
    }
}

fn acts_of(agent: Agent, row: &Value) -> Vec<Use> {
    let mut out = Vec::new();
    match agent {
        Agent::Claude | Agent::Cline => {
            for part in
                row["message"]["content"].as_array().into_iter().flatten().filter(|part| part["type"] == "tool_use")
            {
                named(part["name"].as_str(), part["id"].as_str(), &part["input"], &mut out);
            }
        }
        Agent::Codex => {
            let p = &row["payload"];
            if matches!(p["type"].as_str(), Some("function_call" | "custom_tool_call")) {
                let input = p["input"].as_str().or(p["arguments"].as_str()).unwrap_or_default();
                patch(&unescape_patch(input), p["call_id"].as_str().unwrap_or_default(), &mut out);
            }
        }
        _ => {
            let d = &row["data"];
            if row["type"] == "tool.execution_start" {
                named(d["toolName"].as_str(), d["toolCallId"].as_str(), &d["arguments"], &mut out);
            }
        }
    }
    out
}

/// Claude Code and Copilot name the same things in two ways.
fn named(tool: Option<&str>, id: Option<&str>, input: &Value, out: &mut Vec<Use>) {
    let field = |of: &Value, names: &[&str]| names.iter().find_map(|name| of[*name].as_str()).map(String::from);
    let id = id.unwrap_or_default().to_string();
    if let Some(text) = input.as_str().or(input["input"].as_str()).filter(|text| text.contains("*** Begin Patch")) {
        return patch(&unescape_patch(text), &id, out);
    }
    let Some(path) = field(input, &["file_path", "path"]) else { return };
    match tool.unwrap_or_default().to_ascii_lowercase().replace('_', "").as_str() {
        "write" | "create" => {
            out.extend(field(input, &["content", "file_text"]).map(|text| Use { id, path, act: Act::Write(text) }))
        }
        "edit" | "multiedit" | "strreplace" => {
            let one = |of: &Value| {
                Some(Act::Change {
                    old: field(of, &["old_string", "old_str"])?,
                    new: field(of, &["new_string", "new_str"])?,
                    all: of["replace_all"] == true,
                })
            };
            let many = input["edits"].as_array().into_iter().flatten();
            out.extend(one(input).into_iter().chain(many.filter_map(one)).map(|act| Use {
                id: id.clone(),
                path: path.clone(),
                act,
            }));
        }
        _ => {}
    }
}

fn patch(text: &str, id: &str, out: &mut Vec<Use>) {
    let Some((_, text)) = text.split_once("*** Begin Patch") else { return };
    // A file that also gets a new name is known by the old one, as in `patched`.
    let text = text.split("*** End Patch").next().unwrap_or_default().replace("\n*** Move to: ", "\n@@ ");
    for part in text.split("\n*** ").skip(1) {
        let (head, body) = part.split_once('\n').unwrap_or((part, ""));
        let Some((kind, path)) = head.split_once(" File: ") else { continue };
        let mut put = |act| out.push(Use { id: id.to_string(), path: path.trim().to_string(), act });
        let side = |lines: &str, skip: char| {
            lines
                .lines()
                .filter(|line| !line.starts_with(skip))
                .map(|line| line.get(1..).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\n")
        };
        match kind {
            "Add" => put(Act::Write(side(body, '-') + "\n")),
            "Delete" => put(Act::Delete),
            "Update" => {
                // The first line of a place can follow the mark without one of its own.
                for place in format!("\n{body}")
                    .split("\n@@")
                    .filter(|place| place.lines().any(|line| line.starts_with(['+', '-'])))
                {
                    let lines = place.split_once('\n').map_or("", |(_, lines)| lines);
                    put(Act::Change { old: side(lines, '+'), new: side(lines, '-'), all: false });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
