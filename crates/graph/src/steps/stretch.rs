//! Reads the steps between two messages from the agent's transcript.

use super::{
    Item, Kind, Res, Step, antigravity_call, codex_item, copilot_end, exits_badly, file, inside, nothing, shown, texts,
    thought, thought_id, tool, transcript,
};
use crate::attached::MOST_SHOWN;
use crate::cursor;
use crate::grok;
use crate::ingest::{Agent, copilot_helper, open};
use crate::kiro;
use crate::opencode;
use crate::pictures;
use crate::todo;
use rusqlite::{Connection, OptionalExtension, Result, params};
use serde_json::Value;
use std::collections::HashMap;
use std::io::BufRead;
use std::ops::Range;
use std::path::Path;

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
    /// The sub-agent whose part it is, by its own id.
    helper: Option<String>,
}

/// The part that belongs to the message with this row number. None when it was not read on this computer.
pub fn stretch(conn: &Connection, message: i64) -> Result<Option<Stretch>> {
    let found: Option<(String, String, String)> = conn
        .prepare_cached(
            "SELECT n.id, e.dst, e.at FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' WHERE n.rowid = ?1",
        )?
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
    let helper = owner.split_once('/').filter(|_| helper).map(|(_, own)| own.to_string());
    Ok(Some(Stretch { agent: Agent::of_source(&path), path, cwd, from, to: key(&id), helper }))
}

impl Stretch {
    /// Reads it, which can take a while. None when the transcript is gone or was rewritten.
    pub fn steps(&self) -> Res<Option<Vec<Step>>> {
        let mut found = Found::of(self.helper.is_some());
        let there = if self.agent == Agent::OpenCode { self.parts(&mut found)? } else { self.rows(&mut found)? };
        let mut steps = found.steps();
        self.with_todos(&mut steps);
        // Agents name a file that they read by its whole path. One that they changed has the name that the graph knows.
        for step in steps.iter_mut().filter(|step| step.kind == Kind::Read) {
            step.text = inside(&step.text, &self.cwd).into();
        }
        Ok(there.then_some(steps))
    }

    /// One line for the list of things to do, which opens to what it said in the end.
    fn with_todos(&self, steps: &mut Vec<Step>) {
        steps.retain(|step| !todo::ends(step));
        let Some(last) = steps.iter().rposition(todo::changed) else { return };
        let to = self.to.split_once('.').and_then(|(row, _)| row.parse::<u64>().ok());
        let rows = file(&self.path)
            .filter(|_| self.helper.is_none())
            .zip(to)
            .and_then(|(path, to)| Some((open(&path, 0).ok()?, to)));
        let list = rows.map(|(rows, to)| todo::List::read(self.agent, rows, 0, Some(to + 1)).all).unwrap_or_default();
        if list.is_empty() {
            return;
        }
        (steps[last].more, steps[last].id) = (todo::as_text(&todo::checked(&list)), String::new());
        let mut ix = 0..;
        steps.retain(|step| ix.next() == Some(last) || step.failed || !todo::changed(step));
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
            let mut row: Value = serde_json::from_str(&String::from_utf8_lossy(&line)).unwrap_or_default();
            if self.agent == Agent::Copilot && copilot_helper(&row) != self.helper {
                row = Value::Null; // It belongs to another one of the same transcript.
            }
            // A call of Antigravity's has no id, so its place is one, for `Record::output`.
            for (n, call) in row["tool_calls"].as_array_mut().into_iter().flatten().enumerate() {
                call["id"] = format!("{place}.{n}").into();
            }
            let number = row["step_index"].as_i64().filter(|_| to.is_none()).map(|n| format!("s{n}"));
            if number.as_ref() == Some(&self.from) {
                *found = Found::of(self.helper.is_some());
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

/// The steps while they are read.
#[derive(Default)]
pub(super) struct Found {
    steps: Vec<Step>,
    /// Where the steps of a tool call or a thought stand, and when it began, by its id.
    known: HashMap<String, (Range<usize>, String)>,
    /// The transcript is that of a sub-agent of Claude Code, whose rows are all marked as such.
    helper: bool,
    /// Codex named the commands that one script ran, so the script itself is no step.
    unpacked: bool,
}

impl Found {
    /// `helper` says that it is the transcript of a sub-agent.
    pub(super) fn of(helper: bool) -> Self {
        Self { helper, ..Self::default() }
    }

    pub(super) fn take(&mut self, agent: Agent, row: &Value) {
        let at = row["timestamp"].as_str().unwrap_or_default();
        if row["isSidechain"] == true && !self.helper {
            return;
        }
        if let Some((more, ms)) = thought(agent, row) {
            // Between two messages only a tool ends a thought.
            if let Some(last) = self.steps.last_mut().filter(|last| agent == Agent::Grok && last.kind == Kind::Thought)
            {
                last.more.push_str(&more);
                return;
            }
            self.think(thought_id(row).filter(|_| agent == Agent::Codex), more, ms);
        }
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        match agent {
            Agent::Claude | Agent::Cline => {
                for part in list(&row["message"]["content"]) {
                    match part["type"].as_str() {
                        Some("tool_use") => drop(self.begin(&part["id"], at, part["name"].as_str(), &part["input"])),
                        Some("tool_result") => {
                            self.gave(&part["tool_use_id"], &part["content"]);
                            self.end(&part["tool_use_id"], at, part["is_error"] == true, texts(&part["content"]))
                        }
                        _ => {}
                    }
                }
            }
            Agent::Codex => self.codex(row, at),
            Agent::Copilot => {
                let d = &row["data"];
                match row["type"].as_str() {
                    Some("tool.execution_start") => {
                        self.begin(&d["toolCallId"], at, d["toolName"].as_str(), &d["arguments"]);
                    }
                    Some("tool.execution_complete") => {
                        let (failed, output) = copilot_end(d);
                        self.end(&d["toolCallId"], at, failed, output.into());
                    }
                    _ => {}
                }
            }
            // Its rows do not say whether a tool failed.
            Agent::Antigravity => {
                for call in list(&row["tool_calls"]) {
                    let (name, input) = antigravity_call(&call);
                    self.begin(&call["id"], at, Some(name), input);
                }
            }
            // The row of a call comes when it has ended, so nothing says how long it took.
            Agent::Kiro => {
                for cursor::Tool { id, name, input } in kiro::tools(row) {
                    self.begin(&Value::from(Some(id).filter(|id| !id.is_empty())), at, Some(name), input);
                }
                for grok::End { id, failed, output } in kiro::ended(row) {
                    if let Some((range, _)) = self.known.get(id).cloned() {
                        self.finish(range, failed, output, None);
                    }
                }
            }
            // Only the rows that AgentMind wrote for it have ids, and say what came back.
            Agent::Cursor => {
                for cursor::Tool { id, name, input } in cursor::tools(row) {
                    self.begin(&Value::from(Some(id).filter(|id| !id.is_empty())), at, Some(name), input);
                }
                if let Some((failed, output)) = cursor::ended(row)
                    && let Some((range, _)) = row["id"].as_str().and_then(|id| self.known.get(id)).cloned()
                {
                    self.finish(range, failed, output.into(), None);
                }
            }
            Agent::Grok => {
                // Compared below as numbers.
                let at = grok::at(row).unwrap_or_default().to_string();
                for cursor::Tool { id, name, input } in grok::tools(row) {
                    let known = self.known.get(id).map(|(range, _)| range.clone());
                    match known.map(|range| &mut self.steps[range]) {
                        // A later row says more about the same call.
                        Some([step]) => (step.kind, step.text) = tool(name, input),
                        Some(_) => {}
                        None => {
                            self.begin(&Value::from(Some(id).filter(|id| !id.is_empty())), &at, Some(name), input);
                        }
                    }
                }
                if let Some(grok::End { id, failed, output }) = grok::ended(row)
                    && let Some((range, began)) = self.known.get(id).cloned()
                {
                    let ms = began.parse().ok().zip(at.parse().ok()).map(|(from, to): (i64, i64)| to - from);
                    self.finish(range, failed, output, ms.filter(|ms| *ms >= 0));
                }
            }
            Agent::OpenCode if row["type"] == "tool" => {
                let (state, time) = (&row["state"], &row["time"]);
                let range = self.begin(
                    opencode::call_id(row),
                    at,
                    row["name"].as_str().or(row["tool"].as_str()),
                    &state["input"],
                );
                let code =
                    [&state["metadata"]["exit"], &state["metadata"]["exitCode"]].into_iter().find_map(Value::as_i64);
                let failed = state["status"] == "error" || code.is_some_and(|code| code != 0);
                let began =
                    [&time["ran"], &time["created"], &state["time"]["start"]].into_iter().find_map(Value::as_f64);
                let ended = [&time["completed"], &state["time"]["end"]].into_iter().find_map(Value::as_f64);
                let ms = began.zip(ended).map(|(began, ended)| (ended - began) as i64);
                self.finish(range, failed, opencode::output(state), ms);
                self.gave(opencode::call_id(row), &opencode::given(state));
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
                self.gave(&p["call_id"], &p["output"]);
                self.end(&p["call_id"], at, exits_badly(&output), output);
            }
            (Some("event_msg"), Some("web_search_end")) => drop(self.begin(&Value::Null, at, Some("search"), p)),
            // Newer sessions have a row for each finished step, with its times.
            (Some("event_msg"), Some("item_completed")) => {
                let id = &item["id"];
                let Some(Item { kind, about, output }) = codex_item(item) else { return };
                self.unpacked |= item["type"] == "CommandExecution";
                let range = match id.as_str().and_then(|id| self.known.get(id)) {
                    Some((range, _)) => range.clone(),
                    None => self.push(id, at, kind, &about),
                };
                if let [step] = &mut self.steps[range.clone()] {
                    (step.kind, step.text) = (kind, about);
                }
                let ms = p["completed_at_ms"].as_i64().zip(p["started_at_ms"].as_i64()).map(|(to, from)| to - from);
                self.finish(range, matches!(item["status"].as_str(), Some("failed" | "declined")), output.into(), ms);
                self.gave(id, &item["result"]["content"]);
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

    /// The pictures among what came back.
    fn gave(&mut self, id: &Value, content: &Value) {
        let count = pictures::returned(content).count();
        if let Some((range, _)) = id.as_str().and_then(|id| self.known.get(id)).filter(|_| count > 0) {
            self.steps[range.clone()].iter_mut().for_each(|step| step.pictures = count.min(MOST_SHOWN));
        }
    }

    /// Only those that gave pictures back: the id of each, and how many.
    pub(super) fn shots(self) -> Vec<(String, usize)> {
        let all = self.steps.iter().filter(|step| !self.is_script(step) && step.pictures > 0 && step.opens());
        all.map(|step| (step.id.clone(), step.pictures)).collect()
    }

    fn is_script(&self, step: &Step) -> bool {
        self.unpacked && step.kind == Kind::Used && step.text == "exec"
    }

    pub(super) fn steps(self) -> Vec<Step> {
        self.steps
            .iter()
            .filter(|step| !self.is_script(step))
            .cloned()
            .map(shown)
            .filter(|step| !nothing(step))
            .collect()
    }
}

/// The milliseconds between two times such as `2026-01-31T14:05:06.789Z`.
// shortcut: a step that takes longer than a day shows too little, read the dates too if that ever happens.
fn time_between(from: &str, to: &str) -> Option<i64> {
    let in_day = |at: &str| {
        let mut parts = at.split_once('T')?.1.trim_end_matches('Z').split(':');
        let (hours, minutes, seconds) = (
            parts.next()?.parse::<f64>().ok()?,
            parts.next()?.parse::<f64>().ok()?,
            parts.next()?.parse::<f64>().ok()?,
        );
        Some(((hours * 3600. + minutes * 60. + seconds) * 1000.).round() as i64)
    };
    Some((in_day(to)? - in_day(from)?).rem_euclid(86_400_000))
}
