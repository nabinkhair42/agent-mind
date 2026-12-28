//! What came back from one step, looked up in the agent's transcript, and how much of it is shown.

use super::tools::TELLS;
use super::{Item, Kind, Res, antigravity_call, codex_item, copilot_end, file, returns, texts, tool, transcript};
use crate::attached::MOST_SHOWN;
use crate::cursor;
use crate::grok;
use crate::ingest::{Agent, open};
use crate::kiro;
use crate::opencode;
use crate::pictures::{self, Picture};
use crate::secrets::clean;
use crate::store::{clean_body, clip};
use regex::Regex;
use rusqlite::{Connection, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::BufRead;
use std::path::Path;
use std::sync::LazyLock;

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
    /// How many pictures came back, which `Record::pictures` reads.
    pub pictures: usize,
}

impl Output {
    /// What another computer sent, as far as it is believed here.
    pub fn checked(self) -> Self {
        let (text, cut) = self.text.filter(|text| text.len() <= LONGEST_OUTPUT).map(|text| end_of(&text)).unzip();
        Self {
            asked: clean_body(&self.asked),
            text,
            cut: self.cut.saturating_add(cut.unwrap_or_default()),
            pictures: self.pictures.min(MOST_SHOWN),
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

/// One step as the transcript has it.
#[derive(Default)]
struct Found {
    asked: Option<(Kind, String)>,
    back: Option<String>,
    /// What came back with its pictures, in the agent's own form.
    given: Value,
}

impl Record {
    /// What came back from the step with this id. None when the transcript or the step is gone, or when it is not a step
    /// that opens: the text of a file that the agent read is never given out this way.
    pub fn output(&self, id: &str) -> Res<Option<Output>> {
        let Found { asked, back, given } = self.find(id)?;
        let pictures = pictures::returned(&given).count().min(MOST_SHOWN);
        if pictures > 0 && matches!(asked, Some((Kind::Read, _))) {
            return Ok(Some(Output { text: Some(String::new()), pictures, ..Output::default() }));
        }
        Ok(shows(asked, back)?.map(|output| Output { pictures, ..output }))
    }

    /// The pictures that came back from it.
    pub fn pictures(&self, id: &str) -> Res<Vec<Picture>> {
        let Found { asked, given, .. } = self.find(id)?;
        let opens = asked.is_some_and(|(kind, _)| kind == Kind::Read || returns(kind));
        let read = |data| pictures::decoded(data).filter(|bytes| pictures::end(bytes).is_some());
        let all = pictures::returned(&given).take(if opens { MOST_SHOWN } else { 0 });
        Ok(all.map(|data| read(data).map_or(Picture::Gone, Picture::Bytes)).collect())
    }

    // shortcut: it looks through the whole transcript, begin near the message if one of many hundred MB takes too long.
    fn find(&self, id: &str) -> Res<Found> {
        let mut found = Found::default();
        if let (Agent::OpenCode, Some((db, session))) = (self.agent, self.path.rsplit_once('#')) {
            let Some(part) = opencode::call(Path::new(db), session, id)?.filter(|_| !id.is_empty()) else {
                return Ok(found);
            };
            let (name, state) = (part["name"].as_str().or(part["tool"].as_str()), &part["state"]);
            let over = matches!(state["status"].as_str(), Some("completed" | "error"));
            return Ok(Found {
                asked: Some(tool(name.unwrap_or_default(), &state["input"])),
                back: over.then(|| opencode::output(state)),
                given: opencode::given(state),
            });
        }
        let Some(path) = file(&self.path).filter(|_| !id.is_empty()) else { return Ok(found) };
        if self.agent == Agent::Antigravity {
            return after_call(&path, id);
        }
        let (mut reader, mut line) = (open(&path, 0)?, Vec::new());
        let Found { asked, back, given } = &mut found;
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
                Agent::Claude | Agent::Cline => {
                    for part in row["message"]["content"].as_array().into_iter().flatten() {
                        if part["type"] == "tool_use" && part["id"] == id {
                            *asked = Some(tool(part["name"].as_str().unwrap_or_default(), &part["input"]));
                        } else if part["type"] == "tool_result" && part["tool_use_id"] == id {
                            (*back, *given, over) = (Some(texts(&part["content"])), part["content"].clone(), true);
                        }
                    }
                }
                Agent::Codex => {
                    let (p, item) = (&row["payload"], &row["payload"]["item"]);
                    match p["type"].as_str() {
                        Some("function_call" | "custom_tool_call") if p["call_id"] == id => {
                            *asked = Some(tool(
                                p["name"].as_str().unwrap_or_default(),
                                if p["input"].is_null() { &p["arguments"] } else { &p["input"] },
                            ));
                        }
                        Some("function_call_output" | "custom_tool_call_output") if p["call_id"] == id => {
                            *back = Some(without_head(&texts(&p["output"])).into());
                            *given = p["output"].clone();
                        }
                        // It says better what the step was.
                        Some("item_completed") if item["id"] == id => {
                            let Some(Item { kind, about, output: printed }) = codex_item(item) else { continue };
                            let command = item["type"] == "CommandExecution";
                            *asked = Some((kind, if command { tool("shell", item).1 } else { about }));
                            let answer = texts(&item["result"]["content"]);
                            let printed = if printed.is_empty() { answer } else { printed.into() };
                            *back = Some(printed).filter(|printed| command || !printed.is_empty()).or(back.take());
                            if pictures::returned(&item["result"]["content"]).next().is_some() {
                                *given = item["result"]["content"].clone();
                            }
                            over = true;
                        }
                        _ => {}
                    }
                }
                Agent::Copilot => {
                    let d = &row["data"];
                    match row["type"].as_str() {
                        Some("tool.execution_start") if d["toolCallId"] == id => {
                            *asked = Some(tool(d["toolName"].as_str().unwrap_or_default(), &d["arguments"]))
                        }
                        Some("tool.execution_complete") if d["toolCallId"] == id => {
                            (*back, over) = (Some(copilot_end(d).1.into()), true)
                        }
                        _ => {}
                    }
                }
                Agent::Cursor => {
                    if let Some(cursor::Tool { name, input, .. }) = cursor::tools(&row).find(|tool| tool.id == id) {
                        *asked = Some(tool(name, input));
                    } else if let Some((_, output)) = cursor::ended(&row).filter(|_| row["id"] == id) {
                        (*back, over) = (Some(output.into()), true);
                    }
                }
                Agent::Grok => {
                    if let Some(cursor::Tool { name, input, .. }) = grok::tools(&row).find(|tool| tool.id == id) {
                        *asked = Some(tool(name, input));
                    }
                    if let Some(end) = grok::ended(&row).filter(|end| end.id == id) {
                        (*back, over) = (Some(end.output), true);
                    }
                }
                Agent::Kiro => {
                    if let Some(cursor::Tool { name, input, .. }) = kiro::tools(&row).find(|tool| tool.id == id) {
                        *asked = Some(tool(name, input));
                    }
                    if let Some(end) = kiro::ended(&row).find(|end| end.id == id) {
                        (*back, over) = (Some(end.output), true);
                    }
                }
                Agent::Antigravity | Agent::OpenCode => break, // See above.
            }
            if over {
                break;
            }
        }
        Ok(found)
    }
}

/// A call of Antigravity's, whose id is where its row starts and which one in it. What came back has a row for each call,
/// in their order, before the agent says something again.
fn after_call(path: &Path, id: &str) -> Res<Found> {
    let place = id.split_once('.').and_then(|(row, nth)| Some((row.parse().ok()?, nth.parse::<usize>().ok()?)));
    let Some((start, nth)) = place else { return Ok(Found::default()) };
    let mut rows = open(path, start)?
        .split(b'\n')
        .map(|line| -> Res<Value> { Ok(serde_json::from_str(&String::from_utf8_lossy(&line?)).unwrap_or_default()) });
    let Some(row) = rows.next().transpose()? else { return Ok(Found::default()) };
    let Some(call) = row["tool_calls"].get(nth) else { return Ok(Found::default()) };
    let (name, input) = antigravity_call(call);
    let mut found = Found { asked: Some(tool(name, input)), ..Found::default() };
    let mut before = nth;
    for row in rows {
        let row = row?;
        if row["type"] == "PLANNER_RESPONSE" || row["source"] == "USER_EXPLICIT" {
            break;
        }
        if row["source"] == "MODEL" {
            if before == 0 {
                found.back = Some(without_times(row["content"].as_str().unwrap_or_default()).into());
                break;
            }
            before -= 1;
        }
    }
    Ok(found)
}

/// Antigravity puts two lines before what a tool printed.
fn without_times(output: &str) -> &str {
    ["Created At: ", "Completed At: "].iter().fold(output, |output, head| {
        output.strip_prefix(head).map_or(output, |rest| rest.split_once('\n').map_or("", |(_, rest)| rest))
    })
}

/// As much of a step as may be shown.
fn shows(asked: Option<(Kind, String)>, back: Option<String>) -> Res<Option<Output>> {
    let Some((kind, asked)) = asked.filter(|(kind, _)| returns(*kind)) else { return Ok(None) };
    let tells = kind == Kind::Used && asked.starts_with(TELLS);
    let asked = if kind == Kind::Used && !tells { String::new() } else { clean_body(&asked) };
    let Some(back) = back else { return Ok(Some(Output { asked, ..Output::default() })) };
    // Claude Code only tells its agent that the message is on its way.
    let back = if tells && back.trim_start().starts_with(r#"{"success":true"#) { String::new() } else { back };
    if back.len() > LONGEST_OUTPUT {
        return Err("It is too long to show here.".into());
    }
    let (text, cut) = end_of(&back);
    Ok(Some(Output { asked, text: Some(text), cut, ..Output::default() }))
}

/// Codex puts a few lines about a command before what it printed.
fn without_head(output: &str) -> &str {
    output
        .split_once("Output:\n")
        .filter(|(head, _)| head.contains("Wall time") && head.len() < 300)
        .map_or(output, |(_, printed)| printed)
}

/// The longest text that a step printed and that is cleaned, in bytes. It is all or nothing: cleaning only the end could
/// miss a secret that begins before it.
pub(crate) const LONGEST_OUTPUT: usize = 1 << 20;

/// What a step printed, cleaned, without the codes that color it in a terminal.
fn printed(output: &str) -> String {
    static CODES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|</?tool_use_error>").expect("a valid pattern"));
    clean(&CODES.replace_all(output, ""))
}

/// At most 200 lines and 20,000 characters from its end, and how many lines stood before those.
pub(crate) fn end_of(output: &str) -> (String, usize) {
    let output = printed(output);
    // A line that shows progress writes over itself.
    let lines: Vec<&str> =
        output.trim_end().lines().map(|line| line.trim_end().rsplit('\r').next().unwrap_or_default()).collect();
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
pub(super) fn last_lines(output: &str) -> String {
    if output.is_empty() || output.len() > LONGEST_OUTPUT {
        return String::new();
    }
    let output = printed(output);
    let mut lines: Vec<String> = output
        .lines()
        .rev()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .take(8)
        .map(|line| clip(line, 300))
        .collect();
    lines.reverse();
    lines.join("\n")
}
