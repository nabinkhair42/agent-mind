//! What an agent does at this moment. It is for the page on screen only: it stays in memory and never gets into the
//! graph. Every source, a transcript that grows or an agent's own stream, tells the same few things ([`Did`]), and a
//! [`Turn`] makes one picture of them ([`Live`]).

use crate::ingest::{Agent, Event, claude_running, said, texts};
use crate::models::is_id;
use crate::pictures;
use crate::secrets::{clean, unfinished};
use crate::steps::{self, Kind, Step, thought, thought_id, titled, tool};
use crate::store::{BODY, clean_body, clip};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::OnceCell;
use std::time::{SystemTime, UNIX_EPOCH};

/// One thing a source tells. An `id` is the source's own, and texts are as they come: `Turn` cleans them.
#[derive(Clone, PartialEq, Debug)]
pub enum Did {
    /// Nothing runs, and nothing told before counts. A stream begins with this, also after its connection was lost.
    Rested,
    Began,
    /// The agent's name for the turn that runs, told only when AgentMind can stop it by that name.
    Turn(String),
    /// `more` adds to the text of the same id, and otherwise this is all of it.
    Thinks { id: String, text: String, more: bool },
    Says { id: String, text: String, more: bool },
    /// It thought this, and for so many milliseconds. A second one with the same id adds what the first did not know.
    Thought { id: String, text: String, ms: Option<i64> },
    /// It uses a tool, see `steps::tool`. The same id again says it better.
    Uses { id: String, kind: Kind, about: String },
    /// It waits for the person.
    Asks(String),
    /// The thought, the words, the tool or the question with this id is over.
    Ends(String),
    /// The same for a tool that failed, with what it printed.
    Fails { id: String, output: String },
    /// The real end of the turn.
    Over,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Doing {
    /// It works, and nothing says what it does.
    Works,
    /// With the title of the thought, or empty.
    Thinks(String),
    /// What it is about can be empty.
    Uses(Kind, String),
    /// It waits for this many agents.
    Agents(usize),
    /// It waits for the person.
    Asks,
}

/// Everything here went through the secret filter.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Live {
    /// None while it does not work.
    pub doing: Option<Doing>,
    /// What it thinks, without the title. Empty when the agent keeps it to itself.
    pub thought: String,
    /// What it did since its last words, and what still runs.
    pub steps: Vec<Now>,
    /// Its last words came after these steps, or come now. They go into the conversation together.
    pub told: bool,
    /// What it says and the conversation does not have yet. Some of it can be there already.
    pub words: Vec<String>,
    /// When the turn began, in seconds since 1970.
    pub since: Option<i64>,
    /// How many seconds of that it waited for the person.
    pub waited: i64,
    /// What names the running turn for a stop. None when it cannot be stopped from AgentMind.
    pub turn: Option<String>,
    /// Why nobody can say more, as a sentence. Only for a session on another computer.
    pub note: String,
}

/// The most steps and texts that are taken from another computer.
pub const MOST_STEPS: usize = 2000;
const MOST_WORDS: usize = 100;

impl Live {
    /// What another computer sent, as far as it is believed here: through this computer's secret filter, and never long.
    pub fn checked(self, now: i64) -> Self {
        let line = |text: String| steps::checked(Step::new(Kind::Used, &text)).text;
        let doing = self.doing.map(|doing| match doing {
            Doing::Thinks(title) => Doing::Thinks(line(title)),
            Doing::Uses(kind, about) => Doing::Uses(kind, line(about)),
            other => other,
        });
        Self {
            doing,
            thought: clean_body(&self.thought),
            steps: self.steps.into_iter().take(MOST_STEPS).map(|now| Now { step: steps::checked(now.step), ..now }).collect(),
            told: self.told,
            words: self.words.iter().take(MOST_WORDS).map(|text| clean_body(text)).collect(),
            since: self.since.map(|since| since.clamp(0, now)),
            waited: self.waited.clamp(0, now),
            turn: self.turn.filter(|turn| is_id(turn)),
            note: String::new(),
        }
    }
}

/// A step of the turn that runs.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Now {
    pub step: Step,
    pub runs: bool,
}

/// Longer than a tool runs while the session itself waits. Without this, an agent that was cut off would work forever.
pub const LONGEST_TOOL: i64 = 60 * 60;

/// How long whole words are kept for the conversation to get them from the transcript, in seconds.
const KEPT: i64 = 30;

#[derive(PartialEq)]
enum What {
    Thought,
    Words,
    Tool(Kind),
    Question,
}

struct Part {
    id: String,
    what: What,
    text: String,
    began: i64,
    done: Option<i64>,
}

/// A step as its source tells it. It is cleaned once, when somebody looks at it.
struct Taken {
    id: String,
    began: i64,
    runs: bool,
    step: Step,
    shown: OnceCell<Step>,
}

/// One turn of an agent while it runs.
#[derive(Default)]
pub struct Turn {
    runs: bool,
    since: Option<i64>,
    asked: Option<i64>,
    waited: i64,
    name: Option<String>,
    parts: Vec<Part>,
    steps: Vec<Taken>,
    /// It said something after `steps`. The next step begins a new list.
    told: bool,
    /// When the source began to tell, until it said something. What was done before stands in the agent's record only.
    heard: i64,
    /// How often it said something to its end. The transcript has something new when this grows.
    pub said: u32,
    /// Its last sign of life, in seconds since 1970.
    pub last: i64,
}

impl Turn {
    /// Before anything was told: when the turn began, if one runs.
    pub fn since(began: Option<i64>) -> Self {
        Self { since: began, ..Self::default() }
    }

    pub fn runs(&self) -> bool {
        self.runs
    }

    /// How many tools run.
    pub fn tools(&self) -> usize {
        self.parts.iter().filter(|part| matches!(part.what, What::Tool(_))).count()
    }

    /// `at` is in seconds since 1970.
    pub fn take(&mut self, did: Did, at: i64) {
        self.last = self.last.max(at);
        match did {
            Did::Rested => *self = Self { said: self.said, last: self.last, heard: at, ..Self::default() },
            Did::Began => *self = Self { runs: true, since: Some(at), said: self.said, last: self.last, heard: self.heard, ..Self::default() },
            Did::Turn(name) => self.name = Some(name).filter(|name| is_id(name)),
            // Without its beginning, a piece could be the rest of a secret.
            Did::Thinks { id, more: true, .. } | Did::Says { id, more: true, .. } if !self.parts.iter().any(|part| part.id == id && part.done.is_none()) => {}
            Did::Thinks { id, text, more } => self.write(id, What::Thought, text, more, at),
            Did::Says { id, text, more } => self.write(id, What::Words, text, more, at),
            Did::Uses { id, kind, about } => {
                self.uses(&id, kind, &about, at);
                self.write(id, What::Tool(kind), about, false, at);
            }
            Did::Thought { id, text, ms } => {
                self.goes(at);
                self.thought(id, text, ms, at);
            }
            Did::Asks(id) => {
                self.write(id, What::Question, String::new(), false, at);
                self.asked.get_or_insert(at);
            }
            Did::Fails { id, output } => {
                self.take(Did::Ends(id.clone()), at);
                for taken in self.steps.iter_mut().filter(|taken| taken.id == id) {
                    (taken.step.failed, taken.step.more, taken.shown) = (true, output.clone(), OnceCell::new());
                }
            }
            Did::Ends(id) => {
                for taken in self.steps.iter_mut().filter(|taken| taken.id == id && taken.runs) {
                    (taken.runs, taken.step.ms, taken.shown) = (false, Some((at - taken.began) * 1000), OnceCell::new());
                }
                if let Some(ix) = self.parts.iter().position(|part| part.id == id && part.what == What::Thought) {
                    let part = self.parts.remove(ix);
                    self.thought(part.id, part.text, Some((at - part.began) * 1000).filter(|ms| *ms > 0), at);
                }
                for part in self.parts.iter_mut().filter(|part| part.id == id && part.done.is_none()) {
                    part.done = Some(at);
                    let says = part.what == What::Words && !part.text.trim().is_empty();
                    self.said += says as u32;
                    self.told |= says;
                }
                self.parts.retain(|part| part.done.is_none() || part.what == What::Words);
                if !self.parts.iter().any(|part| part.what == What::Question)
                    && let Some(asked) = self.asked.take()
                {
                    self.waited += (at - asked).max(0);
                }
            }
            Did::Over => {
                for part in self.parts.iter_mut().filter(|part| part.what == What::Words && part.done.is_none()) {
                    // The source did not say that they are whole, so they end where somebody stopped them.
                    part.text = unfinished(&part.text);
                    part.done = Some(at);
                    self.said += 1;
                }
                self.parts.retain(|part| part.what == What::Words);
                self.steps.clear();
                (self.runs, self.since, self.asked, self.waited, self.name) = (false, None, None, 0, None);
            }
        }
    }

    fn write(&mut self, id: String, what: What, text: String, more: bool, at: i64) {
        // The end of a turn can come before the end of its last words, and a finished text can be said again.
        let (runs, words) = (self.runs, what == What::Words);
        let again = |part: &Part| !more && part.done.is_some() && !id.is_empty() && text.starts_with(&part.text);
        if let Some(part) = self.parts.iter_mut().find(|part| words && part.what == What::Words && part.id == id && (!runs || again(part))) {
            part.text = text;
            return;
        }
        self.goes(at);
        let same = |part: &&mut Part| part.id == id && part.done.is_none() && std::mem::discriminant(&part.what) == std::mem::discriminant(&what);
        if let Some(part) = self.parts.iter_mut().find(same) {
            if more { part.text += &text } else { part.text = text }
            part.what = what;
            return;
        }
        if matches!(what, What::Thought | What::Words)
            && let Some(ix) = self.parts.iter().position(|part| part.what == What::Thought)
        {
            // Nobody said that it is whole, so it could end in a piece of a secret.
            let part = self.parts.remove(ix);
            self.thought(part.id, unfinished(&part.text), Some((at - part.began) * 1000).filter(|ms| *ms > 0), at);
        }
        self.parts.retain(|part| part.what != What::Words || part.done.is_none_or(|done| at - done < KEPT));
        self.parts.push(Part { id, what, text, began: at, done: None });
    }

    /// It works, also when it goes on by itself or its beginning was missed.
    fn goes(&mut self, at: i64) {
        if !self.runs {
            (self.runs, self.since) = (true, self.since.or(Some(at)));
        }
    }

    /// Where the step with this id stands, or the place for a new one.
    fn place(&mut self, id: &str) -> (usize, bool) {
        if let Some(ix) = self.steps.iter().position(|taken| taken.id == id && !id.is_empty()) {
            return (ix, true);
        }
        if std::mem::take(&mut self.told) {
            self.heard = 0;
            self.steps.retain(|taken| taken.runs);
        }
        (self.steps.len(), false)
    }

    /// Every file of a patch is a step of its own.
    fn uses(&mut self, id: &str, kind: Kind, about: &str, at: i64) {
        let (ix, known) = self.place(id);
        let began = if known { self.steps[ix].began } else { at };
        self.steps.retain(|taken| !known || taken.id != id);
        let texts = about.split(if kind == Kind::Changed { ", " } else { "\0" });
        let taken = texts.map(|text| Taken { id: id.into(), began, runs: true, step: Step { id: id.into(), ..Step::new(kind, text) }, shown: OnceCell::new() });
        self.steps.splice(ix..ix, taken);
    }

    fn thought(&mut self, id: String, text: String, ms: Option<i64>, at: i64) {
        let (ix, known) = self.place(&id);
        if !known {
            self.steps.push(Taken { id, began: at, runs: false, step: Step::new(Kind::Thought, ""), shown: OnceCell::new() });
        }
        let taken = &mut self.steps[ix];
        taken.step.ms = taken.step.ms.or(ms);
        if !text.is_empty() {
            taken.step.more = text;
        }
        taken.shown = OnceCell::new();
    }

    /// The steps, together with what the agent's record says about the same turn: how a tool ended, and what was done before
    /// the source began to tell.
    pub fn steps(&self, record: Option<&Turn>) -> Vec<Now> {
        // A tool is told when its call begins. What it is about comes later, from the source or from the record.
        let bare = |taken: &Taken| taken.step.text.is_empty();
        let same = |a: &Taken, b: &Taken| !a.id.is_empty() && a.id == b.id && (a.step.text == b.step.text || bare(a) || bare(b));
        let before = record.filter(|record| !record.told || self.told).into_iter().flat_map(|record| &record.steps);
        let before = before.filter(|taken| taken.began < self.heard && !self.steps.iter().any(|own| same(own, taken)));
        let own = self.steps.iter().map(|taken| record.and_then(|record| record.steps.iter().find(|known| (!known.runs || bare(taken)) && same(known, taken))).unwrap_or(taken));
        // Codex names the commands that a script ran, so the script itself is no step.
        let shown = before.chain(own).filter(|taken| taken.runs || (taken.step.kind, taken.step.text.as_str()) != (Kind::Used, "exec"));
        shown.map(|taken| Now { step: taken.shown().clone(), runs: taken.runs }).filter(|now| !steps::nothing(&now.step)).collect()
    }

    /// Its words are the last thing, whole or not.
    fn speaks(&self) -> bool {
        self.told || self.parts.iter().any(|part| part.what == What::Words && part.done.is_none())
    }

    /// What it does at this moment. None while it does not work.
    pub fn doing(&self) -> Option<Doing> {
        if !self.runs {
            return None;
        }
        let thinks = self.parts.iter().find(|part| part.what == What::Thought);
        let title = match thinks {
            Some(part) => clip(titled(&unfinished(&part.text)).0, 80),
            None => self.steps.iter().rfind(|taken| taken.step.kind == Kind::Thought && !self.speaks()).map_or(String::new(), |taken| taken.shown().text.clone()),
        };
        let step = self.parts.iter().rev().find_map(|part| if let What::Tool(kind) = part.what { Some((kind, about(kind, &part.text))) } else { None });
        let agents = self.parts.iter().filter(|part| part.what == What::Tool(Kind::Asked)).count();
        Some(match step {
            _ if self.asked.is_some() => Doing::Asks,
            _ if !title.is_empty() => Doing::Thinks(title),
            Some((Kind::Asked, _)) if agents > 1 => Doing::Agents(agents),
            Some((kind, about)) => Doing::Uses(kind, about),
            None if thinks.is_some() => Doing::Thinks(String::new()),
            None => Doing::Works,
        })
    }

    /// `now` is in seconds since 1970.
    pub fn live(&self, now: i64) -> Live {
        // As a whole each time, because a piece of a secret is not recognized.
        let shown = |part: &Part| if part.done.is_some() { clean_body(part.text.trim()) } else { clip(unfinished(&part.text).trim(), BODY) };
        let words = self.parts.iter().filter(|part| part.what == What::Words && part.done.is_none_or(|done| now - done < KEPT));
        let words = words.map(shown).filter(|text| !text.is_empty()).collect();
        if !self.runs {
            return Live { words, ..Live::default() };
        }
        let thought = self.parts.iter().rfind(|part| part.what == What::Thought).map(shown).unwrap_or_default();
        Live { doing: self.doing(), thought: titled(&thought).1.into(), steps: self.steps(None), told: self.speaks(), words, since: self.since, waited: self.waited, turn: self.name.clone(), note: String::new() }
    }
}

impl Taken {
    fn shown(&self) -> &Step {
        self.shown.get_or_init(|| steps::shown(self.step.clone()))
    }
}

/// The time in seconds since 1970.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
}

/// The same for a time as agents write it, such as `2026-01-02T03:04:05.000Z`.
pub fn seconds(at: &str) -> Option<i64> {
    thread_local!(static CLOCK: Option<Connection> = Connection::open_in_memory().ok());
    CLOCK.with(|clock| clock.as_ref()?.prepare_cached("SELECT unixepoch(?1)").ok()?.query_row([at], |row| row.get(0)).ok()?)
}

/// What a tool is about on one line, and of files only the names.
fn about(kind: Kind, text: &str) -> String {
    let line = clean(text).split_whitespace().collect::<Vec<_>>().join(" ");
    let name = |path: &str| path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
    let files = matches!(kind, Kind::Read | Kind::Changed);
    clip(&if files { line.split(", ").map(name).collect::<Vec<_>>().join(", ") } else { line }, 80)
}

/// The use of a tool, or a question when that is what the tool is for.
pub fn uses(id: &str, name: &str, input: &Value) -> Did {
    match name.to_lowercase().as_str() {
        "askuserquestion" | "exitplanmode" | "ask_user" | "question" | "request_user_input" => Did::Asks(id.into()),
        _ => {
            let (kind, about) = tool(name, input);
            Did::Uses { id: id.into(), kind, about }
        }
    }
}

/// What one row of a transcript tells. `helper` is true for the transcript of a sub-agent.
pub fn told(agent: Agent, row: &Value, helper: bool) -> Vec<Did> {
    let mut out = Vec::new();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let place = format!("{}{}", row["timestamp"], row["step_index"]);
    // Both stand in the transcript when they are over.
    let thinks = |out: &mut Vec<Did>| {
        let id = thought_id(row).filter(|_| agent == Agent::Codex).unwrap_or_default();
        out.extend(thought(agent, row).map(|(text, ms)| Did::Thought { id: id.into(), text, ms }));
    };
    // What the conversation shows of it, see `ingest::said`.
    let speaks = |out: &mut Vec<Did>, texts: &[&str]| {
        for (n, text) in texts.iter().enumerate() {
            if let Some(Event::Said(_, text)) = said("assistant", text, false) {
                let id = format!("{place}/{n}");
                out.extend([Did::Says { id: id.clone(), text, more: false }, Did::Ends(id)]);
            }
        }
    };
    let ends = |id: &Value, failed: bool, output: String| if failed { Did::Fails { id: text(id), output } } else { Did::Ends(text(id)) };
    match agent {
        Agent::Claude => {
            if (row["isSidechain"] == true && !helper) || row["isMeta"] == true || row["isCompactSummary"] == true {
                return out;
            }
            let content = &row["message"]["content"];
            let parts = |kind: &'static str| content.as_array().into_iter().flatten().filter(move |part| part["type"] == kind);
            match row["type"].as_str() {
                Some("user") => {
                    out.extend(parts("tool_result").map(|part| {
                        let failed = part["is_error"] == true;
                        ends(&part["tool_use_id"], failed, if failed { steps::texts(&part["content"]) } else { String::new() })
                    }));
                    if texts(content).any(|text| said("user", text, true).is_some()) || pictures::count(agent, row) > 0 {
                        out.push(Did::Began);
                    }
                }
                Some("assistant") => {
                    thinks(&mut out);
                    speaks(&mut out, &texts(content).collect::<Vec<_>>());
                    out.extend(parts("tool_use").map(|part| uses(&text(&part["id"]), &text(&part["name"]), &part["input"])));
                }
                Some("system") if row["subtype"] == "turn_duration" => out.push(Did::Over),
                _ => return out,
            }
            if claude_running(row, Some(0)).is_none() {
                out.push(Did::Over);
            }
        }
        Agent::Codex => {
            let (p, item) = (&row["payload"], &row["payload"]["item"]);
            match (row["type"].as_str(), p["type"].as_str()) {
                (Some("event_msg"), Some("task_started")) => out.push(Did::Began),
                (Some("event_msg"), Some("task_complete" | "turn_aborted")) => out.push(Did::Over),
                (Some("response_item"), Some("message")) if p["role"] == "assistant" => speaks(&mut out, &texts(&p["content"]).collect::<Vec<_>>()),
                // It only waits for a command that is there already.
                (Some("response_item"), Some("function_call")) if p["name"] == "write_stdin" => {}
                (Some("response_item"), Some("function_call" | "custom_tool_call")) => {
                    let input = p["arguments"].as_str().and_then(|text| serde_json::from_str(text).ok());
                    out.push(uses(&text(&p["call_id"]), &text(&p["name"]), input.as_ref().unwrap_or(&p["input"])));
                }
                (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
                    let output = steps::texts(&p["output"]);
                    out.push(ends(&p["call_id"], steps::exits_badly(&output), output));
                }
                _ => {
                    thinks(&mut out);
                    // Its own row says better what a step was, and names each command of a script.
                    if let Some((kind, about, output)) = steps::codex_item(item).filter(|_| p["type"] == "item_completed") {
                        let failed = matches!(item["status"].as_str(), Some("failed" | "declined"));
                        out.extend([Did::Uses { id: text(&item["id"]), kind, about }, ends(&item["id"], failed, output.into())]);
                    }
                }
            }
        }
        Agent::Copilot => {
            let d = &row["data"];
            match row["type"].as_str() {
                _ if row["agentId"].is_string() => {} // A helper of the session.
                Some("user.message") if d["agentAuthored"] != true && d["isAutopilotContinuation"] != true => out.push(Did::Began),
                Some("assistant.message") => {
                    thinks(&mut out);
                    speaks(&mut out, &[d["content"].as_str().unwrap_or_default()]);
                    // An answer that asks for no tool is the last one of its turn.
                    if d["toolRequests"].as_array().is_none_or(Vec::is_empty) {
                        out.push(Did::Over);
                    }
                }
                Some("tool.execution_start") => out.push(uses(&text(&d["toolCallId"]), &text(&d["toolName"]), &d["arguments"])),
                Some("tool.execution_complete") => {
                    let (failed, output) = steps::copilot_end(d);
                    out.push(ends(&d["toolCallId"], failed, output.into()));
                }
                Some("abort") => out.push(Did::Over),
                _ => {}
            }
        }
        // It does not write when a tool ends or a turn does: the next row says so, or an answer without a tool.
        Agent::Antigravity => {
            out.push(Did::Ends(String::new()));
            if row["source"] == "USER_EXPLICIT" {
                out.push(Did::Began);
            } else if row["type"] == "PLANNER_RESPONSE" {
                thinks(&mut out);
                let before = out.len();
                speaks(&mut out, &[row["content"].as_str().unwrap_or_default()]);
                let says = out.len() > before;
                let calls = row["tool_calls"].as_array().map(Vec::as_slice).unwrap_or_default();
                for call in calls {
                    let input = ["args", "parameters", "input"].iter().map(|name| &call[*name]).find(|input| input.is_object()).unwrap_or(&Value::Null);
                    out.push(uses("", &text(&call["name"]), input));
                }
                out.extend((says && calls.is_empty()).then_some(Did::Over));
            }
        }
        // Its own server tells, see `messaging::listen`.
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn thinks(id: &str, text: &str, more: bool) -> Did {
        Did::Thinks { id: id.into(), text: text.into(), more }
    }

    fn says(id: &str, text: &str, more: bool) -> Did {
        Did::Says { id: id.into(), text: text.into(), more }
    }

    fn after(agent: Agent, rows: &[Value]) -> Turn {
        let mut turn = Turn::default();
        for (n, row) in rows.iter().enumerate() {
            told(agent, row, false).into_iter().for_each(|did| turn.take(did, n as i64 + 1));
        }
        turn
    }

    #[test]
    fn every_agents_transcript_tells_what_runs_and_when_it_is_over() {
        let ran = |command: &str| Some(Doing::Uses(Kind::Ran, command.into()));
        let claude = |role: &str, stop: Value, part: Value| json!({ "type": role, "message": { "stop_reason": stop, "content": [part] } });
        let codex = |kind: &str, payload: Value| json!({ "type": kind, "payload": payload });
        let copilot = |kind: &str, data: Value| json!({ "type": kind, "data": data });
        let google = |kind: &str, content: &str, calls: Value| json!({ "source": "MODEL", "type": kind, "content": content, "tool_calls": calls });
        let sessions = [
            (Agent::Claude, vec![
                claude("user", Value::Null, json!({ "type": "text", "text": "Count the apples" })),
                claude("assistant", json!("tool_use"), json!({ "type": "thinking", "thinking": "I look." })),
                claude("assistant", json!("tool_use"), json!({ "type": "tool_use", "id": "a", "name": "Bash", "input": { "command": "ls" } })),
                claude("user", Value::Null, json!({ "type": "tool_result", "tool_use_id": "a", "content": "x" })),
                claude("assistant", json!("end_turn"), json!({ "type": "text", "text": "Three." })),
            ]),
            (Agent::Codex, vec![
                codex("event_msg", json!({ "type": "task_started" })),
                codex("response_item", json!({ "type": "reasoning", "summary": [{ "text": "I look." }] })),
                codex("response_item", json!({ "type": "function_call", "name": "exec_command", "call_id": "a", "arguments": "{\"cmd\":\"ls\"}" })),
                codex("response_item", json!({ "type": "function_call_output", "call_id": "a", "output": "x" })),
                codex("event_msg", json!({ "type": "task_complete" })),
            ]),
            (Agent::Copilot, vec![
                copilot("user.message", json!({ "content": "Count the apples" })),
                copilot("assistant.message", json!({ "content": "", "reasoningText": "I look.", "toolRequests": [{}] })),
                copilot("tool.execution_start", json!({ "toolCallId": "a", "toolName": "bash", "arguments": { "command": "ls" } })),
                copilot("tool.execution_complete", json!({ "toolCallId": "a" })),
                copilot("assistant.message", json!({ "content": "Three.", "toolRequests": [] })),
            ]),
            (Agent::Antigravity, vec![
                json!({ "source": "USER_EXPLICIT", "content": "Count the apples" }),
                json!({ "type": "PLANNER_RESPONSE", "thinking": "I look." }),
                google("PLANNER_RESPONSE", "", json!([{ "name": "run_command", "args": { "CommandLine": "ls" } }])),
                google("RUN_COMMAND", "x", Value::Null),
                google("PLANNER_RESPONSE", "Three.", json!([])),
            ]),
        ];
        for (agent, rows) in sessions {
            let live = |count: usize| after(agent, &rows[..count]).live(9);
            assert_eq!((live(1).doing, live(1).since), (Some(Doing::Works), Some(1)), "{agent:?}");
            // It is over when it stands there, and stays as a step.
            assert_eq!((live(2).doing, live(2).steps[0].step.more.as_str()), (Some(Doing::Works), "I look."), "{agent:?}");
            assert_eq!((live(3).doing, live(3).steps[1].runs), (ran("ls"), true), "{agent:?}");
            assert_eq!((live(4).doing, live(4).steps[1].runs, live(4).since), (Some(Doing::Works), false, Some(1)), "{agent:?}");
            assert_eq!(live(4).steps.iter().map(|now| now.step.kind).collect::<Vec<_>>(), [Kind::Thought, Kind::Ran], "{agent:?}");
            let words = if agent == Agent::Codex { vec![] } else { vec!["Three.".to_string()] };
            assert_eq!(live(5), Live { words, ..Live::default() }, "{agent:?}");
        }
    }

    #[test]
    fn steps_stay_until_the_words_that_they_led_to_and_failed_ones_say_why() {
        let uses = |id: &str, kind, about: &str| Did::Uses { id: id.into(), kind, about: about.into() };
        let shown = |steps: Vec<Now>| steps.into_iter().map(|now| format!("{} {} {} {}", now.step.text, now.runs, now.step.failed, now.step.more)).collect::<Vec<_>>();
        let mut turn = Turn::default();
        turn.take(Did::Began, 10);
        turn.take(uses("a", Kind::Ran, "make"), 10);
        turn.take(uses("b", Kind::Changed, "cart.rs, till.rs"), 11);
        turn.take(Did::Fails { id: "a".into(), output: "No rule. ghp_a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2".into() }, 13);
        assert_eq!(shown(turn.live(13).steps), ["make false true No rule. [secret removed: GitHub token]", "cart.rs true false ", "till.rs true false "]);
        assert_eq!(turn.live(13).steps[0].step.ms, Some(3000));
        turn.take(says("w", "It does not build.", false), 14);
        turn.take(Did::Ends("w".into()), 14);
        assert!(turn.live(14).told && turn.live(14).steps.len() == 3, "they go when the conversation has the words");
        turn.take(uses("c", Kind::Read, "Makefile"), 15);
        assert_eq!((shown(turn.live(15).steps), turn.live(15).told), (vec!["cart.rs true false ".into(), "till.rs true false ".into(), "Makefile true false ".into()], false));

        // A page opened at 12, so its stream does not know what was over by then, nor how a tool ended.
        let (mut stream, mut record) = (Turn::default(), Turn::default());
        [Did::Rested, Did::Began].into_iter().for_each(|did| stream.take(did, 12));
        record.take(Did::Began, 10);
        for (id, about, at) in [("a", "ls", 10), ("b", "make", 11)] {
            record.take(uses(id, Kind::Ran, about), at);
        }
        stream.take(uses("b", Kind::Ran, "make"), 12);
        record.take(Did::Ends("a".into()), 11);
        record.take(Did::Fails { id: "b".into(), output: "No rule.".into() }, 13);
        assert_eq!(shown(stream.steps(Some(&record))), ["ls false false ", "make false true No rule."]);

        // The stream told only that a command begins, and never what it is.
        stream.take(uses("c", Kind::Ran, ""), 14);
        assert_eq!(shown(stream.steps(Some(&record))).last().unwrap(), " true false ");
        record.take(uses("c", Kind::Ran, "make test"), 14);
        assert_eq!(shown(stream.steps(Some(&record))).last().unwrap(), "make test true false ");
    }

    #[test]
    fn a_stream_grows_and_whole_words_wait_for_the_conversation() {
        let mut turn = Turn::since(Some(3));
        let uses = |id: &str, name: &str, input: Value| uses(id, name, &input);
        turn.take(thinks("t", "**Counting", false), 10);
        assert_eq!((turn.live(10).doing, turn.live(10).since), (Some(Doing::Thinks(String::new())), Some(3)));
        turn.take(thinks("t", " apples**\n\nI look at", true), 11);
        assert_eq!((turn.live(11).doing, turn.live(11).thought), (Some(Doing::Thinks("Counting apples".into())), "I look".into()));
        for (id, count) in [("a", 1), ("b", 2), ("c", 3)] {
            turn.take(uses(id, "Task", json!({ "description": "Look" })), 12);
            assert_eq!(turn.tools(), count);
        }
        turn.take(says("w", "There are", false), 13);
        assert_eq!((turn.live(13).doing, turn.live(13).words), (Some(Doing::Agents(3)), vec!["There".to_string()]));
        turn.take(says("w", " three.", true), 14);
        turn.take(Did::Ends("w".into()), 14);
        assert_eq!((turn.said, turn.live(18).words), (1, vec!["There are three.".to_string()]));
        turn.take(says("w", "There are three.", false), 18);
        assert_eq!((turn.said, turn.live(18).words), (1, vec!["There are three.".to_string()]), "it is said again");
        assert!(turn.live(14 + KEPT).words.is_empty(), "by then the conversation has it, or never gets it");
        // The time in which it waits for the person is not its own.
        turn.take(uses("q", "AskUserQuestion", json!({})), 20);
        assert_eq!(turn.live(25).doing, Some(Doing::Asks));
        turn.take(Did::Ends("q".into()), 27);
        assert_eq!((turn.live(27).waited, turn.live(27).doing), (7, Some(Doing::Agents(3))));
        // The end can come before the end of the last words. Then the last one can be a piece of a secret.
        turn.take(says("x", "Done. ghp_a1B2a1B2", false), 28);
        turn.take(Did::Over, 28);
        let live = turn.live(29);
        assert_eq!((live.doing, live.words.last().cloned(), live.since, turn.said), (None, Some("Done.".to_string()), None, 2));
        turn.take(says("x", "Done. Bye.", false), 29);
        turn.take(Did::Ends("x".into()), 29);
        let live = turn.live(29);
        assert_eq!((live.doing, &live.words[..], turn.said), (None, &["There are three.".to_string(), "Done. Bye.".into()][..], 2));
        turn.take(uses("r", "Read", json!({ "file_path": "C:\\shop\\cart.rs" })), 30);
        assert_eq!((turn.live(30).doing, turn.live(30).since), (Some(Doing::Uses(Kind::Read, "cart.rs".into())), Some(30)));
        turn.take(Did::Rested, 31);
        assert_eq!(turn.live(31), Live::default());
    }

    #[test]
    fn a_secret_that_comes_in_two_pieces_is_never_shown() {
        let secret = format!("ghp_{}", "a1B2".repeat(10));
        let whole = format!("The key {secret} is old.");
        for at in 0..=whole.len() {
            let (begin, rest) = whole.split_at(at);
            for (first, next, id) in [(thinks("t", begin, false), thinks("t", rest, true), "t"), (says("w", begin, false), says("w", rest, true), "w")] {
                let mut turn = Turn::default();
                let shown = |turn: &Turn| [turn.live(1).thought, turn.live(1).words.concat(), turn.live(1).steps.into_iter().map(|now| now.step.more).collect()].concat();
                for did in [first, next.clone()] {
                    turn.take(did, 1);
                    let shown = shown(&turn);
                    assert!(!shown.contains("hp_") && !shown.contains("a1B2"), "{at}: {shown}");
                }
                turn.take(Did::Ends(id.into()), 1);
                assert_eq!(shown(&turn), "The key [secret removed: GitHub token] is old.");
                // A piece that comes too late, or whose beginning was missed.
                turn.take(next, 1);
                assert_eq!(shown(&turn), "The key [secret removed: GitHub token] is old.");
            }
            let mut turn = Turn::default();
            turn.take(uses("a", "bash", &json!({ "command": format!("curl -H 'Authorization: Bearer {secret}'") })), 1);
            assert_eq!(turn.live(1).doing, Some(Doing::Uses(Kind::Ran, "curl -H 'Authorization: Bearer [secret removed: GitHub token]'".into())));
        }
    }

    #[test]
    fn a_picture_from_another_computer_is_not_believed() {
        let step = |text: &str, more: &str| Step { ms: Some(i64::MAX), more: more.into(), ..Step::new(Kind::Ran, text) };
        let now = Now { step: step(&format!("a\n{}", "b ".repeat(400)), "password=zebrafish1"), runs: true };
        let sent = Live {
            doing: Some(Doing::Thinks("password=zebrafish1".into())),
            steps: vec![now; MOST_STEPS + 1],
            words: vec!["password=zebrafish1".into(); MOST_WORDS + 1],
            since: Some(i64::MAX),
            waited: -5,
            turn: Some("a\nb".into()),
            note: "Look here.".into(),
            ..Live::default()
        };
        let live = sent.checked(100);
        assert!(!format!("{live:?}").contains("zebrafish1") && live.turn.is_none());
        assert_eq!((live.steps.len(), live.words.len(), live.since, live.waited, live.note.as_str()), (MOST_STEPS, MOST_WORDS, Some(100), 0, ""));
        let step = &live.steps[0].step;
        assert!(step.ms.is_none() && step.text.starts_with("a b") && step.text.chars().count() <= 301, "{step:?}");
        // An older or a newer AgentMind leaves out or adds something.
        assert_eq!(serde_json::from_str::<Live>(r#"{"told":true,"later":1}"#).unwrap(), Live { told: true, ..Live::default() });
    }
}
