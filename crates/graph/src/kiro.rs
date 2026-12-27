//! Kiro's sessions, which its editor and its command line write in two forms. Neither is documented, and the reader was
//! never tried with a real Kiro: it knows what `docs/agents.md` lists, and leaves out everything else.

use crate::cursor::Tool;
use crate::grok::End;
use crate::ingest::{Agent, Event, Pass, calls, iso, said, said_in, texts};
use crate::secrets::clean;
use crate::steps::thought;
use crate::store::clip;
use crate::subagents::Subagent;
use regex::bytes::Regex;
use rusqlite::{OptionalExtension, Result, Transaction};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The transcript of the editor and of version 3 of the command line, in a folder named after the session.
const LOG: &str = "messages.jsonl";
/// Beside it, a transcript for each sub-agent.
const HELPERS: &str = "sub-executions";
/// The key of a sub-agent's first message, which is not in its own transcript.
pub(crate) const PROMPT: &str = "prompt";
/// The tool with which a sub-agent gives its answer.
pub(crate) const ANSWER: &str = "subagent_response";
/// The folder of version 2, the older engine of the command line, with `<id>.jsonl` and `<id>.json` for each session.
const CLI: &str = "cli";

/// The name of a file, or of the folder `n` above it.
pub(crate) fn name(path: &Path, n: usize) -> String {
    path.ancestors().nth(n).and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned()
}

/// `depth` counts the folders below `sessions`.
pub(crate) fn wanted_file(path: &Path, depth: u8) -> bool {
    let (file, top) = (name(path, 0), name(path, depth.into()));
    let hash = top != CLI && !top.starts_with('.');
    match depth {
        1 => top == CLI && file.ends_with(".jsonl"),
        2 => hash && file == LOG && name(path, 1).starts_with("sess_"),
        3 => hash && file.ends_with(".jsonl") && parent(path).is_some_and(|session| session.starts_with("sess_")),
        _ => false,
    }
}

/// Whether a transcript is one of Kiro's, from its path in the form of any system.
pub(crate) fn owns(path: &str) -> bool {
    let mut parts = path.rsplit(['/', '\\']);
    let mut next = || parts.next().unwrap_or_default();
    let (file, folder, above) = (next(), next(), next());
    (file == LOG && folder.starts_with("sess_")) || folder == HELPERS || (folder == CLI && above == "sessions")
}

/// The session that started a sub-agent, for the sub-agent's transcript.
pub(crate) fn parent(path: &Path) -> Option<String> {
    (name(path, 1) == HELPERS).then(|| name(path, 2))
}

pub(crate) fn session_id(path: &Path) -> String {
    if name(path, 0) == LOG {
        name(path, 1)
    } else {
        path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
    }
}

/// Where the sub-agents of a session are.
pub(crate) fn helpers(path: &Path) -> PathBuf {
    path.with_file_name(HELPERS)
}

/// The file with the title and the folder of a session, which no row names.
pub(crate) fn header(path: &Path) -> PathBuf {
    match path.parent() {
        Some(folder) if parent(path).is_some() => folder.with_file_name("session.json"),
        _ if name(path, 0) == LOG => path.with_file_name("session.json"),
        _ => path.with_extension("json"),
    }
}

/// What the file beside a transcript says, and the times it stands in for: version 2 only notes when a prompt was sent.
/// Cursor's transcripts lack the same, see `crate::cursor`.
pub(crate) struct Beside {
    /// When the last message was said.
    pub said: String,
    created: String,
    /// When version 2 last wrote the file, after a turn.
    updated: String,
    /// When each turn of version 2 ended.
    ends: Vec<String>,
    /// When the transcript last changed.
    pub changed: String,
    /// Up to when a command can have made its commits, where that is not the time of the row that shows its end.
    pub until: Option<String>,
}

impl Beside {
    /// Also gives the session its title and folder. `modified` is in nanoseconds since 1970.
    pub fn read(tx: &Transaction, path: &Path, modified: i64, pass: &mut Pass) -> Result<Self> {
        // It is written anew each time, so it can be caught half written. Then what is known stays.
        let about: Value =
            std::fs::read(header(path)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        Self::of(tx, &about, modified, pass)
    }

    pub fn of(tx: &Transaction, about: &Value, modified: i64, pass: &mut Pass) -> Result<Self> {
        // It is about the session, also beside the transcript of a sub-agent.
        let title = clean(about["title"].as_str().filter(|_| !pass.subagent).unwrap_or_default());
        if let Some(line) = title.lines().map(str::trim).find(|line| !line.is_empty()) {
            pass.src.title = clip(line, 80);
        }
        if pass.src.cwd.is_empty() {
            pass.src.cwd = about["workspacePaths"][0].as_str().or(about["cwd"].as_str()).unwrap_or_default().into();
        }
        let turns = &about["session_state"]["conversation_metadata"]["user_turn_metadatas"];
        let said = if pass.src.offset == 0 {
            String::new()
        } else {
            tx.query_row(
                "SELECT coalesce(max(at), '') FROM edge WHERE dst = ?1 AND rel = 'said_in'",
                [pass.owner()],
                |r| r.get(0),
            )?
        };
        let created = if pass.subagent { &Value::Null } else { about.get("createdAt").unwrap_or(&about["created_at"]) };
        Ok(Self {
            said,
            created: iso(tx, created)?,
            updated: iso(tx, &about["updated_at"])?,
            ends: turns
                .as_array()
                .into_iter()
                .flatten()
                .map(|turn| iso(tx, &turn["end_timestamp"]))
                .collect::<Result<_>>()?,
            changed: iso(tx, &Value::from(modified / 1_000_000))?,
            until: None,
        })
    }

    /// When a row was written.
    pub fn time(&mut self, tx: &Transaction, row: &Value) -> Result<String> {
        let mut at = iso(tx, &row["timestamp"])?;
        if at.is_empty() {
            at = iso(tx, &row["data"]["meta"]["timestamp"])?;
        }
        if row["kind"] == "ToolResults" && at.is_empty() {
            // The end of the turn, or now while it goes on. It must not be too early, or quiet commits are missed.
            let end = self.ends.iter().find(|end| !end.is_empty() && **end >= self.said);
            return Ok(end.unwrap_or(&self.changed).clone());
        }
        if at.is_empty() {
            // An answer stands at the time of its prompt, so that the next prompt always comes after it.
            at = [&self.said, &self.created, &self.changed]
                .into_iter()
                .find(|at| !at.is_empty())
                .cloned()
                .unwrap_or_default();
        }
        if !matches!(row["payload"]["type"].as_str(), Some("tool_call" | "tool_result"))
            && row["payload"]["operationType"] != "Reasoning"
            && row["kind"] != "ToolResults"
        {
            self.said = at.clone();
        }
        Ok(at)
    }

    /// When the session last did something, where `at` is the time of the last row read. That is empty when only this file
    /// changed: a new title comes without a row. Stays empty for a session that is not in the graph.
    pub fn latest(&self, tx: &Transaction, session: &str, mut at: String) -> Result<String> {
        if at.is_empty() {
            at = tx
                .query_row("SELECT at FROM node WHERE id = ?1", [session], |r| r.get(0))
                .optional()?
                .unwrap_or_default();
        }
        Ok(if at.is_empty() { at } else { at.max(self.updated.clone()) })
    }
}

/// Cheap check, as for the other agents.
pub(crate) fn wanted(line: &[u8]) -> bool {
    static ROWS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""type"\s*:\s*"(?:user|assistant|tool_call|tool_result|sub_agent_start|sub_agent_complete)"|"kind"\s*:\s*"(?:Prompt|AssistantMessage|ToolResults)""#).expect("a valid pattern")
    });
    ROWS.is_match(line)
}

/// A row in the transcript of a session that starts one of its sub-agents, or says that it is over. The transcript of the
/// sub-agent itself lacks its prompt.
pub(crate) fn starts(tx: &Transaction, pass: &mut Pass, row: &Value) -> Result<()> {
    let p = &row["payload"];
    let (Some(kind @ ("sub_agent_start" | "sub_agent_complete")), Some(id)) =
        (p["type"].as_str(), p["subSessionId"].as_str().filter(|id| !id.contains(['/', ':'])))
    else {
        return Ok(());
    };
    let at = iso(tx, &row["timestamp"])?;
    pass.turns_to(tx, Some(id.into()))?;
    let new = Subagent::new(pass.lead(), id, None);
    let agent = pass.agent.get_or_insert(new);
    agent.seen(&at);
    agent.running = (kind == "sub_agent_start").then_some(0);
    if kind == "sub_agent_start" {
        agent.role = p["subAgentName"].as_str().unwrap_or_default().into();
        // No place in the transcript of the sub-agent, so its first steps are those from the beginning on.
        said_in(tx, pass, "user", p["prompt"].as_str().unwrap_or_default().trim(), &at, PROMPT)?;
    }
    pass.turns_to(tx, None)
}

/// `{"timestamp", "payload": {"type", …}}` rows, and `{"kind", "data"}` rows from version 2.
pub(crate) fn events(row: &Value) -> Vec<Event> {
    let (mut out, p) = (Vec::new(), &row["payload"]);
    out.extend(thought(Agent::Kiro, row).map(|(text, ms)| Event::Thought(text, ms)));
    let edited = |file: &Value| file.as_str().map(|file| Event::Edited(file.into()));
    match p["type"].as_str() {
        Some("user") => out.extend(texts(&p["content"]).filter_map(|text| said("user", text, true))),
        // Others are its thinking, see `thought`, and the summary that stands in for a long conversation.
        Some("assistant") if matches!(p["operationType"].as_str(), None | Some("Say" | "Print")) => {
            out.extend(texts(&p["content"]).filter_map(|text| said("assistant", text, false)));
        }
        Some("tool_call") => match p["toolName"].as_str() {
            Some("fs_write" | "fs_append" | "str_replace") => out.extend(edited(&p["args"]["path"])),
            Some("delete_file") => out.extend(edited(&p["args"]["targetFile"])),
            Some(ANSWER) => out.extend(p["args"]["response"].as_str().and_then(|text| said("assistant", text, false))),
            _ => {}
        },
        _ => {}
    }
    let written = || parts(row, "text").filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n");
    match row["kind"].as_str() {
        Some("Prompt") => out.extend(said("user", &written(), true)),
        Some("AssistantMessage") => {
            out.extend(said("assistant", &written(), false));
            let writes =
                parts(row, "toolUse").filter(|tool| matches!(tool["name"].as_str(), Some("write" | "fs_write")));
            out.extend(writes.filter_map(|tool| edited(&tool["input"]["path"])));
        }
        _ => {}
    }
    out.extend(ended(row).map(|end| Event::Returned { id: end.id.into(), output: end.output }));
    out.extend(tools(row).next().map(|_| Event::Worked));
    out.extend(calls(row).map(|(id, _)| Event::Called(id.into())));
    out
}

/// The parts of one kind in a row of version 2.
fn parts<'a>(row: &'a Value, kind: &'static str) -> impl Iterator<Item = &'a Value> {
    row["data"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(move |part| part["kind"] == kind)
        .map(|part| &part["data"])
}

/// The tools that one row says were used.
pub(crate) fn tools(row: &Value) -> impl Iterator<Item = Tool<'_>> {
    fn used<'a>(id: &'a Value, name: &'a str, input: &'a Value) -> Tool<'a> {
        Tool { id: id.as_str().unwrap_or_default(), name, input }
    }
    let p = &row["payload"];
    let one = p["toolName"]
        .as_str()
        .filter(|name| p["type"] == "tool_call" && *name != ANSWER)
        .map(|name| used(&p["toolCallId"], name, &p["args"]));
    let one = one.or_else(|| (p["type"] == "sub_agent_start").then(|| used(&p["subSessionId"], "subagent", p)));
    let older = parts(row, "toolUse");
    one.into_iter()
        .chain(older.filter_map(|tool| Some(used(&tool["toolUseId"], tool["name"].as_str()?, &tool["input"]))))
}

/// The tools that one row says are over, and what came back.
pub(crate) fn ended(row: &Value) -> impl Iterator<Item = End<'_>> {
    let p = &row["payload"];
    let printed = |output: &Value| texts(output).collect::<Vec<_>>().join("\n");
    let one = match p["type"].as_str() {
        Some("tool_result") => {
            p["toolCallId"].as_str().map(|id| End { id, failed: p["success"] == false, output: printed(&p["content"]) })
        }
        Some("sub_agent_complete") => p["subSessionId"].as_str().map(|id| {
            let failed = p["status"] == "error";
            End { id, failed, output: printed(&p[if failed { "errorMessage" } else { "response" }]) }
        }),
        _ => None,
    };
    one.into_iter().chain(parts(row, "toolResult").filter_map(|result| {
        let printed = result["content"].as_array().into_iter().flatten().map(|part| &part["data"]);
        let printed: Vec<&str> = printed.filter_map(|data| data.as_str().or(data["stdout"].as_str())).collect();
        Some(End { id: result["toolUseId"].as_str()?, failed: false, output: printed.join("\n") })
    }))
}

/// The commands in one row, with their ids.
pub(crate) fn commands(row: &Value) -> impl Iterator<Item = (&str, &str)> {
    let p = &row["payload"];
    let one = p["toolCallId"].as_str().zip(p["args"]["command"].as_str());
    one.into_iter().chain(
        parts(row, "toolUse").filter_map(|tool| tool["toolUseId"].as_str().zip(tool["input"]["command"].as_str())),
    )
}

#[cfg(test)]
mod tests;
