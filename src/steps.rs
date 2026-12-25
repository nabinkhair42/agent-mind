//! What an agent did between two messages, and when its turns ended. The graph keeps only what the closed line of a
//! conversation shows, in tables of this computer alone that no search reads. The rest stays in the agent's transcript
//! and is read there when somebody opens the line.

use crate::ingest::{Agent, Ingester, can_commit, open, patched, unescape_patch};
use crate::cursor;
use crate::kiro;
use crate::opencode;
use crate::pictures;
use crate::secrets::clean;
use crate::store::{Store, clean_body, clip, put_edge, put_node};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, Result, Transaction, TransactionBehavior, params, params_from_iter, types::Value as SqlValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::BufRead;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

type Res<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Kind {
    Thought,
    Ran,
    Read,
    Searched,
    /// Several files read and searches in a row, as one step. Only the window makes these.
    Looked,
    Changed,
    /// Started an agent.
    Asked,
    /// Any other tool.
    Used,
    Committed,
}

/// One thing an agent did. Its texts went through the secret filter.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Step {
    pub kind: Kind,
    /// The title of a thought, which can be empty, or what `tool` says, or what a commit says.
    pub text: String,
    /// What a thought says, as Markdown, the last lines of a failed step, or the short hash of a commit.
    pub more: String,
    /// How long it took, in milliseconds, when that is known.
    pub ms: Option<i64>,
    pub failed: bool,
    /// The agent's own id of it, by which `Record::output` finds the rest. Empty when there is none.
    #[serde(default)]
    pub id: String,
}

/// The whole of one step, read when somebody opens it. It went through the secret filter.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    /// The whole command, what it looked for, or the task of an agent. Empty for any other tool.
    pub asked: String,
    /// The last lines of what came back. None when the record does not have it.
    pub text: Option<String>,
    /// How many lines stood before those.
    pub cut: usize,
}

impl Step {
    pub fn new(kind: Kind, text: &str) -> Self {
        Self { kind, text: text.into(), more: String::new(), ms: None, failed: false, id: String::new() }
    }

    /// Whether it opens to what came back. A changed file opens its diff instead, and a file that was read is in the project.
    pub fn opens(&self) -> bool {
        !self.id.is_empty() && returns(self.kind)
    }
}

fn returns(kind: Kind) -> bool {
    matches!(kind, Kind::Ran | Kind::Searched | Kind::Asked | Kind::Used)
}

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
        Agent::Claude if row["type"] == "assistant" => {
            let content = &row["message"]["content"];
            let thinks = parts(content).any(|part| matches!(part["type"].as_str(), Some("thinking" | "redacted_thinking")));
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
        Agent::Copilot if row["type"] == "assistant.message" && !row["agentId"].is_string() => {
            Some((row["data"]["reasoningText"].as_str()?.trim().into(), None))
        }
        // Google does not document this field. Several programs that read real transcripts name it.
        Agent::Antigravity if row["type"] == "PLANNER_RESPONSE" => Some((row["thinking"].as_str()?.trim().into(), None)),
        Agent::Kiro => {
            let p = &row["payload"];
            (p["type"] == "assistant" && p["operationType"] == "Reasoning").then(|| (self::texts(&p["content"]).trim().into(), None))
        }
        Agent::OpenCode if row["type"] == "reasoning" => {
            let time = &row["time"];
            // The second pair is version 1.
            let ms = lasted(&time["created"], &time["completed"]).or_else(|| lasted(&time["start"], &time["end"]));
            Some((row["text"].as_str().unwrap_or_default().trim().into(), ms))
        }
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
        Some((title, rest)) if !title.trim().is_empty() && !title.contains(['*', '\n']) && (rest.is_empty() || rest.starts_with(['\n', '\r'])) => {
            (title.trim(), rest.trim_start())
        }
        _ => ("", text),
    }
}

/// Longest time that is believed. A clock that was corrected can say anything.
const LONGEST: i64 = 7 * 86_400_000;

/// Notes that `owner`, a session or a sub-agent, thought. What it thought stays in the transcript, except for the title.
pub(crate) fn put_thought(tx: &Transaction, owner: &str, key: &str, at: &str, (text, ms): (&str, Option<i64>)) -> Result<()> {
    let ms = ms.filter(|ms| (0..LONGEST).contains(ms));
    if text.is_empty() && ms.is_none() {
        return Ok(());
    }
    let (title, more) = titled(text);
    tx.prepare_cached(
        "INSERT INTO thought(owner, key, at, title, ms, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(owner, key) DO UPDATE SET at = max(at, excluded.at), title = iif(excluded.title = '', title, excluded.title),
           ms = coalesce(excluded.ms, ms), text = max(text, excluded.text)",
    )?
    .execute(params![owner, key, at, clip(&clean(title), 80), ms, !more.trim().is_empty()])?;
    Ok(())
}

/// Notes the end of a turn. Without `ms` this is only the last answer so far: it counts from the question, and a later end
/// after the same question takes its place.
pub(crate) fn end_turn(tx: &Transaction, owner: &str, at: &str, ms: Option<i64>) -> Result<()> {
    if at.is_empty() {
        return Ok(());
    }
    let exact = ms.is_some();
    let said = "FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user'";
    let ms = match ms {
        Some(ms) => {
            // The answers of this turn, which were its end until now.
            tx.prepare_cached("DELETE FROM turn_time WHERE owner = ?1 AND ended <= ?2 AND ended >= strftime('%Y-%m-%dT%H:%M:%fZ', ?2, (-?3 / 1000.0) || ' seconds')")?
                .execute(params![owner, at, ms])?;
            Some(ms)
        }
        None => {
            tx.prepare_cached(&format!(
                "DELETE FROM turn_time WHERE owner = ?1 AND NOT exact AND ended < ?2
                   AND ended >= coalesce((SELECT e.at {said} AND e.at <= ?2 ORDER BY e.at DESC LIMIT 1), '')"
            ))?
            .execute([owner, at])?;
            let before: Option<String> =
                tx.prepare_cached("SELECT max(ended) FROM turn_time WHERE owner = ?1 AND ended < ?2")?.query_row([owner, at], |r| r.get(0))?;
            let asked: Vec<i64> = tx
                .prepare_cached(&format!(
                    "SELECT CAST(round((julianday(?2) - julianday(e.at)) * 86400000) AS INTEGER) {said}
                     AND e.at > ?3 AND e.at <= ?2 AND julianday(?2) IS NOT NULL AND julianday(e.at) IS NOT NULL ORDER BY e.at LIMIT 2"
                ))?
                .query_map([owner, at, before.as_deref().unwrap_or_default()], |r| r.get(0))?
                .collect::<Result<_>>()?;
            // Before the first known end there can be turns that were read when the graph knew no ends.
            asked.first().copied().filter(|_| before.is_some() || asked.len() == 1)
        }
    };
    let ms = ms.filter(|ms| (0..LONGEST).contains(ms));
    tx.prepare_cached("INSERT OR REPLACE INTO turn_time(owner, ended, ms, exact) VALUES (?1, ?2, ?3, ?4)")?.execute(params![owner, at, ms, exact])?;
    Ok(())
}

/// Notes that `owner` used a tool, so that the closed line can be there. What it did stays in the transcript.
pub(crate) fn put_worked(tx: &Transaction, owner: &str, at: &str) -> Result<()> {
    tx.prepare_cached("INSERT OR IGNORE INTO worked(owner, at) VALUES (?1, ?2)")?.execute([owner, at]).map(drop)
}

/// Before a transcript that was rewritten is read again.
pub(crate) fn forget(tx: &Transaction, owner: &str) -> Result<()> {
    for table in ["thought", "turn_time", "worked"] {
        tx.execute(&format!("DELETE FROM {table} WHERE owner = ?1"), [owner])?;
    }
    Ok(())
}

/// The part of a transcript after one message, up to and with the next one. The two are named by their keys, which say
/// where they stand.
pub struct Stretch {
    agent: Agent,
    path: String,
    /// The folder of the session.
    cwd: String,
    /// Empty before the first message.
    from: String,
    to: String,
    helper: bool,
}

/// The part that belongs to the message with this row number. None when it was not read on this computer.
pub fn stretch(conn: &Connection, message: i64) -> Result<Option<Stretch>> {
    let found: Option<(String, String, String)> = conn
        .prepare_cached("SELECT n.id, e.dst, e.at FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' WHERE n.rowid = ?1")?
        .query_row([message], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((id, owner, at)) = found else { return Ok(None) };
    let before: Option<String> = conn
        .prepare_cached(
            "SELECT n.id FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND e.at <= ?2
               AND (e.at < ?2 OR n.rowid < ?3) ORDER BY e.at DESC, n.rowid DESC LIMIT 1",
        )?
        .query_row(params![owner, at, message], |r| r.get(0))
        .optional()?;
    let key = |id: &str| id.rsplit(':').next().unwrap_or_default().to_string();
    let (path, helper) = transcript(conn, &owner)?;
    let Some(path) = path else { return Ok(None) };
    let cwd = conn.query_row("SELECT cwd FROM source WHERE path = ?1", [&path], |r| r.get(0))?;
    let from = before.as_deref().map(key).unwrap_or_default();
    Ok(Some(Stretch { agent: Agent::of_source(&path), path, cwd, from, to: key(&id), helper }))
}

/// The transcript of a session or a sub-agent as `source` names it, when it was read on this computer, and whether it is
/// that of a sub-agent. For OpenCode it is `<its database>#<the session>`.
pub fn transcript(conn: &Connection, owner: &str) -> Result<(Option<String>, bool)> {
    // A sub-agent is `<its session>/<its own id>`.
    let (lead, own) = match owner.strip_prefix("subagent:").and_then(|id| id.split_once('/')) {
        Some(ids) => ids,
        None => ("", owner.strip_prefix("session:").unwrap_or(owner)),
    };
    // The reader keeps the end of a long name, see `session_id`.
    let short = own.get(own.len().saturating_sub(36)..).unwrap_or(own);
    let paths: Vec<String> = conn
        .prepare_cached("SELECT path FROM source WHERE session IN (?1, ?2) ORDER BY modified DESC")?
        .query_map([own, short], |r| r.get(0))?
        .collect::<Result<_>>()?;
    let path = paths.into_iter().find(|path| path.contains(lead) || path.ends_with(&format!("#{own}")));
    Ok((path, !lead.is_empty()))
}

/// The file of a transcript. Codex compresses old ones.
pub fn file(path: &str) -> Option<PathBuf> {
    [path.into(), format!("{path}.zst")].into_iter().map(PathBuf::from).find(|path| path.exists())
}

/// A transcript that was read before the graph noted thoughts, steps, turns and the pictures of a person.
pub struct Unnoted {
    path: String,
    owner: String,
}

/// What is missing of a session or a sub-agent. None when nothing is, or when its transcript is not on this computer.
pub fn unnoted(conn: &Connection, owner: &str) -> Result<Option<Unnoted>> {
    let Some(path) = transcript(conn, owner)?.0 else { return Ok(None) };
    let old: bool = conn.prepare_cached("SELECT NOT noted FROM source WHERE path = ?1")?.query_row([&path], |r| r.get(0))?;
    Ok(old.then(|| Unnoted { path, owner: owner.into() }))
}

/// The notes of one transcript, in a graph of their own in memory.
pub struct Notes(Unnoted, Store);

impl Unnoted {
    /// Reads the whole transcript with the usual reader, which can take a while. The real graph is not touched, so nothing
    /// can be in it twice. None when the transcript is gone.
    pub fn read(self) -> Res<Option<Notes>> {
        let mut store = Store::open(Path::new(":memory:"))?;
        let mut ingester = Ingester::new();
        ingester.only_notes = true;
        let agent = Agent::of_source(&self.path);
        let found = if agent == Agent::OpenCode {
            let Some((db, id)) = self.path.rsplit_once('#') else { return Ok(None) };
            let Some(db) = opencode::Database::open(Path::new(db))? else { return Ok(None) };
            match db.sessions.iter().find(|session| session.id == id) {
                Some(session) => db.read(&mut ingester, &mut store, session)?,
                None => false,
            }
        } else {
            match file(&self.path) {
                Some(file) => ingester.file(&mut store, agent, &file)?,
                None => false,
            }
        };
        Ok(found.then_some(Notes(self, store)))
    }
}

impl Notes {
    /// Puts them into the graph. False when the transcript was read there in the meantime: then the next try does it.
    pub fn save(self, store: &mut Store) -> Result<bool> {
        let Notes(Unnoted { path, owner }, notes) = self;
        let read: i64 = notes.conn.query_row("SELECT offset FROM source", [], |r| r.get(0))?;
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute("UPDATE source SET noted = 1 WHERE path = ?1 AND NOT noted AND offset <= ?2", params![path, read])? == 0 {
            return Ok(false);
        }
        for (table, columns) in [("thought", "owner, key, at, title, ms, text"), ("worked", "owner, at"), ("turn_time", "owner, ended, ms, exact")] {
            let count = columns.split(", ").count();
            let marks = vec!["?"; count].join(", ");
            let mut put = tx.prepare(&format!("INSERT OR REPLACE INTO {table}({columns}) VALUES ({marks})"))?;
            let mut rows = notes.conn.prepare(&format!("SELECT {columns} FROM {table} WHERE owner = ?1"))?;
            let mut rows = rows.query([&owner])?;
            while let Some(row) = rows.next()? {
                let values = (0..count).map(|ix| row.get::<_, SqlValue>(ix)).collect::<Result<Vec<_>>>()?;
                put.execute(params_from_iter(values))?;
            }
        }
        let mut sent = notes.conn.prepare("SELECT id, kind, label, body, at FROM node WHERE kind IN ('message', 'submessage') AND label = 'user' AND body <> ''")?;
        let mut sent = sent.query([])?;
        while let Some(row) = sent.next()? {
            let [id, kind, who, body, at] = [row.get::<_, String>(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?];
            let count = pictures::split(&body).0;
            if count > 0 {
                let known: Option<String> = tx.query_row("SELECT body FROM node WHERE id = ?1", [&id], |r| r.get(0)).optional()?;
                put_node(&tx, &id, &kind, &who, &pictures::signed(count, pictures::split(known.as_deref().unwrap_or(&body)).1), &at)?;
                put_edge(&tx, &id, "said_in", &owner, &at)?;
            }
        }
        tx.commit()?;
        Ok(true)
    }
}

impl Stretch {
    /// Reads it, which can take a while. None when the transcript is gone or was rewritten.
    pub fn steps(&self) -> Res<Option<Vec<Step>>> {
        let mut found = Found { helper: self.helper, ..Found::default() };
        let there = if self.agent == Agent::OpenCode { self.parts(&mut found)? } else { self.rows(&mut found)? };
        let mut steps = found.steps();
        // Agents name a file that they read by its whole path. One that they changed has the name that the graph knows.
        for step in steps.iter_mut().filter(|step| step.kind == Kind::Read) {
            step.text = inside(&step.text, &self.cwd).into();
        }
        Ok(there.then_some(steps))
    }

    fn parts(&self, found: &mut Found) -> Res<bool> {
        let Some((db, session)) = self.path.rsplit_once('#') else { return Ok(false) };
        let Some(messages) = opencode::between(Path::new(db), session, &self.from, &self.to)? else { return Ok(false) };
        messages.iter().for_each(|part| found.take(self.agent, part));
        Ok(true)
    }

    fn rows(&self, found: &mut Found) -> Res<bool> {
        let Some(path) = file(&self.path) else { return Ok(false) };
        // `<where the row starts>.<which text in it>`, except for Antigravity, whose steps have numbers.
        let start = |key: &str| key.split_once('.').and_then(|(row, _)| row.parse::<u64>().ok());
        let (from, to) = (start(&self.from), start(&self.to));
        let mut next = from.unwrap_or_default();
        let (mut reader, mut line) = (open(&path, next)?, Vec::new());
        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 {
                return Ok(false);
            }
            let place = next;
            next += line.len() as u64;
            if to.is_some_and(|to| place > to) {
                return Ok(false);
            }
            let row: Value = serde_json::from_str(&String::from_utf8_lossy(&line)).unwrap_or_default();
            let number = row["step_index"].as_i64().filter(|_| to.is_none()).map(|n| format!("s{n}"));
            if number.as_ref() == Some(&self.from) {
                *found = Found { helper: self.helper, ..Found::default() };
                continue;
            }
            if from != Some(place) {
                found.take(self.agent, &row);
            }
            if to == Some(place) || number.as_ref() == Some(&self.to) {
                return Ok(true);
            }
        }
    }
}

/// The transcript of a session or a sub-agent, to look up one step in it.
pub struct Record {
    agent: Agent,
    path: String,
}

/// None when it was not read on this computer.
pub fn record(conn: &Connection, owner: &str) -> Result<Option<Record>> {
    Ok(transcript(conn, owner)?.0.map(|path| Record { agent: Agent::of_source(&path), path }))
}

impl Record {
    /// What came back from the step with this id. None when the transcript or the step is gone, or when it is not a step
    /// that opens: a file that the agent read is never given out this way.
    // shortcut: it looks through the whole transcript, begin near the message if one of many hundred MB takes too long.
    pub fn output(&self, id: &str) -> Res<Option<Output>> {
        let Some(path) = file(&self.path).filter(|_| !id.is_empty()) else { return Ok(None) };
        let (mut reader, mut line) = (open(&path, 0)?, Vec::new());
        let (mut asked, mut back): (Option<(Kind, String)>, Option<String>) = (None, None);
        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            let text = String::from_utf8_lossy(&line);
            if !text.contains(id) {
                continue;
            }
            let row: Value = serde_json::from_str(&text).unwrap_or_default();
            let mut over = false;
            match self.agent {
                Agent::Claude => {
                    for part in row["message"]["content"].as_array().into_iter().flatten() {
                        if part["type"] == "tool_use" && part["id"] == id {
                            asked = Some(tool(part["name"].as_str().unwrap_or_default(), &part["input"]));
                        } else if part["type"] == "tool_result" && part["tool_use_id"] == id {
                            (back, over) = (Some(texts(&part["content"])), true);
                        }
                    }
                }
                Agent::Codex => {
                    let (p, item) = (&row["payload"], &row["payload"]["item"]);
                    match p["type"].as_str() {
                        Some("function_call" | "custom_tool_call") if p["call_id"] == id => {
                            asked = Some(tool(p["name"].as_str().unwrap_or_default(), if p["input"].is_null() { &p["arguments"] } else { &p["input"] }));
                        }
                        Some("function_call_output" | "custom_tool_call_output") if p["call_id"] == id => back = Some(without_head(&texts(&p["output"])).into()),
                        // It says better what the step was.
                        Some("item_completed") if item["id"] == id => {
                            let Some((kind, text, printed)) = codex_item(item) else { continue };
                            let command = item["type"] == "CommandExecution";
                            asked = Some((kind, if command { tool("shell", item).1 } else { text }));
                            let answer = texts(&item["result"]["content"]);
                            let printed = if printed.is_empty() { answer } else { printed.into() };
                            back = Some(printed).filter(|printed| command || !printed.is_empty()).or(back);
                            over = true;
                        }
                        _ => {}
                    }
                }
                Agent::Copilot => {
                    let d = &row["data"];
                    match row["type"].as_str() {
                        Some("tool.execution_start") if d["toolCallId"] == id => asked = Some(tool(d["toolName"].as_str().unwrap_or_default(), &d["arguments"])),
                        Some("tool.execution_complete") if d["toolCallId"] == id => (back, over) = (Some(copilot_end(d).1.into()), true),
                        _ => {}
                    }
                }
                _ => return Ok(None),
            }
            if over {
                break;
            }
        }
        let Some((kind, asked)) = asked.filter(|(kind, _)| returns(*kind)) else { return Ok(None) };
        let asked = if kind == Kind::Used { String::new() } else { clean_body(&asked) };
        let Some(back) = back else { return Ok(Some(Output { asked, ..Output::default() })) };
        if back.len() > LONGEST_OUTPUT {
            return Err("It is too long to show here.".into());
        }
        let (text, cut) = end_of(&back);
        Ok(Some(Output { asked, text: Some(text), cut }))
    }
}

impl Output {
    /// What another computer sent, as far as it is believed here.
    pub fn checked(self) -> Self {
        let (text, cut) = self.text.filter(|text| text.len() <= LONGEST_OUTPUT).map(|text| end_of(&text)).unzip();
        Self { asked: clean_body(&self.asked), text, cut: self.cut.saturating_add(cut.unwrap_or_default()) }
    }
}

/// Codex puts a few lines about a command before what it printed.
fn without_head(output: &str) -> &str {
    output.split_once("Output:\n").filter(|(head, _)| head.contains("Wall time") && head.len() < 300).map_or(output, |(_, printed)| printed)
}

/// What an agent does with one of its tools, and with what: a command, a file as the agent names it, the words
/// it looks for, or the task of an agent it starts. The files of a patch are joined with ", ". Clean it first
/// and put it on one line after that: the filter finds the middle of a key only on lines of its own.
/// Codex writes the input as a text with JSON in it. The text is empty while the input is not known, and only a tool that
/// has no kind of its own is told by its name.
pub fn tool(name: &str, input: &Value) -> (Kind, String) {
    let parsed = input.as_str().and_then(|text| serde_json::from_str::<Value>(text).ok());
    let fields = parsed.as_ref().unwrap_or(input);
    let field = |names: &[&str]| names.iter().find_map(|name| fields[*name].as_str()).unwrap_or_default().to_string();
    let (kind, text) = match name.to_ascii_lowercase().replace(['_', '-'], "").as_str() {
        "bash" | "shell" | "powershell" | "execcommand" | "shellcommand" | "localshell" | "runcommand" | "executebash" => {
            // As a list it is a program and its arguments, mostly a shell and what it runs.
            let list: Vec<&str> = fields["command"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let text = match list[..] {
                [_, flag, command] if flag.starts_with('-') && flag.to_ascii_lowercase().contains('c') => command.into(),
                [] => field(&["command", "cmd", "CommandLine"]),
                _ => list.join(" "),
            };
            (Kind::Ran, text)
        }
        "read" | "readfile" | "view" | "viewfile" | "notebookread" | "webfetch" => {
            (Kind::Read, field(&["file_path", "filePath", "path", "Path", "AbsolutePath", "notebook_path", "url"]))
        }
        "grep" | "glob" | "rg" | "search" | "websearch" | "grepsearch" | "searchweb" => (Kind::Searched, field(&["pattern", "query", "Query", "glob_pattern", "search_term"])),
        "applypatch" | "patch" => {
            let patch = ["patchText", "input", "patch"].iter().find_map(|name| fields[*name].as_str()).or(input.as_str()).unwrap_or_default();
            (Kind::Changed, patched(&unescape_patch(patch)).collect::<Vec<_>>().join(", "))
        }
        "edit" | "multiedit" | "write" | "notebookedit" | "editfile" | "writefile" | "create" | "strreplace" | "fswrite" | "fsappend" | "deletefile" | "delete" | "editnotebook" | "multistrreplace" => {
            (Kind::Changed, field(&["file_path", "filePath", "path", "Path", "notebook_path", "targetFile", "target_file", "target_notebook"]))
        }
        "task" | "agent" | "subagent" | "spawnagent" => (Kind::Asked, field(&["description", "task", "message", "prompt"])),
        "skill" => (Kind::Used, Some(field(&["skill", "name"])).filter(|skill| !skill.is_empty()).map(|skill| format!("the skill {skill}")).unwrap_or_default()),
        _ => (Kind::Used, String::new()),
    };
    // It reads a page and not a file, which only its input says.
    let kind = if text.is_empty() && name.eq_ignore_ascii_case("webfetch") { Kind::Used } else { kind };
    // `mcp__<server>__<tool>` is a tool of another program.
    if text.is_empty() && kind == Kind::Used { (kind, name.trim_start_matches("mcp__").replace("__", " ")) } else { (kind, text) }
}

/// The steps while they are read.
#[derive(Default)]
struct Found {
    steps: Vec<Step>,
    /// Where the steps of a tool call or a thought stand, and when it began, by its id.
    known: HashMap<String, (Range<usize>, String)>,
    /// The transcript is that of a sub-agent of Claude Code, whose rows are all marked as such.
    helper: bool,
    /// Codex named the commands that one script ran, so the script itself is no step.
    unpacked: bool,
}

impl Found {
    fn take(&mut self, agent: Agent, row: &Value) {
        let at = row["timestamp"].as_str().unwrap_or_default();
        let helper = if agent == Agent::Copilot { row["agentId"].is_string() } else { row["isSidechain"] == true };
        if helper && !self.helper {
            return;
        }
        if let Some((more, ms)) = thought(agent, row) {
            self.think(thought_id(row).filter(|_| agent == Agent::Codex), more, ms);
        }
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        match agent {
            Agent::Claude => {
                for part in list(&row["message"]["content"]) {
                    match part["type"].as_str() {
                        Some("tool_use") => drop(self.begin(&part["id"], at, part["name"].as_str(), &part["input"])),
                        Some("tool_result") => self.end(&part["tool_use_id"], at, part["is_error"] == true, texts(&part["content"])),
                        _ => {}
                    }
                }
            }
            Agent::Codex => self.codex(row, at),
            Agent::Copilot => {
                let d = &row["data"];
                match row["type"].as_str() {
                    Some("tool.execution_start") => drop(self.begin(&d["toolCallId"], at, d["toolName"].as_str(), &d["arguments"])),
                    Some("tool.execution_complete") => {
                        let (failed, output) = copilot_end(d);
                        self.end(&d["toolCallId"], at, failed, output.into());
                    }
                    _ => {}
                }
            }
            // Its rows do not say how a tool ended.
            Agent::Antigravity => {
                for call in list(&row["tool_calls"]) {
                    let input = ["args", "parameters", "input"].iter().map(|name| &call[*name]).find(|input| input.is_object());
                    self.begin(&Value::Null, at, call["name"].as_str(), input.unwrap_or(&Value::Null));
                }
            }
            // Whether one failed is known from a single source only, see `docs/agents.md`, and its row comes when it has ended.
            Agent::Kiro => {
                for (name, input) in kiro::tools(row) {
                    self.begin(&Value::Null, at, Some(name), input);
                }
            }
            // Its rows never say what came back.
            Agent::Cursor => {
                for (_, name, input) in cursor::tools(row) {
                    self.begin(&Value::Null, at, Some(name), input);
                }
            }
            Agent::OpenCode if row["type"] == "tool" => {
                let (state, time) = (&row["state"], &row["time"]);
                let range = self.begin(&Value::Null, at, row["name"].as_str().or(row["tool"].as_str()), &state["input"]);
                let code = [&state["metadata"]["exit"], &state["metadata"]["exitCode"]].into_iter().find_map(Value::as_i64);
                let failed = state["status"] == "error" || code.is_some_and(|code| code != 0);
                let output = [&state["error"]["message"], &state["error"], &state["output"]].into_iter().find_map(Value::as_str);
                let began = [&time["ran"], &time["created"], &state["time"]["start"]].into_iter().find_map(Value::as_f64);
                let ended = [&time["completed"], &state["time"]["end"]].into_iter().find_map(Value::as_f64);
                let ms = began.zip(ended).map(|(began, ended)| (ended - began) as i64);
                self.finish(range, failed, output.map_or_else(|| texts(&state["content"]), String::from), ms);
            }
            Agent::OpenCode => {}
        }
    }

    fn codex(&mut self, row: &Value, at: &str) {
        let (p, item) = (&row["payload"], &row["payload"]["item"]);
        match (row["type"].as_str(), p["type"].as_str()) {
            // It only waits for a command that is there already.
            (Some("response_item"), Some("function_call")) if p["name"] == "write_stdin" => {}
            (Some("response_item"), Some("function_call" | "custom_tool_call")) => {
                let input = if p["input"].is_null() { &p["arguments"] } else { &p["input"] };
                self.begin(&p["call_id"], at, p["name"].as_str(), input);
            }
            (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
                let output = texts(&p["output"]);
                self.end(&p["call_id"], at, exits_badly(&output), output);
            }
            (Some("event_msg"), Some("web_search_end")) => drop(self.begin(&Value::Null, at, Some("search"), p)),
            // Newer sessions have a row for each finished step, with its times.
            (Some("event_msg"), Some("item_completed")) => {
                let id = &item["id"];
                let Some((kind, text, output)) = codex_item(item) else { return };
                self.unpacked |= item["type"] == "CommandExecution";
                let range = match id.as_str().and_then(|id| self.known.get(id)) {
                    Some((range, _)) => range.clone(),
                    None => self.push(id, at, kind, &text),
                };
                if let [step] = &mut self.steps[range.clone()] {
                    (step.kind, step.text) = (kind, text);
                }
                let ms = p["completed_at_ms"].as_i64().zip(p["started_at_ms"].as_i64()).map(|(to, from)| to - from);
                self.finish(range, matches!(item["status"].as_str(), Some("failed" | "declined")), output.into(), ms);
            }
            _ => {}
        }
    }

    fn think(&mut self, id: Option<&str>, more: String, ms: Option<i64>) {
        if let Some((range, _)) = id.and_then(|id| self.known.get(id)) {
            let step = &mut self.steps[range.start];
            step.ms = step.ms.or(ms);
            if !more.is_empty() {
                step.more = more;
            }
        } else {
            let range = self.push(&Value::from(id), "", Kind::Thought, "");
            let step = &mut self.steps[range.start];
            (step.more, step.ms) = (more, ms);
        }
    }

    fn begin(&mut self, id: &Value, at: &str, name: Option<&str>, input: &Value) -> Range<usize> {
        let (kind, text) = tool(name.unwrap_or("a tool"), input);
        self.push(id, at, kind, &text)
    }

    /// Every file of a patch is a step of its own.
    fn push(&mut self, id: &Value, at: &str, kind: Kind, text: &str) -> Range<usize> {
        let start = self.steps.len();
        let texts = text.split(if kind == Kind::Changed { ", " } else { "\0" });
        self.steps.extend(texts.map(|text| Step::new(kind, text)));
        let range = start..self.steps.len();
        if let Some(id) = id.as_str() {
            self.steps[range.clone()].iter_mut().for_each(|step| step.id = id.into());
            self.known.insert(id.into(), (range.clone(), at.into()));
        }
        range
    }

    fn end(&mut self, id: &Value, at: &str, failed: bool, output: String) {
        if let Some((range, began)) = id.as_str().and_then(|id| self.known.get(id)).cloned()
            // Else its own row said it better.
            && self.steps[range.clone()].iter().all(|step| step.ms.is_none())
        {
            self.finish(range, failed, output, time_between(&began, at));
        }
    }

    fn finish(&mut self, range: Range<usize>, failed: bool, output: String, ms: Option<i64>) {
        for step in &mut self.steps[range] {
            (step.ms, step.failed) = (ms, failed);
            step.more = if failed { output.clone() } else { String::new() };
        }
    }

    fn steps(self) -> Vec<Step> {
        let script = |step: &Step| self.unpacked && step.kind == Kind::Used && step.text == "exec";
        self.steps.iter().filter(|step| !script(step)).cloned().map(shown).filter(|step| !nothing(step)).collect()
    }
}

/// What one finished item of Codex was, with what, and what it printed.
pub(crate) fn codex_item(item: &Value) -> Option<(Kind, String, &str)> {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    Some(match item["type"].as_str() {
        Some("CommandExecution") => {
            let parsed = list(&item["parsed_cmd"]);
            // What Codex itself takes a command for.
            let (kind, text) = match &parsed[..] {
                [one] if one["type"] == "read" => tool("read", one),
                [one] if one["type"] == "search" => tool("search", one),
                _ => tool("shell", item),
            };
            let command = if text.is_empty() { tool("shell", item) } else { (kind, text) };
            (command.0, command.1, item["aggregated_output"].as_str().unwrap_or_default())
        }
        Some("WebSearch") => (Kind::Searched, item["query"].as_str().unwrap_or_default().into(), ""),
        Some("McpToolCall") => {
            let name = [&item["server"], &item["tool"]].map(|name| name.as_str().unwrap_or_default()).join(" ");
            (Kind::Used, name, item["error"]["message"].as_str().unwrap_or_default())
        }
        Some("CollabAgentToolCall") if item["tool"] == "spawn_agent" => (Kind::Asked, tool("spawn_agent", item).1, ""),
        Some("FileChange") => {
            let files = item["changes"].as_object().into_iter().flat_map(|files| files.keys().cloned()).collect::<Vec<_>>();
            (Kind::Changed, files.join(", "), item["stderr"].as_str().unwrap_or_default())
        }
        _ => return None,
    })
}

/// Older sessions of Codex say the exit code of a command in words.
pub(crate) fn exits_badly(output: &str) -> bool {
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^(?:Exit code:|Process exited with code) (-?\d+)").unwrap());
    CODE.captures(output).is_some_and(|code| &code[1] != "0")
}

/// Whether a tool of Copilot failed, and what it printed.
pub(crate) fn copilot_end(d: &Value) -> (bool, &str) {
    let failed = d["success"] == false || d["shellExecution"]["exitCode"].as_i64().is_some_and(|code| code != 0);
    (failed, d["result"]["content"].as_str().or(d["error"]["message"].as_str()).unwrap_or_default())
}

/// A step as it may be shown.
pub(crate) fn shown(mut step: Step) -> Step {
    if step.kind == Kind::Thought {
        // As a whole, because half a secret is not recognized.
        let more = clean_body(&step.more);
        let (title, rest) = titled(&more);
        (step.text, step.more) = (clip(title, 80), rest.into());
    } else {
        (step.text, step.more) = (clip(&clean(&step.text).split_whitespace().collect::<Vec<_>>().join(" "), 300), last_lines(&step.more));
    }
    step.ms = step.ms.filter(|ms| (0..LONGEST).contains(ms));
    step
}

/// A step that another computer prepared with `shown`, as far as it is believed here.
pub fn checked(step: Step) -> Step {
    let text = clip(&clean(&step.text).split_whitespace().collect::<Vec<_>>().join(" "), 300);
    let id = Some(step.id).filter(|id| id.len() <= 200).unwrap_or_default();
    Step { text, more: clean_body(&step.more), ms: step.ms.filter(|ms| (0..LONGEST).contains(ms)), id, ..step }
}

/// A thought of which nothing is known.
pub(crate) fn nothing(step: &Step) -> bool {
    step.kind == Kind::Thought && step.ms.is_none() && step.text.is_empty() && step.more.is_empty()
}

/// The path of a file as somebody in the folder of the session names it.
pub fn inside<'a>(path: &'a str, folder: &str) -> &'a str {
    path.strip_prefix(folder).and_then(|name| name.strip_prefix(['/', '\\'])).filter(|_| !folder.is_empty()).unwrap_or(path)
}

/// The text of a tool's output, which is either a string or a list of parts.
pub(crate) fn texts(content: &Value) -> String {
    let parts = content.as_array().into_iter().flatten().filter_map(|part| part["text"].as_str());
    content.as_str().into_iter().chain(parts).collect::<Vec<_>>().join("\n")
}

/// The milliseconds between two times such as `2026-01-31T14:05:06.789Z`.
// shortcut: a step that takes longer than a day shows too little, read the dates too if that ever happens.
fn time_between(from: &str, to: &str) -> Option<i64> {
    let in_day = |at: &str| {
        let mut parts = at.split_once('T')?.1.trim_end_matches('Z').split(':');
        let (hours, minutes, seconds) = (parts.next()?.parse::<f64>().ok()?, parts.next()?.parse::<f64>().ok()?, parts.next()?.parse::<f64>().ok()?);
        Some(((hours * 3600. + minutes * 60. + seconds) * 1000.).round() as i64)
    };
    Some((in_day(to)? - in_day(from)?).rem_euclid(86_400_000))
}

/// The longest text that a step printed and that is cleaned, in bytes. It is all or nothing: cleaning only the end could
/// miss a secret that begins before it.
const LONGEST_OUTPUT: usize = 1 << 20;

/// What a step printed, cleaned, without the codes that color it in a terminal.
fn printed(output: &str) -> String {
    static CODES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|</?tool_use_error>").unwrap());
    clean(&CODES.replace_all(output, ""))
}

/// At most 200 lines and 20,000 characters from its end, and how many lines stood before those.
fn end_of(output: &str) -> (String, usize) {
    let output = printed(output);
    // A line that shows progress writes over itself.
    let lines: Vec<&str> = output.trim_end().lines().map(|line| line.trim_end().rsplit('\r').next().unwrap_or_default()).collect();
    let mut left = 20_000;
    let mut kept: Vec<String> = Vec::new();
    for line in lines.iter().rev().take(200) {
        let line = clip(line, 1000);
        let length = line.chars().count() + 1;
        if length > left {
            break;
        }
        left -= length;
        kept.push(line);
    }
    kept.reverse();
    (kept.join("\n"), lines.len() - kept.len())
}

/// The end of what a failed step printed.
fn last_lines(output: &str) -> String {
    if output.is_empty() || output.len() > LONGEST_OUTPUT {
        return String::new();
    }
    let output = printed(output);
    let mut lines: Vec<String> = output.lines().rev().map(str::trim_end).filter(|line| !line.is_empty()).take(8).map(|line| clip(line, 300)).collect();
    lines.reverse();
    lines.join("\n")
}

/// Puts the files and commits that the graph knows into the steps of a transcript. `files` are all files of the session as
/// the graph names them. What the transcript does not say, such as what a sub-agent changed, comes last.
pub fn merge(mut steps: Vec<Step>, known: Vec<Step>, files: &[String]) -> Vec<Step> {
    for step in steps.iter_mut().filter(|step| step.kind == Kind::Changed) {
        let path = step.text.replace('\\', "/");
        let same = |file: &&String| path.strip_suffix(file.as_str()).is_some_and(|folder| folder.is_empty() || folder.ends_with('/'));
        if let Some(file) = files.iter().filter(same).max_by_key(|file| file.len()) {
            step.text = file.clone();
        }
    }
    // One file is often edited many times in a row.
    steps.dedup_by(|next, step| step.kind == Kind::Changed && !next.failed && !step.failed && (next.kind, &next.text) == (step.kind, &step.text));
    for step in known {
        if step.kind == Kind::Changed && steps.iter().any(|read| read.kind == Kind::Changed && read.text == step.text) {
            continue;
        }
        let made = |ix: &usize| steps[*ix].kind == Kind::Ran && can_commit(&steps[*ix].text) && steps.get(ix + 1).is_none_or(|next| next.kind != Kind::Committed);
        let place = (0..steps.len()).find(made).filter(|_| step.kind == Kind::Committed);
        steps.insert(place.map_or(steps.len(), |ix| ix + 1), step);
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "11111111-1111-1111-1111-111111111111";

    fn setup(name: &str) -> (PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("agentmind-steps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        (dir, store)
    }

    fn at(seconds: i64) -> String {
        format!("2026-01-02T03:{:02}:{:02}.000Z", seconds / 60, seconds % 60)
    }

    fn read(store: &mut Store, agent: Agent, path: &Path, rows: &[Value]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
        assert!(Ingester::new().file(store, agent, path).unwrap());
    }

    fn column(store: &Store, sql: &str) -> Vec<String> {
        store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    }

    /// The steps before the message that says `text`.
    fn before(store: &Store, text: &str) -> Option<Vec<Step>> {
        let row = store.conn.query_row("SELECT rowid FROM node WHERE kind IN ('message', 'submessage') AND body = ?1", [text], |r| r.get(0)).unwrap();
        stretch(&store.conn, row).unwrap().unwrap().steps().unwrap()
    }

    /// Each as "Ran cargo test, 3000, failed: its last lines".
    fn words(steps: &[Step]) -> Vec<String> {
        let word = |step: &Step| {
            let ms = step.ms.map(|ms| format!(", {ms}")).unwrap_or_default();
            let more = if step.more.is_empty() { String::new() } else { format!(": {}", step.more) };
            format!("{:?} {}{ms}{}{more}", step.kind, step.text, if step.failed { ", failed" } else { "" })
        };
        steps.iter().map(word).collect()
    }

    #[test]
    fn a_step_opens_to_what_its_transcript_says_came_back() {
        let (dir, mut store) = setup("output");
        let b = A.replace('1', "2");
        let c = A.replace('1', "3");
        let long = (1..=320).map(|n| format!("line {n}\n")).collect::<String>() + "\u{1b}[32m10%\r100%\u{1b}[0m password=zebrafish1\n";
        let claude = |role: &str, part: Value| json!({"type":role,"timestamp":at(1),"message":{"content":[part]}});
        let used = |id: &str, name: &str, input: Value| claude("assistant", json!({"type":"tool_use","id":id,"name":name,"input":input}));
        let back = |id: &str, content: Value| claude("user", json!({"type":"tool_result","tool_use_id":id,"content":content}));
        let command = format!("cargo test {}", "x".repeat(400));
        read(&mut store, Agent::Claude, &dir.join(format!("projects/s/{A}.jsonl")), &[
            claude("user", json!({"type":"text","text":"Go"})),
            used("a", "Bash", json!({"command":command})),
            used("b", "Read", json!({"file_path":"/none/a.rs"})),
            used("c", "Agent", json!({"description":"Look"})),
            used("d", "mcp__shop__find", json!({"id":7})),
            used("e", "Bash", json!({"command":"sleep 9"})),
            back("a", json!(long)),
            back("b", json!("fn main() {}")),
            back("c", json!([{"type":"text","text":"Three."},{"type":"image","source":{}}])),
            back("d", json!("")),
        ]);
        let codex = |kind: &str, payload: Value| json!({"type":kind,"timestamp":at(1),"payload":payload});
        read(&mut store, Agent::Codex, &dir.join(format!("sessions/rollout-2026-01-02T03-04-05-{b}.jsonl")), &[
            codex("response_item", json!({"type":"message","role":"user","content":[{"text":"Go"}]})),
            codex("response_item", json!({"type":"function_call","name":"exec_command","call_id":"a","arguments":"{\"cmd\":\"ls\"}"})),
            codex("response_item", json!({"type":"function_call_output","call_id":"a","output":"Chunk ID: 1\nWall time: 0.1 seconds\nProcess exited with code 0\nOutput:\ncart.rs"})),
            codex("event_msg", json!({"type":"item_completed","item":{"id":"b","type":"McpToolCall","server":"shop","tool":"find","result":{"content":[{"type":"text","text":"7"}]}}})),
            codex("event_msg", json!({"type":"item_completed","item":{"id":"c","type":"CommandExecution","command":["bash","-lc","rg cents"],"parsed_cmd":[{"type":"search","query":"cents"}],"aggregated_output":"a.rs"}})),
        ]);
        let copilot = |kind: &str, data: Value| json!({"type":kind,"timestamp":at(1),"data":data});
        read(&mut store, Agent::Copilot, &dir.join(format!("session-state/{c}/events.jsonl")), &[
            copilot("user.message", json!({"content":"Go"})),
            copilot("tool.execution_start", json!({"toolCallId":"a","toolName":"bash","arguments":{"command":"ls"}})),
            copilot("tool.execution_complete", json!({"toolCallId":"a","success":true,"result":{"content":"cart.rs"}})),
        ]);
        let output = |session: &str, id: &str| record(&store.conn, &format!("session:{session}")).unwrap().unwrap().output(id).unwrap();
        let says = |session: &str, id: &str| output(session, id).map(|output| (output.asked, output.text));

        let whole = output(A, "a").unwrap();
        let text = whole.text.clone().unwrap();
        assert_eq!((whole.asked.as_str(), whole.cut, text.lines().count()), (command.as_str(), 121, 200));
        assert!(text.starts_with("line 122\n") && text.ends_with("\n100% password=[secret removed: password]"), "{text}");
        assert_eq!(whole.clone().checked(), whole);
        let much = Output { text: Some("password=zebrafish1\n".repeat(300)), ..Output::default() }.checked();
        assert!(much.cut == 100 && !much.text.unwrap().contains("zebrafish1"));
        assert_eq!(output(A, "b"), None, "what is in a file is not given out");
        assert_eq!(says(A, "c"), Some(("Look".into(), Some("Three.".into()))));
        assert_eq!(says(A, "d"), Some((String::new(), Some(String::new()))));
        assert_eq!(says(A, "e"), Some(("sleep 9".into(), None)));
        assert!(output(A, "f").is_none() && output(A, "").is_none());
        assert_eq!(says(&b, "a"), Some(("ls".into(), Some("cart.rs".into()))));
        assert_eq!(says(&b, "b"), Some((String::new(), Some("7".into()))));
        assert_eq!(says(&b, "c"), Some(("rg cents".into(), Some("a.rs".into()))));
        assert_eq!(says(&c, "a"), Some(("ls".into(), Some("cart.rs".into()))));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_tool_is_known_by_the_names_of_every_agent() {
        let known = |name: &str, input: Value| {
            let (kind, text) = tool(name, &input);
            format!("{kind:?} {text}")
        };
        assert_eq!(known("Bash", json!({"command":"cargo test"})), "Ran cargo test");
        assert_eq!(known("exec_command", json!(r#"{"cmd":"cargo test"}"#)), "Ran cargo test");
        assert_eq!(known("shell", json!({"command":["bash","-lc","cargo test"]})), "Ran cargo test");
        assert_eq!(known("shell", json!({"command":["git","status"]})), "Ran git status");
        assert_eq!(known("run_command", json!({"CommandLine":"cargo test"})), "Ran cargo test");
        assert_eq!(known("Read", json!({"file_path":"/none/a.rs"})), "Read /none/a.rs");
        assert_eq!(known("Grep", json!({"pattern":"cents","path":"src"})), "Searched cents");
        let patch = "*** Begin Patch\n*** Update File: a.rs\n@@\n-x\n+y\n*** Add File: b.rs\n+z\n*** End Patch\n";
        assert_eq!(known("apply_patch", json!(patch)), "Changed a.rs, b.rs");
        assert_eq!(known("Task", json!({"description":"Check the invoices","prompt":"long"})), "Asked Check the invoices");
        assert_eq!(known("mcp__shop__find_order", json!({"id":7})), "Used shop find_order");
        // Its input is not written yet.
        assert_eq!((known("Bash", Value::Null), known("Read", json!({}))), ("Ran ".into(), "Read ".into()));
        assert_eq!((known("WebFetch", json!({})), known("TaskStop", json!({"task_id":"b"}))), ("Used WebFetch".into(), "Used TaskStop".into()));
        assert_eq!(known("Skill", json!({"skill":"pdf"})), "Used the skill pdf");
        assert_eq!([titled("**Counting**\n\nIn cents."), titled("**Bold** words first")], [("Counting", "In cents."), ("", "**Bold** words first")]);
    }

    #[test]
    fn claude_steps_are_read_when_somebody_looks_and_never_stored() {
        let (dir, mut store) = setup("claude");
        let user = |s, text: &str| json!({"type":"user","timestamp":at(s),"cwd":"/none/shop","origin":{"kind":"human"},"message":{"content":text}});
        let says = |s, part: Value| json!({"type":"assistant","timestamp":at(s),"cwd":"/none/shop","message":{"content":[part]}});
        let ran = |s, id: &str, failed: bool, out: &str| json!({"type":"user","timestamp":at(s),"message":{"content":[{"type":"tool_result","tool_use_id":id,"is_error":failed,"content":out}]}});
        let call = |s, id: &str, name: &str, input: Value| says(s, json!({"type":"tool_use","id":id,"name":name,"input":input}));
        let ends = |s, text: &str| {
            let mut row = says(s, json!({"type":"text","text":text}));
            row["message"]["stop_reason"] = json!("end_turn");
            row
        };
        let mut thinks = says(3, json!({"type":"thinking","thinking":"Half a cent? The password=zebrafish1 is in there.","signature":"x"}));
        thinks["thinkingDurationMs"] = json!(2810);
        let mut other = call(9, "h", "Bash", json!({"command":"rm of a helper"}));
        other["isSidechain"] = json!(true);
        let path = dir.join("projects").join("shop").join(format!("{A}.jsonl"));
        let rows = [
            user(0, "Count in cents"),
            thinks,
            call(4, "a", "Read", json!({"file_path":"/none/shop/src/cart.rs"})),
            ran(5, "a", false, "the file"),
            call(6, "b", "Bash", json!({"command":"cargo test \\\n  -p shop"})),
            other,
            ran(16, "b", true, "one\n\n\u{1b}[31mleft: 1049\u{1b}[0m\nthe password=quokka77 leaked"),
            ends(17, "One test fails."),
            json!({"type":"system","subtype":"turn_duration","durationMs":18000,"timestamp":at(18)}),
            user(60, "Thanks"),
            ends(61, "You are welcome."),
        ];
        read(&mut store, Agent::Claude, &path, &rows);

        let steps = before(&store, "One test fails.").unwrap();
        let [thought, looked, failed] = &words(&steps)[..] else { panic!("{steps:?}") };
        assert!(thought.starts_with("Thought , 2810: Half a cent?") && !thought.contains("zebrafish1"), "{thought}");
        assert_eq!(looked, "Read src/cart.rs, 1000");
        assert!(failed.starts_with("Ran cargo test \\ -p shop, 10000, failed: one\nleft: 1049\n") && !failed.contains("quokka77"), "{failed}");
        assert_eq!(before(&store, "You are welcome.").unwrap(), []);

        // Only that it thought and worked is kept, where neither search nor teammates look.
        let kept = "SELECT owner || title || coalesce(ms, '') || text FROM thought UNION ALL SELECT owner || at FROM worked";
        assert_eq!(column(&store, kept), [format!("session:{A}28101"), format!("session:{A}{}", at(4))]);
        assert_eq!(column(&store, "SELECT id FROM node WHERE body LIKE '%cent?%' OR label LIKE '%cent?%' OR body LIKE '%cargo%'"), [""; 0]);
        // The first turn has the time that Claude Code says, the second goes from the question to the answer.
        assert_eq!(column(&store, "SELECT ended || ' ' || ms FROM turn_time ORDER BY ended"), [format!("{} 18000", at(18)), format!("{} 1000", at(61))]);

        // Written anew, so the old places in it are wrong.
        read(&mut store, Agent::Claude, &path, &[user(0, "Something else entirely"), ends(9, "Fine.")]);
        assert_eq!(column(&store, "SELECT owner FROM thought UNION ALL SELECT owner FROM worked"), [""; 0]);
        assert_eq!(column(&store, "SELECT ended || ' ' || ms FROM turn_time"), [format!("{} 9000", at(9))]);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(before(&store, "Fine."), None, "the transcript is gone");
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_graph_of_an_older_version_gets_what_it_lacks_once_and_nothing_twice() {
        let (dir, mut store) = setup("old");
        let row = |s, kind: &str, mut message: Value| {
            message["stop_reason"] = json!("end_turn");
            json!({"type":kind,"timestamp":at(s),"cwd":"/none/shop","origin":{"kind":"human"},"message":message})
        };
        let rows = |task: &str, answer: &str| {
            let work = json!({"content":[{"type":"thinking","thinking":"In cents."},{"type":"tool_use","id":"a","name":"Edit","input":{"file_path":"/none/shop/a.rs"}}]});
            [row(0, "user", json!({"content":task})), row(3, "assistant", work), row(9, "assistant", json!({"content":[{"type":"text","text":answer}]}))]
        };
        let project = dir.join("projects").join("shop");
        let (path, helper) = (project.join(format!("{A}.jsonl")), project.join(A).join("subagents").join("agent-a1.jsonl"));
        read(&mut store, Agent::Claude, &path, &rows("Count in cents", "Done."));
        std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
        std::fs::write(helper.with_extension("meta.json"), r#"{"description":"Check","agentType":"Explore"}"#).unwrap();
        read(&mut store, Agent::Claude, &helper, &rows("Check it", "Checked."));
        let notes = "SELECT owner || key || at || text FROM thought UNION ALL SELECT owner || at FROM worked UNION ALL SELECT owner || ended || ms FROM turn_time";
        let fresh = column(&store, notes);
        assert_eq!(fresh.len(), 6, "{fresh:?}");

        // As the older version left it: its three tables are made empty when it opens.
        store.conn.execute_batch("DELETE FROM thought; DELETE FROM worked; DELETE FROM turn_time; ALTER TABLE source DROP COLUMN noted").unwrap();
        drop(store);
        let mut store = Store::open(&dir.join("t.db")).unwrap();
        // The session goes on before anybody opens it.
        let mut more = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        std::io::Write::write_all(&mut more, format!("{}\n", row(60, "user", json!({"content":"Thanks"}))).as_bytes()).unwrap();
        Ingester::new().file(&mut store, Agent::Claude, &path).unwrap();
        assert_eq!(column(&store, notes), [""; 0]);

        let graph = "SELECT id || label || body || at FROM node UNION ALL SELECT src || rel || dst || at FROM edge
                     UNION ALL SELECT id || seq FROM change UNION ALL SELECT rowid || label || body FROM node_fts";
        let before = column(&store, graph);
        let owners = column(&store, "SELECT id FROM node WHERE kind IN ('session', 'subagent')");
        assert_eq!(owners.len(), 2);
        for owner in &owners {
            assert!(unnoted(&store.conn, owner).unwrap().unwrap().read().unwrap().unwrap().save(&mut store).unwrap());
            assert!(unnoted(&store.conn, owner).unwrap().is_none(), "only once");
        }
        assert_eq!(column(&store, notes), fresh);
        assert_eq!(column(&store, graph), before, "nothing else changes, and nothing goes to teammates");
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn codex_steps_come_from_its_own_rows_or_from_the_calls() {
        let (dir, mut store) = setup("codex");
        let row = |s, kind: &str, payload: Value| json!({"type":kind,"timestamp":at(s),"payload":payload});
        let said = |s, who: &str, text: &str| row(s, "response_item", json!({"type":"message","role":who,"content":[{"type":"input_text","text":text}]}));
        let item = |s, ms: i64, item: Value| row(s, "event_msg", json!({"type":"item_completed","item":item,"started_at_ms":1000,"completed_at_ms":1000 + ms}));
        let meta = row(0, "session_meta", json!({"id":A,"cwd":"/none/shop"}));
        let path = dir.join("sessions").join("2026").join(format!("rollout-2026-01-02T03-04-05-{A}.jsonl"));
        let rows = [
            meta.clone(),
            said(1, "user", "Count in cents"),
            item(3, 1400, json!({"type":"Reasoning","id":"r1"})),
            row(3, "response_item", json!({"type":"reasoning","id":"r1","summary":[{"type":"summary_text","text":"**Counting money**\n\nIn cents."}],"encrypted_content":"never"})),
            row(4, "response_item", json!({"type":"custom_tool_call","call_id":"c1","name":"exec","input":"await run()"})),
            item(5, 20, json!({"type":"CommandExecution","id":"x1","command":["bash","-lc","cat a.rs"],"parsed_cmd":[{"type":"read","cmd":"cat a.rs","name":"a.rs","path":"src/a.rs"}],"status":"completed"})),
            item(6, 5000, json!({"type":"CommandExecution","id":"x2","command":["bash","-lc","cargo test"],"parsed_cmd":[{"type":"unknown","cmd":"cargo test"}],"status":"failed","aggregated_output":"left: 1049","exit_code":101})),
            item(7, 10, json!({"type":"FileChange","id":"x3","changes":{"/none/shop/a.rs":{},"/none/shop/b.rs":{}},"status":"completed"})),
            row(8, "response_item", json!({"type":"custom_tool_call_output","call_id":"c1","output":"done"})),
            said(9, "assistant", "It counts in cents."),
            row(10, "event_msg", json!({"type":"task_complete","duration_ms":9000})),
        ];
        read(&mut store, Agent::Codex, &path, &rows);
        assert_eq!(
            words(&before(&store, "It counts in cents.").unwrap()),
            [
                "Thought Counting money, 1400: In cents.",
                "Read src/a.rs, 20",
                "Ran cargo test, 5000, failed: left: 1049",
                "Changed /none/shop/a.rs, 10",
                "Changed /none/shop/b.rs, 10",
            ]
        );
        assert_eq!(column(&store, "SELECT title || ms || text FROM thought"), ["Counting money14001"]);
        let mut found = Found::default();
        [3, 2].iter().for_each(|&ix| found.take(Agent::Codex, &rows[ix]));
        assert_eq!(words(&found.steps()), ["Thought Counting money, 1400: In cents."], "in the other order too");
        assert_eq!(column(&store, "SELECT ended || ' ' || ms FROM turn_time"), [format!("{} 9000", at(10))]);
        drop(store);

        // Older ones have only the calls, and the exit code in the words of the output.
        let (_, mut store) = setup("codex");
        let call = |s, id: &str, command: &str| row(s, "response_item", json!({"type":"function_call","call_id":id,"name":"exec_command","arguments":json!({"cmd":command}).to_string()}));
        let out = |s, id: &str, output: &str| row(s, "response_item", json!({"type":"function_call_output","call_id":id,"output":output}));
        let rows = [
            meta,
            said(1, "user", "Test it"),
            call(2, "a", "cargo test"),
            out(5, "a", "Chunk ID: 1\nProcess exited with code 101\nOutput:\nleft: 1049"),
            call(6, "b", "ls"),
            out(6, "b", "Process exited with code 0\nOutput:\nExit code: maybe"),
            said(7, "assistant", "It fails."),
        ];
        read(&mut store, Agent::Codex, &path, &rows);
        let steps = words(&before(&store, "It fails.").unwrap());
        assert!(steps[0].starts_with("Ran cargo test, 3000, failed:") && steps[0].ends_with("left: 1049"), "{steps:?}");
        assert_eq!(steps[1..], ["Ran ls, 0"]);
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn copilot_and_antigravity_steps_are_read_too() {
        let (dir, mut store) = setup("copilot");
        let row = |s, kind: &str, data: Value| json!({"type":kind,"timestamp":at(s),"data":data});
        let path = dir.join("session-state").join(A).join("events.jsonl");
        let mut helper = row(5, "tool.execution_start", json!({"toolCallId":"h","toolName":"bash","arguments":{"command":"of a helper"}}));
        helper["agentId"] = json!("agent-1");
        let rows = [
            row(0, "session.start", json!({"context":{"cwd":"/none/shop"}})),
            row(1, "user.message", json!({"content":"Test it"})),
            row(2, "assistant.message", json!({"content":"","reasoningText":"The tests first.","reasoningOpaque":"never","toolRequests":[{"name":"bash"}]})),
            row(3, "tool.execution_start", json!({"toolCallId":"a","toolName":"bash","arguments":{"command":"cargo test"}})),
            helper,
            row(7, "tool.execution_complete", json!({"toolCallId":"a","success":false,"error":{"message":"left: 1049"}})),
            row(8, "assistant.message", json!({"content":"It fails.","toolRequests":[]})),
        ];
        read(&mut store, Agent::Copilot, &path, &rows);
        assert_eq!(words(&before(&store, "It fails.").unwrap()), ["Thought : The tests first.", "Ran cargo test, 4000, failed: left: 1049"]);
        assert_eq!(column(&store, "SELECT ended || ' ' || ms FROM turn_time"), [format!("{} 7000", at(8))]);
        drop(store);

        let (_, mut store) = setup("copilot");
        let step = |n: i64, source: &str, kind: &str, content: &str| json!({"step_index":n,"source":source,"type":kind,"created_at":at(n),"content":content});
        let mut plan = step(2, "MODEL", "PLANNER_RESPONSE", "");
        plan["thinking"] = json!("The tests first.");
        plan["tool_calls"] = json!([{"name":"run_command","args":{"CommandLine":"cargo test"}}]);
        let path = dir.join("antigravity-cli").join("brain").join(A).join(".system_generated").join("logs").join("transcript.jsonl");
        read(&mut store, Agent::Antigravity, &path, &[step(1, "USER_EXPLICIT", "USER_INPUT", "Test it"), plan, step(3, "MODEL", "PLANNER_RESPONSE", "It works.")]);
        assert_eq!(words(&before(&store, "It works.").unwrap()), ["Thought : The tests first.", "Ran cargo test"]);
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn kiro_steps_are_read_from_both_of_its_forms() {
        let (dir, mut store) = setup("kiro");
        let row = |s, payload: Value| json!({"timestamp":at(s),"payload":payload});
        let call = |s, name: &str, args: Value| row(s, json!({"type":"tool_call","toolCallId":"a","toolName":name,"args":args}));
        let path = dir.join("sessions").join("0a").join("sess_a").join("messages.jsonl");
        let rows = [
            row(1, json!({"type":"user","content":"Test it"})),
            row(2, json!({"type":"assistant","operationType":"Reasoning","content":"The tests first."})),
            call(4, "execute_bash", json!({"command":"cargo test"})),
            call(5, "delete_file", json!({"targetFile":"src/old.rs"})),
            row(6, json!({"type":"assistant","operationType":"Say","content":"It works."})),
        ];
        read(&mut store, Agent::Kiro, &path, &rows);
        assert_eq!(words(&before(&store, "It works.").unwrap()), ["Thought : The tests first.", "Ran cargo test", "Changed src/old.rs"]);
        assert_eq!(column(&store, "SELECT owner || ' ' || at FROM worked"), [format!("session:sess_a {}", at(4))]);
        assert_eq!(column(&store, "SELECT owner || ' ' || at FROM thought"), [format!("session:sess_a {}", at(2))]);

        let row = |kind: &str, content: Value| json!({"version":"v1","kind":kind,"data":{"content":content}});
        let path = dir.join("sessions").join("cli").join("b.jsonl");
        let rows = [
            row("Prompt", json!([{"kind":"text","data":"Count it"}])),
            row("AssistantMessage", json!([{"kind":"toolUse","data":{"toolUseId":"1","name":"write","input":{"command":"create","path":"src/a.rs"}}}])),
            row("AssistantMessage", json!([{"kind":"text","data":"Counted."}])),
        ];
        read(&mut store, Agent::Kiro, &path, &rows);
        assert_eq!(words(&before(&store, "Counted.").unwrap()), ["Changed src/a.rs"]);
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cursors_steps_are_read() {
        let (dir, mut store) = setup("cursor");
        let row = |role: &str, content: Value| json!({"role":role,"message":{"content":content}});
        let uses = |name: &str, input: Value| json!({"type":"tool_use","id":null,"name":name,"input":input});
        let path = dir.join("agent-transcripts").join("a").join("a.jsonl");
        let rows = [
            row("user", json!([{"type":"text","text":"<user_query>Test it</user_query>"}])),
            row("assistant", json!([uses("Shell", json!({"command":"cargo test"})), uses("Glob", json!({"glob_pattern":"*.rs"})), uses("Delete", json!({"path":"src/old.rs"}))])),
            row("assistant", json!([{"type":"text","text":"It works."}])),
        ];
        read(&mut store, Agent::Cursor, &path, &rows);
        assert_eq!(words(&before(&store, "It works.").unwrap()), ["Ran cargo test", "Searched *.rs", "Changed src/old.rs"]);
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn files_and_commits_of_the_graph_stand_where_they_were_made() {
        let steps = vec![
            Step::new(Kind::Changed, "/none/shop/src/a.rs"),
            Step::new(Kind::Changed, "/none/shop/src/a.rs"),
            Step::new(Kind::Ran, "git commit -m x"),
            Step::new(Kind::Ran, "cargo test"),
        ];
        let known = vec![Step::new(Kind::Changed, "src/a.rs"), Step::new(Kind::Changed, "src/of-a-helper.rs"), Step::new(Kind::Committed, "Count in cents")];
        let files = ["a.rs", "src/a.rs", "src/of-a-helper.rs"].map(String::from);
        let all = words(&merge(steps, known.clone(), &files));
        assert_eq!(all, ["Changed src/a.rs", "Ran git commit -m x", "Committed Count in cents", "Ran cargo test", "Changed src/of-a-helper.rs"]);
        assert_eq!(merge(Vec::new(), known.clone(), &files), known, "what a teammate's session shows");
    }
}
