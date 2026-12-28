//! What stands in the context window of a session. An agent writes down how many tokens each answer read and wrote, and
//! those numbers count here as they are. Which text took them it does not say, so the new tokens of an answer are shared
//! among the texts that came since the one before it, by their length. The transcript is read when somebody asks.

use super::meter::{self, anthropic, codex, copilot};
use super::{Res, Tokens, sane};
use crate::ingest::{Agent, open};
use crate::opencode;
use crate::steps::{self, Kind, copilot_end, tool};
use rusqlite::{Connection, OptionalExtension, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::BufRead;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Part {
    /// Read, written and edited, with what came back.
    Files,
    /// What a person or a project always tells the agent, such as in `AGENTS.md`.
    Rules,
    /// Searches, agents that it started, and every other tool.
    Tools,
    Thinking,
    Skills,
    /// Commands and what they printed.
    Shell,
    Messages,
    /// What the agent's program adds by itself.
    Notices,
    /// What stands before everything else: how the agent works, and the tools that it has.
    System,
}

impl Part {
    pub const ALL: [Self; 9] = [
        Self::Files,
        Self::Rules,
        Self::Tools,
        Self::Thinking,
        Self::Skills,
        Self::Shell,
        Self::Messages,
        Self::Notices,
        Self::System,
    ];
}

/// A number for each of `Part::ALL`.
type Each = [i64; Part::ALL.len()];

/// So many bars at most tell how it grew. In a long session each stands for several answers.
const BARS: usize = 60;
/// Letters of one token, about, and what a picture counts as.
const LETTERS: i64 = 4;
const PICTURE: i64 = 1500 * LETTERS;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Bar {
    /// The number of its last answer, from 1 on.
    pub answer: usize,
    /// What most of it was.
    pub part: Part,
    pub added: i64,
    /// All that stood in the window then.
    pub used: i64,
    /// How much of what the last answer read came from the cache, in percent.
    pub cached: i64,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Breakdown {
    /// Only when it is known.
    pub size: Option<i64>,
    /// Those that take something, as in `Part::ALL`.
    pub parts: Vec<(Part, i64)>,
    /// Since the session began or was last made shorter.
    pub bars: Vec<Bar>,
}

impl Breakdown {
    pub fn used(&self) -> i64 {
        self.parts.iter().map(|(_, n)| n).sum()
    }

    /// One that another computer made, as far as it is believed here.
    pub fn checked(mut self) -> Self {
        self.size = self.size.map(sane).filter(|size| *size > 0);
        self.parts.truncate(Part::ALL.len());
        self.parts.iter_mut().for_each(|(_, n)| *n = sane(*n));
        self.bars.truncate(BARS);
        for bar in &mut self.bars {
            (bar.added, bar.used, bar.cached) = (sane(bar.added), sane(bar.used), bar.cached.clamp(0, 100));
        }
        self
    }
}

/// The transcript of a session on this computer.
pub struct Written {
    agent: Agent,
    path: String,
    size: Option<i64>,
}

/// None when it was not read on this computer.
pub fn written(conn: &Connection, session: &str) -> Result<Option<Written>> {
    let Some(path) = steps::transcript(conn, session)?.0 else { return Ok(None) };
    let size = conn
        .prepare_cached("SELECT size FROM context WHERE session = ?1")?
        .query_row([session], |r| r.get(0))
        .optional()?
        .flatten();
    Ok(Some(Written { agent: Agent::of_source(&path), path, size }))
}

/// Claude Code tells its add-on how large the window is, and writes it down nowhere.
pub fn sized(conn: &Connection, session: &str, size: i64) -> Result<()> {
    let size = Some(sane(size)).filter(|size| *size > 0);
    let changed = conn
        .prepare_cached("INSERT INTO context VALUES (?1, 0, NULL, ?2) ON CONFLICT(session) DO UPDATE SET size = excluded.size WHERE size IS NOT excluded.size")?
        .execute((session, size))?;
    if changed > 0 {
        conn.execute("UPDATE node SET at = at WHERE id = ?1", [session])?; // Teammates ask for sessions that changed.
    }
    Ok(())
}

impl Written {
    /// Reads it, which can take a while. None when the transcript is gone or has no numbers.
    pub fn read(&self) -> Res<Option<Breakdown>> {
        let mut tally = Tally { size: self.size, ..Tally::default() };
        if self.agent == Agent::OpenCode {
            let Some((db, session)) = self.path.rsplit_once('#') else { return Ok(None) };
            opencode::each(Path::new(db), session, |_, kind, data, parts| tally.message(kind, data, parts))?;
        } else {
            let Some(path) = steps::file(&self.path) else { return Ok(None) };
            let (mut reader, mut line) = (open(&path, 0)?, Vec::new());
            while reader.read_until(b'\n', &mut line)? > 0 {
                if let Ok(row) = serde_json::from_slice(&line) {
                    tally.row(self.agent, &row);
                }
                line.clear();
            }
        }
        Ok(tally.breakdown())
    }
}

/// One answer, with the letters that it read.
struct Answer {
    id: String,
    tokens: Tokens,
    read: Each,
}

/// What one answer changed.
struct Grew {
    by: Each,
    /// All that stood in the window then.
    used: i64,
    /// How much of it came from the cache, of a hundred.
    cached: i64,
}

#[derive(Default)]
struct Tally {
    size: Option<i64>,
    /// The tokens that stand in the window.
    now: Each,
    /// The letters since the last answer that the next one reads, and those that the present one wrote.
    read: Each,
    wrote: Each,
    /// The present answer thought, and does not always say how much.
    thought: bool,
    /// The present answer.
    answer: Option<Answer>,
    /// One for each answer before it.
    grew: Vec<Grew>,
    /// What each tool call is, by its id.
    calls: HashMap<String, Part>,
    /// Copilot's last record, until its message says that it is not that of a sub-agent.
    record: (String, Tokens),
}

impl Tally {
    /// An answer can stand in several rows, each with the numbers so far.
    fn answers(&mut self, id: &str, tokens: Tokens) {
        if tokens.total() == 0 {
            return;
        }
        if let Some(answer) = self.answer.as_mut().filter(|answer| answer.id == id) {
            if tokens.total() >= answer.tokens.total() {
                answer.tokens = tokens;
            }
            return;
        }
        self.settle();
        self.answer = Some(Answer { id: id.into(), tokens, read: std::mem::take(&mut self.read) });
    }

    /// Puts the present answer into the window.
    fn settle(&mut self) {
        let Some(Answer { tokens, read, .. }) = self.answer.take() else { return };
        let (before, held) = (self.now, self.now.iter().sum::<i64>());
        let input = tokens.total() - tokens.output;
        let add = |to: &mut Each, n: i64, letters: &Each, most: i64, rest: Part| {
            let named = n.min(letters.iter().sum::<i64>() * most / LETTERS);
            share(named, letters).into_iter().zip(to.iter_mut()).for_each(|(n, to)| *to += n);
            to[rest as usize] += n - named;
        };
        if held == 0 {
            add(&mut self.now, input, &read, 1, Part::System);
        } else if input >= held {
            // Code can need twice as many tokens as plain words.
            add(&mut self.now, input - held, &read, 2, Part::Notices);
        } else {
            // Thoughts of earlier turns are the first that an agent leaves out.
            let gone = held - input;
            let thoughts = gone.min(self.now[Part::Thinking as usize]);
            self.now[Part::Thinking as usize] -= thoughts;
            let gone = share(gone - thoughts, &self.now);
            self.now.iter_mut().zip(gone).for_each(|(now, gone)| *now -= gone);
        }
        let wrote = std::mem::take(&mut self.wrote);
        let said = wrote.iter().sum::<i64>() / LETTERS;
        let thought = if tokens.reasoning > 0 {
            tokens.reasoning
        } else if self.thought {
            tokens.output - said
        } else {
            0
        };
        let thought = thought.clamp(0, tokens.output);
        self.thought = false;
        self.now[Part::Thinking as usize] += thought;
        add(&mut self.now, tokens.output - thought, &wrote, i64::MAX >> 40, Part::Messages);
        let by = std::array::from_fn(|ix| self.now[ix] - before[ix]);
        self.grew.push(Grew {
            by,
            used: tokens.total(),
            cached: if input > 0 { tokens.cached * 100 / input } else { 0 },
        });
    }

    /// The session was made shorter, and begins again with what stands after this.
    fn shorter(&mut self) {
        *self = Self { size: self.size, calls: std::mem::take(&mut self.calls), ..Self::default() };
    }

    fn reads(&mut self, part: Part, text: &Value) {
        self.read[part as usize] += letters(text);
    }

    fn writes(&mut self, part: Part, text: &Value) {
        self.wrote[part as usize] += letters(text);
    }

    fn calls(&mut self, id: &Value, name: &Value, input: &Value) {
        let name = name.as_str().unwrap_or_default();
        let part = match tool(name, input).0 {
            Kind::Ran => Part::Shell,
            Kind::Read | Kind::Changed => Part::Files,
            _ if name.eq_ignore_ascii_case("skill") => Part::Skills,
            _ => Part::Tools,
        };
        self.writes(part, input);
        if let Some(id) = id.as_str() {
            self.calls.insert(id.into(), part);
        }
    }

    fn returns(&mut self, id: &Value, output: &Value) {
        let part = id.as_str().and_then(|id| self.calls.get(id)).copied().unwrap_or(Part::Tools);
        self.reads(part, output);
    }

    fn row(&mut self, agent: Agent, row: &Value) {
        match agent {
            Agent::Claude | Agent::Cline if row["isSidechain"] != true => self.claude(row),
            Agent::Codex => self.codex(row),
            Agent::Copilot if !row["agentId"].is_string() || row["type"] == "session.usage_record" => self.copilot(row),
            _ => {} // The others write down no tokens.
        }
    }

    fn claude(&mut self, row: &Value) {
        let (message, content) = (&row["message"], &row["message"]["content"]);
        let parts = || content.as_array().into_iter().flatten();
        match row["type"].as_str() {
            Some("system") if row["subtype"] == "compact_boundary" => self.shorter(),
            Some("assistant") => {
                let id = message["id"].as_str().or(row["uuid"].as_str()).unwrap_or_default();
                self.answers(id, anthropic(&message["usage"]));
                for part in parts() {
                    match part["type"].as_str() {
                        Some("tool_use") => self.calls(&part["id"], &part["name"], &part["input"]),
                        Some("thinking" | "redacted_thinking") => self.thought = true,
                        _ => self.writes(Part::Messages, &part["text"]),
                    }
                }
            }
            Some("user") => {
                let said = |text: &Value| match text.as_str() {
                    Some(text) if row["isMeta"] == true && text.starts_with("Base directory for this skill") => {
                        Part::Skills
                    }
                    _ if row["isMeta"] == true => Part::Notices,
                    _ => Part::Messages,
                };
                if content.is_string() {
                    self.reads(said(content), content);
                }
                for part in parts() {
                    if part["type"] == "tool_result" {
                        self.returns(&part["tool_use_id"], &part["content"]);
                    } else {
                        self.reads(said(&part["text"]), part);
                    }
                }
            }
            Some("attachment") => {
                let what = &row["attachment"];
                let part = match what["type"].as_str().unwrap_or_default() {
                    // The words that stand before everything, once more.
                    "prompt_snapshot" => return,
                    "skill_listing" | "invoked_skills" => Part::Skills,
                    "nested_memory" => Part::Rules,
                    "queued_command" => Part::Messages,
                    "agent_listing_delta" | "deferred_tools_delta" | "mcp_instructions_delta" => Part::System,
                    "file" | "edited_text_file" => Part::Files,
                    _ => Part::Notices,
                };
                self.reads(part, if what["content"].is_null() { what } else { &what["content"] });
            }
            _ => {}
        }
    }

    fn codex(&mut self, row: &Value) {
        let p = &row["payload"];
        match (row["type"].as_str(), p["type"].as_str()) {
            (Some("compacted"), _) => {
                self.shorter();
                self.reads(
                    Part::Messages,
                    if p["replacement_history"].is_null() { &p["message"] } else { &p["replacement_history"] },
                );
            }
            (Some("response_item"), Some("message")) => {
                let first = p["content"][0]["text"].as_str().unwrap_or_default().trim_start();
                match p["role"].as_str() {
                    Some("assistant") => self.writes(Part::Messages, &p["content"]),
                    Some("user") if first.starts_with("# AGENTS.md") || first.starts_with("<user_instructions>") => {
                        self.reads(Part::Rules, &p["content"])
                    }
                    Some("user") if first.starts_with('<') => self.reads(Part::Notices, &p["content"]),
                    Some("user") => self.reads(Part::Messages, &p["content"]),
                    _ => self.reads(Part::System, &p["content"]),
                }
            }
            (Some("response_item"), Some("reasoning")) => self.thought = true,
            (Some("response_item"), Some("function_call" | "custom_tool_call")) => {
                let input = if p["input"].is_null() { &p["arguments"] } else { &p["input"] };
                self.calls(&p["call_id"], &p["name"], input);
            }
            (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
                self.returns(&p["call_id"], &p["output"])
            }
            // It stands after what the answer wrote, and once more when only the limits of the subscription changed.
            (Some("event_msg"), Some("token_count")) if !p["info"]["last_token_usage"].is_null() => {
                let info = &p["info"];
                self.size = info["model_context_window"].as_i64().or(self.size);
                let total = info["total_token_usage"]["total_tokens"].to_string();
                if self.record.0 != total {
                    self.answers(&total, codex(&info["last_token_usage"]));
                    self.settle();
                    self.record.0 = total;
                }
            }
            _ => {}
        }
    }

    fn copilot(&mut self, row: &Value) {
        let d = &row["data"];
        match row["type"].as_str() {
            Some("session.compaction_complete") => self.shorter(),
            Some("system.message") => self.reads(Part::System, &d["content"]),
            Some("user.message") => self.reads(Part::Messages, &d["content"]),
            Some("session.usage_record") => {
                self.record = (d["usage"]["apiCallId"].as_str().unwrap_or_default().into(), copilot(&d["usage"]))
            }
            Some("assistant.message") => {
                if !self.record.0.is_empty() && d["apiCallId"] == *self.record.0 {
                    let (id, tokens) = std::mem::take(&mut self.record);
                    self.answers(&id, tokens);
                }
                self.thought |= d["reasoningText"].is_string();
                self.writes(Part::Messages, &d["content"]);
            }
            Some("tool.execution_start") => self.calls(&d["toolCallId"], &d["toolName"], &d["arguments"]),
            Some("tool.execution_complete") => self.returns(&d["toolCallId"], &copilot_end(d).1.into()),
            _ => {}
        }
    }

    /// One message of OpenCode with its parts.
    fn message(&mut self, kind: &str, data: &Value, parts: &[Value]) {
        match kind {
            "compaction" => self.shorter(),
            "assistant" => {
                let id = format!("{}", self.grew.len() + self.answer.is_some() as usize);
                self.answers(&id, meter::opencode(&data["tokens"]));
                for part in parts {
                    match part["type"].as_str() {
                        Some("reasoning") => self.thought = true,
                        Some("tool") => {
                            let (id, state) = (
                                ["callID", "id"].iter().map(|name| &part[*name]).find(|id| id.is_string()),
                                &part["state"],
                            );
                            let id = id.cloned().unwrap_or_else(|| "no id".into());
                            self.calls(
                                &id,
                                if part["name"].is_null() { &part["tool"] } else { &part["name"] },
                                &state["input"],
                            );
                            self.returns(
                                &id,
                                if state["output"].is_null() { &state["content"] } else { &state["output"] },
                            );
                        }
                        _ => self.writes(Part::Messages, &part["text"]),
                    }
                }
            }
            _ => {
                self.reads(Part::Messages, &data["text"]);
                self.reads(Part::Messages, &data["files"]);
                parts.iter().for_each(|part| {
                    self.reads(
                        if part["synthetic"] == true { Part::Notices } else { Part::Messages },
                        if part["text"].is_null() { part } else { &part["text"] },
                    )
                });
            }
        }
    }

    fn breakdown(mut self) -> Option<Breakdown> {
        self.settle();
        let several = self.grew.len().div_ceil(BARS).max(1);
        let bars = self.grew.chunks(several).enumerate().filter_map(|(ix, answers)| {
            let &Grew { used, cached, .. } = answers.last()?;
            let grew: Each = std::array::from_fn(|part| answers.iter().map(|one| one.by[part]).sum());
            let part = Part::ALL.into_iter().max_by_key(|part| grew[*part as usize])?;
            Some(Bar {
                answer: ix * several + answers.len(),
                part,
                added: grew.iter().sum::<i64>().max(0),
                used,
                cached,
            })
        });
        let bars: Vec<_> = bars.collect();
        let parts = Part::ALL.into_iter().zip(self.now).filter(|(_, n)| *n > 0).collect();
        (!bars.is_empty()).then_some(Breakdown { size: self.size, parts, bars })
    }
}

/// Shares `n` by weight. The shares add up to it exactly, and none is above its weight when `n` is not above all of them.
fn share(n: i64, weights: &Each) -> Each {
    let all = weights.iter().sum::<i64>().max(1) as i128;
    let (mut upto, mut given) = (0i128, 0);
    weights.map(|weight| {
        upto += weight as i128;
        let until = (n as i128 * upto / all) as i64;
        until - std::mem::replace(&mut given, until)
    })
}

/// About how long the text in a value is, where a picture counts the same whatever its size.
fn letters(value: &Value) -> i64 {
    match value {
        Value::String(text) if text.starts_with("data:") => PICTURE,
        Value::String(text) => text.len() as i64,
        Value::Array(all) => all.iter().map(letters).sum(),
        Value::Object(all) if matches!(all.get("type").and_then(Value::as_str), Some("image" | "input_image")) => {
            PICTURE
        }
        Value::Object(all) => all.iter().filter(|(name, _)| *name != "type").map(|(_, value)| letters(value)).sum(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
