//! What an agent does at this moment. It is for the page on screen only: it stays in memory and never gets into the
//! graph. Every source, a transcript that grows or an agent's own stream, tells the same few things ([`Did`]), and a
//! [`Turn`] makes one picture of them ([`Live`]).

use crate::ingest::{Agent, claude_running, said, texts};
use crate::pictures;
use crate::secrets::{clean, unfinished};
use crate::steps::{Kind, thought, titled, tool};
use crate::store::{BODY, clean_body, clip};
use rusqlite::Connection;
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

/// One thing a source tells. An `id` is the source's own, and texts are as they come: `Turn` cleans them.
#[derive(Clone, PartialEq, Debug)]
pub enum Did {
    /// Nothing runs, and nothing told before counts. A stream begins with this, also after its connection was lost.
    Rested,
    Began,
    /// `more` adds to the text of the same id, and otherwise this is all of it.
    Thinks { id: String, text: String, more: bool },
    Says { id: String, text: String, more: bool },
    /// It said something to its end, which is in the transcript.
    Said,
    /// It uses a tool, see `steps::tool`. The same id again says it better.
    Uses { id: String, kind: Kind, about: String },
    /// It waits for the person.
    Asks(String),
    /// The thought, the words, the tool or the question with this id is over.
    Ends(String),
    /// The real end of the turn.
    Over,
}

#[derive(Clone, PartialEq, Debug)]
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
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Live {
    /// None while it does not work.
    pub doing: Option<Doing>,
    /// What it thinks, without the title. Empty when the agent keeps it to itself.
    pub thought: String,
    /// What it says and the conversation does not have yet. Some of it can be there already.
    pub words: Vec<String>,
    /// When the turn began, in seconds since 1970.
    pub since: Option<i64>,
    /// How many seconds of that it waited for the person.
    pub waited: i64,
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
    done: Option<i64>,
}

/// One turn of an agent while it runs.
#[derive(Default)]
pub struct Turn {
    runs: bool,
    since: Option<i64>,
    asked: Option<i64>,
    waited: i64,
    parts: Vec<Part>,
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
            Did::Rested => *self = Self { said: self.said, last: self.last, ..Self::default() },
            Did::Began => *self = Self { runs: true, since: Some(at), said: self.said, last: self.last, ..Self::default() },
            // Without its beginning, a piece could be the rest of a secret.
            Did::Thinks { id, more: true, .. } | Did::Says { id, more: true, .. } if !self.parts.iter().any(|part| part.id == id && part.done.is_none()) => {}
            Did::Thinks { id, text, more } => self.write(id, What::Thought, text, more, at),
            Did::Says { id, text, more } => self.write(id, What::Words, text, more, at),
            Did::Uses { id, kind, about } => self.write(id, What::Tool(kind), about, false, at),
            Did::Asks(id) => {
                self.write(id, What::Question, String::new(), false, at);
                self.asked.get_or_insert(at);
            }
            Did::Said => {
                self.said += 1;
                self.parts.retain(|part| part.what != What::Thought);
            }
            Did::Ends(id) => {
                for part in self.parts.iter_mut().filter(|part| part.id == id && part.done.is_none()) {
                    part.done = Some(at);
                    self.said += (part.what == What::Words) as u32;
                }
                self.parts.retain(|part| part.done.is_none() || matches!(part.what, What::Thought | What::Words));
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
                (self.runs, self.since, self.asked, self.waited) = (false, None, None, 0);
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
        if !self.runs {
            // It goes on by itself, or its beginning was missed.
            (self.runs, self.since) = (true, self.since.or(Some(at)));
        }
        let same = |part: &&mut Part| part.id == id && part.done.is_none() && std::mem::discriminant(&part.what) == std::mem::discriminant(&what);
        if let Some(part) = self.parts.iter_mut().find(same) {
            if more { part.text += &text } else { part.text = text }
            part.what = what;
            return;
        }
        let writes = matches!(what, What::Thought | What::Words);
        self.parts.retain(|part| match part.what {
            What::Thought => !writes,
            What::Words => part.done.is_none_or(|done| at - done < KEPT),
            _ => true,
        });
        self.parts.push(Part { id, what, text, done: None });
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
        let thought = self.parts.iter().rfind(|part| part.what == What::Thought).map(shown);
        let (title, text) = thought.as_deref().map(titled).unwrap_or_default();
        let step = self.parts.iter().rev().find_map(|part| if let What::Tool(kind) = part.what { Some((kind, about(kind, &part.text))) } else { None });
        let agents = self.parts.iter().filter(|part| part.what == What::Tool(Kind::Asked)).count();
        let doing = match step {
            _ if self.asked.is_some() => Doing::Asks,
            _ if !title.is_empty() => Doing::Thinks(clip(title, 80)),
            Some((Kind::Asked, _)) if agents > 1 => Doing::Agents(agents),
            Some((kind, about)) => Doing::Uses(kind, about),
            None if thought.is_some() => Doing::Thinks(String::new()),
            None => Doing::Works,
        };
        Live { doing: Some(doing), thought: text.into(), words, since: self.since, waited: self.waited }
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
    let speaks = |text: &Value| text.as_str().is_some_and(|text| !text.trim().is_empty());
    // It stands in the transcript when it is over.
    let thinks = |out: &mut Vec<Did>| {
        if let Some((text, _)) = thought(agent, row) {
            out.extend([Did::Thinks { id: String::new(), text, more: false }, Did::Ends(String::new())]);
        }
    };
    match agent {
        Agent::Claude => {
            if (row["isSidechain"] == true && !helper) || row["isMeta"] == true || row["isCompactSummary"] == true {
                return out;
            }
            let content = &row["message"]["content"];
            let parts = |kind: &'static str| content.as_array().into_iter().flatten().filter(move |part| part["type"] == kind);
            match row["type"].as_str() {
                Some("user") => {
                    out.extend(parts("tool_result").map(|part| Did::Ends(text(&part["tool_use_id"]))));
                    if texts(content).any(|text| said("user", text, true).is_some()) || pictures::count(agent, row) > 0 {
                        out.push(Did::Began);
                    }
                }
                Some("assistant") => {
                    thinks(&mut out);
                    out.extend(texts(content).any(|text| !text.trim().is_empty()).then_some(Did::Said));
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
            let p = &row["payload"];
            match (row["type"].as_str(), p["type"].as_str()) {
                (Some("event_msg"), Some("task_started")) => out.push(Did::Began),
                (Some("event_msg"), Some("task_complete" | "turn_aborted")) => out.push(Did::Over),
                (Some("response_item"), Some("reasoning")) => thinks(&mut out),
                (Some("response_item"), Some("message")) if p["role"] == "assistant" => out.push(Did::Said),
                (Some("response_item"), Some("function_call" | "custom_tool_call")) => {
                    let input = p["arguments"].as_str().and_then(|text| serde_json::from_str(text).ok());
                    out.push(uses(&text(&p["call_id"]), &text(&p["name"]), input.as_ref().unwrap_or(&p["input"])));
                }
                (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => out.push(Did::Ends(text(&p["call_id"]))),
                _ => {}
            }
        }
        Agent::Copilot => {
            let d = &row["data"];
            match row["type"].as_str() {
                _ if row["agentId"].is_string() => {} // A helper of the session.
                Some("user.message") if d["agentAuthored"] != true && d["isAutopilotContinuation"] != true => out.push(Did::Began),
                Some("assistant.message") => {
                    thinks(&mut out);
                    out.extend(speaks(&d["content"]).then_some(Did::Said));
                    // An answer that asks for no tool is the last one of its turn.
                    if d["toolRequests"].as_array().is_none_or(Vec::is_empty) {
                        out.push(Did::Over);
                    }
                }
                Some("tool.execution_start") => out.push(uses(&text(&d["toolCallId"]), &text(&d["toolName"]), &d["arguments"])),
                Some("tool.execution_complete") => out.push(Did::Ends(text(&d["toolCallId"]))),
                Some("abort") => out.push(Did::Over),
                _ => {}
            }
        }
        // It does not write when a tool ends or a turn does: the next row says so, or an answer without a tool.
        Agent::Antigravity => {
            out.push(Did::Ends("step".into()));
            if row["source"] == "USER_EXPLICIT" {
                out.push(Did::Began);
            } else if row["type"] == "PLANNER_RESPONSE" {
                thinks(&mut out);
                let says = speaks(&row["content"]);
                out.extend(says.then_some(Did::Said));
                let calls = row["tool_calls"].as_array().map(Vec::as_slice).unwrap_or_default();
                for call in calls {
                    let input = ["args", "parameters", "input"].iter().map(|name| &call[*name]).find(|input| input.is_object()).unwrap_or(&Value::Null);
                    out.push(uses("step", &text(&call["name"]), input));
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
            assert_eq!((live(2).doing, live(2).thought.as_str()), (Some(Doing::Thinks(String::new())), "I look."), "{agent:?}");
            assert_eq!(live(3).doing, ran("ls"), "{agent:?}");
            assert_eq!((live(4).doing, live(4).since), (Some(Doing::Thinks(String::new())), Some(1)), "{agent:?}");
            assert_eq!(live(5), Live::default(), "{agent:?}");
        }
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
                let shown = |turn: &Turn| [turn.live(1).thought, turn.live(1).words.concat()].concat();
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
}
