//! The list of things to do that an agent keeps while it works, as the newest rows of its transcript say it. It is read when
//! somebody asks and never stored.

use crate::ingest::{Agent, open_alone, packed};
use crate::live::seconds;
use crate::steps::{Kind, Step};
use crate::{cursor, grok, steps};
use regex::{Regex, bytes};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::BufRead;
use std::path::Path;
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum State {
    Open,
    Now,
    Done,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Todo {
    /// By which a later row names it.
    #[serde(skip)]
    id: String,
    pub text: String,
    pub state: State,
}

// shortcut: a list from before the last 64 MB of a transcript is not found, read all of it if such long sessions matter.
const BACK: u64 = 64 << 20;

/// What the list in the transcript of a session of this computer says now. Empty when its agent keeps none, or in a form not known here.
pub(crate) fn todos(agent: Agent, path: &str) -> Vec<Todo> {
    if agent == Agent::OpenCode {
        return path.rsplit_once('#').and_then(|(db, id)| of_opencode(Path::new(db), id).ok()).unwrap_or_default();
    }
    List::until(agent, path, None).all
}

/// The name of a tool without the program that brings it, when that is the app of Claude Code.
pub fn short(name: &str) -> String {
    let name = name.trim_start_matches("mcp__").trim_start_matches("ccd_turn").trim_start_matches("__");
    name.trim().to_ascii_lowercase().replace(['_', '-'], "")
}

/// Whether a step only changed the list.
pub fn changed(step: &Step) -> bool {
    step.kind == Kind::Used
        && matches!(
            short(&step.text).as_str(),
            "todowrite" | "taskcreate" | "taskupdate" | "updateplan" | "updatetodo" | "updatetodos" | "managetodolist"
        )
}

/// Whether a step is one with which the app of Claude Code ends a turn. It says nothing to a person.
pub fn ends(step: &Step) -> bool {
    step.kind == Kind::Used && step.text.starts_with("ccd_turn ") && short(&step.text) == "wrapup"
}

/// The most of a list that is shown.
const MOST: usize = 100;

/// The list as it may be shown: without secrets, and never long.
pub fn checked(all: &[Todo]) -> Vec<Todo> {
    let line = |text: &str| steps::checked(Step::new(Kind::Used, text)).text;
    all.iter().take(MOST).map(|todo| Todo { id: String::new(), text: line(&todo.text), state: todo.state }).collect()
}

/// The list as Markdown, for the step that changed it, and back.
pub fn as_text(all: &[Todo]) -> String {
    let mark = |state| match state {
        State::Open => ' ',
        State::Now => '~',
        State::Done => 'x',
    };
    all.iter().map(|todo| format!("- [{}] {}\n", mark(todo.state), todo.text)).collect()
}

pub fn from_text(text: &str) -> Vec<Todo> {
    let lines =
        text.lines().filter_map(|line| line.trim().strip_prefix("- [")).filter_map(|line| line.split_once("] "));
    let state = |mark| match mark {
        "x" | "X" => State::Done,
        "~" => State::Now,
        _ => State::Open,
    };
    lines.map(|(mark, text)| Todo { id: String::new(), text: text.into(), state: state(mark) }).collect()
}

/// When the list changed, for an agent whose rows have no time.
pub const UNKNOWN: i64 = i64::MAX;

impl List {
    /// The list as the rows of a transcript say it that begin before `end`.
    pub fn until(agent: Agent, path: &str, end: Option<u64>) -> Self {
        let Some(file) = steps::file(path) else { return Self::default() };
        let last = file.metadata().map_or(0, |meta| meta.len()).min(end.unwrap_or(u64::MAX));
        let from = if packed(&file) { 0 } else { last.saturating_sub(BACK) };
        open_alone(&file, from).map_or_else(|_| Self::default(), |rows| Self::read(agent, rows, from, end))
    }

    /// The same for `rows` that begin at `at`.
    pub(crate) fn read(agent: Agent, mut rows: impl BufRead, mut at: u64, end: Option<u64>) -> Self {
        let (mut list, mut line) = (Self::default(), Vec::new());
        while end.is_none_or(|end| at < end) && rows.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
            if NAMES.is_match(&line) {
                list.row(agent, &serde_json::from_slice(&line).unwrap_or_default());
            }
            at += line.len() as u64;
            line.clear();
        }
        list
    }
}

static NAMES: LazyLock<bytes::Regex> =
    LazyLock::new(|| bytes::Regex::new("(?i)todo|TaskCreate|TaskUpdate|Task #|update_plan").expect("a valid pattern"));

/// The list of a session of OpenCode, which its database keeps.
pub fn of_opencode(db: &Path, session: &str) -> rusqlite::Result<Vec<Todo>> {
    let theirs = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    let mut stmt = theirs.prepare("SELECT content, status FROM todo WHERE session_id = ?1 ORDER BY position")?;
    let all = stmt.query_map([session], |r| {
        Ok(Todo { id: String::new(), text: r.get(0)?, state: state(&r.get::<_, String>(1)?) })
    })?;
    all.collect()
}

fn state(name: &str) -> State {
    match name {
        "completed" | "done" | "cancelled" => State::Done,
        "in_progress" | "in-progress" => State::Now,
        _ => State::Open,
    }
}

/// The list while the rows of a transcript come in.
#[derive(Default)]
pub struct List {
    pub all: Vec<Todo>,
    /// When it changed last, in seconds since 1970.
    pub changed: Option<i64>,
    /// The calls that make a new one and have not come back with its number.
    made: Vec<String>,
}

impl List {
    /// Whether the row changed the list.
    pub fn row(&mut self, agent: Agent, row: &Value) -> bool {
        let before = self.all.clone();
        self.take(agent, row);
        let changed = self.all != before;
        if changed {
            self.changed = Some(row["timestamp"].as_str().and_then(seconds).unwrap_or(UNKNOWN));
        }
        changed
    }

    fn take(&mut self, agent: Agent, row: &Value) {
        let parts = |kind: &'static str| {
            row["message"]["content"].as_array().into_iter().flatten().filter(move |part| part["type"] == kind)
        };
        match agent {
            Agent::Claude if row["isSidechain"] == true => {}
            Agent::Claude => {
                for part in parts("tool_use") {
                    self.tool(
                        part["name"].as_str().unwrap_or_default(),
                        part["id"].as_str().unwrap_or_default(),
                        &part["input"],
                    );
                }
                for part in parts("tool_result") {
                    self.numbered(part["tool_use_id"].as_str().unwrap_or_default(), &steps::texts(&part["content"]));
                }
            }
            Agent::Codex if row["type"] == "response_item" && row["payload"]["type"] == "function_call" => {
                let input = row["payload"]["arguments"]
                    .as_str()
                    .and_then(|text| serde_json::from_str(text).ok())
                    .unwrap_or_default();
                self.tool(row["payload"]["name"].as_str().unwrap_or_default(), "", &input);
            }
            Agent::Copilot if row["type"] == "tool.execution_start" && !row["agentId"].is_string() => {
                self.tool(row["data"]["toolName"].as_str().unwrap_or_default(), "", &row["data"]["arguments"]);
            }
            Agent::Cursor => cursor::tools(row).for_each(|tool| self.tool(tool.name, tool.id, tool.input)),
            Agent::Grok => grok::tools(row).for_each(|tool| self.tool(tool.name, tool.id, tool.input)),
            _ => {}
        }
    }

    fn tool(&mut self, name: &str, call: &str, input: &Value) {
        let text = |value: &Value, names: &[&str]| {
            names.iter().find_map(|name| value[*name].as_str()).unwrap_or_default().to_string()
        };
        let id = |value: &Value| value.as_str().map_or_else(|| value.to_string(), String::from);
        match short(name).as_str() {
            "taskcreate" => {
                self.made.push(call.into());
                self.all.push(Todo {
                    id: format!("call {call}"),
                    text: text(input, &["subject", "description"]),
                    state: State::Open,
                });
            }
            "taskupdate" => {
                let wanted = id(&input["taskId"]);
                if input["status"] == "deleted" {
                    self.all.retain(|todo| todo.id != wanted);
                } else if let Some(todo) = self.all.iter_mut().find(|todo| todo.id == wanted) {
                    todo.state = input["status"].as_str().map_or(todo.state, state);
                    todo.text = input["subject"].as_str().map_or(todo.text.clone(), String::from);
                }
            }
            "todowrite" | "updateplan" | "updatetodo" | "managetodolist" | "updatetodos" => {
                let list = ["todos", "plan", "todoList", "items"].iter().find_map(|name| input[*name].as_array());
                let Some(list) = list else {
                    match input["todos"].as_str() {
                        Some(text) => self.all = from_text(text),
                        None => self.advance(input),
                    }
                    return;
                };
                let new = list.iter().map(|one| Todo {
                    id: id(&one["id"]),
                    text: text(one, &["content", "step", "title"]),
                    state: state(one["status"].as_str().unwrap_or_default()),
                });
                if input["merge"] != true {
                    self.all = new.collect();
                    return;
                }
                for new in new {
                    match self.all.iter_mut().find(|todo| todo.id == new.id) {
                        Some(todo) if new.text.is_empty() => todo.state = new.state,
                        Some(todo) => *todo = new,
                        None => self.all.push(new),
                    }
                }
            }
            _ => {}
        }
    }

    /// The app of Claude Code sends the list once and then only what is over and what begins, by their places from 1 on.
    fn advance(&mut self, input: &Value) {
        let place = |value: &Value| value.as_u64().and_then(|n| usize::try_from(n).ok()?.checked_sub(1));
        if input["advance"] == true {
            self.all.iter_mut().filter(|todo| todo.state == State::Now).for_each(|todo| todo.state = State::Done);
            if let Some(next) = self.all.iter_mut().find(|todo| todo.state == State::Open) {
                next.state = State::Now;
            }
        }
        for done in input["done"].as_array().into_iter().flatten().filter_map(place) {
            self.all.get_mut(done).into_iter().for_each(|todo| todo.state = State::Done);
        }
        if let Some(next) = place(&input["start"]).and_then(|at| self.all.get_mut(at)) {
            next.state = State::Now;
        }
    }

    /// Claude Code says the number of a new one only in what comes back: "Task #3 created …".
    fn numbered(&mut self, call: &str, output: &str) {
        static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Task #(\w+)").expect("a valid pattern"));
        let Some(at) = self.made.iter().position(|made| made == call) else { return };
        self.made.remove(at);
        if let (Some(todo), Some(number)) =
            (self.all.iter_mut().find(|todo| todo.id == format!("call {call}")), NUMBER.captures(output))
        {
            todo.id = number[1].into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(agent: Agent, rows: &[Value]) -> String {
        let mut list = List::default();
        for row in rows {
            list.row(agent, row);
        }
        let sign = |state: &State| match state {
            State::Open => "-",
            State::Now => ">",
            State::Done => "x",
        };
        list.all.iter().map(|todo| format!("{}{}", sign(&todo.state), todo.text)).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_list_of_each_agent_says_what_is_open() {
        let uses = |id: &str, name: &str, input: Value| json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":name,"input":input}]}});
        let back = |id: &str, text: &str| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":text}]}});
        let list = json!([{"content":"Tests","status":"completed"},{"content":"Docs","status":"in_progress"},{"content":"Ship","status":"pending"}]);
        assert_eq!(
            read(
                Agent::Claude,
                &[uses("a", "TodoWrite", json!({"todos":[]})), uses("b", "TodoWrite", json!({"todos":list}))]
            ),
            "xTests >Docs -Ship"
        );
        let rows = [
            uses("a", "TaskCreate", json!({"subject":"Tests"})),
            uses("b", "TaskCreate", json!({"subject":"Docs"})),
            back("b", "Task #2 created successfully: Docs"),
            back("a", "Task #1 created successfully: Tests"),
            uses("c", "TaskUpdate", json!({"taskId":"1","status":"completed"})),
            uses("d", "TaskUpdate", json!({"taskId":"2","status":"in_progress"})),
            uses("e", "TaskUpdate", json!({"taskId":"9","status":"completed"})),
            json!({"type":"assistant","isSidechain":true,"message":{"content":[{"type":"tool_use","id":"f","name":"TodoWrite","input":{"todos":[]}}]}}),
        ];
        assert_eq!(read(Agent::Claude, &rows), "xTests >Docs");
        // The app of Claude Code.
        let plan = |input: Value| uses("p", "mcp__ccd_turn__update_plan", input);
        let first = plan(
            json!({"intro":"Then","items":[{"content":"Tests","status":"in_progress"},{"content":"Docs","status":"pending"},{"content":"Ship","status":"pending"}]}),
        );
        assert_eq!(read(Agent::Claude, &[first.clone(), plan(json!({"advance":true}))]), "xTests >Docs -Ship");
        assert_eq!(read(Agent::Claude, &[first.clone(), plan(json!({"done":[1,2],"start":3}))]), "xTests xDocs >Ship");
        assert_eq!(read(Agent::Claude, &[first, plan(json!({"done":[0,3,9],"start":0}))]), ">Tests -Docs xShip");
        assert_eq!(
            as_text(&from_text("- [x] Tests\n- [~] Docs\nand\n- [ ] Ship")),
            "- [x] Tests\n- [~] Docs\n- [ ] Ship\n"
        );
        let used = |text: &str| Step::new(Kind::Used, text);
        assert!(
            changed(&used("ccd_turn update_plan")) && changed(&used("TodoWrite")) && ends(&used("ccd_turn wrap_up"))
        );
        assert!(!changed(&used("linear update_plan")) && !ends(&used("wrap_up")));
        let plan =
            json!({"plan":[{"step":"Tests","status":"completed"},{"step":"Docs","status":"pending"}]}).to_string();
        assert_eq!(
            read(
                Agent::Codex,
                &[
                    json!({"type":"response_item","payload":{"type":"function_call","name":"update_plan","arguments":plan}})
                ]
            ),
            "xTests -Docs"
        );
        let copilot =
            |input: Value| json!({"type":"tool.execution_start","data":{"toolName":"update_todo","arguments":input}});
        assert_eq!(read(Agent::Copilot, &[copilot(json!({"todos":"- [x] Tests\n- [ ] Docs"}))]), "xTests -Docs");
        assert_eq!(
            read(
                Agent::Codex,
                &[
                    json!({"type":"response_item","payload":{"type":"message","content":[{"text":"update_plan"}]}}),
                    Value::Null
                ]
            ),
            ""
        );
    }
}
