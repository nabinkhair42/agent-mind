//! The list of things to do that an agent keeps while it works, as the newest rows of its transcript say it. It is read when
//! somebody asks and never stored.

use crate::ingest::{Agent, open_alone, packed};
use crate::{cursor, steps};
use regex::{Regex, bytes};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::io::BufRead;
use std::path::Path;
use std::sync::LazyLock;

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Open,
    Now,
    Done,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Todo {
    /// By which a later row names it.
    id: String,
    pub text: String,
    pub state: State,
}

// shortcut: a list from before the last 64 MB of a transcript is not found, read all of it if such long sessions matter.
const BACK: u64 = 64 << 20;

/// What the list of a session of this computer says now. Empty when its agent keeps none, or in a form not known here.
pub fn todos(conn: &Connection, session: &str) -> Vec<Todo> {
    let path = steps::transcript(conn, session).ok().and_then(|(path, _)| path).unwrap_or_default();
    let agent = Agent::of_source(&path);
    if agent == Agent::OpenCode {
        return path.rsplit_once('#').and_then(|(db, id)| of_opencode(Path::new(db), id).ok()).unwrap_or_default();
    }
    let mut list = List::default();
    let Some(file) = steps::file(&path) else { return list.all };
    let from = if packed(&file) { 0 } else { file.metadata().map_or(0, |meta| meta.len()).saturating_sub(BACK) };
    let Ok(mut rows) = open_alone(&file, from) else { return list.all };
    static NAMES: LazyLock<bytes::Regex> = LazyLock::new(|| bytes::Regex::new("(?i)todo|TaskCreate|TaskUpdate|Task #|update_plan").unwrap());
    let mut line = Vec::new();
    while rows.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
        if NAMES.is_match(&line) {
            list.row(agent, &serde_json::from_slice(&line).unwrap_or_default());
        }
        line.clear();
    }
    list.all
}

fn of_opencode(db: &Path, session: &str) -> rusqlite::Result<Vec<Todo>> {
    let theirs = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    let mut stmt = theirs.prepare("SELECT content, status FROM todo WHERE session_id = ?1 ORDER BY position")?;
    let all = stmt.query_map([session], |r| Ok(Todo { id: String::new(), text: r.get(0)?, state: state(&r.get::<_, String>(1)?) }))?;
    all.collect()
}

fn state(name: &str) -> State {
    match name {
        "completed" | "done" | "cancelled" => State::Done,
        "in_progress" | "in-progress" => State::Now,
        _ => State::Open,
    }
}

#[derive(Default)]
struct List {
    all: Vec<Todo>,
    /// The calls that make a new one and have not come back with its number.
    made: Vec<String>,
}

impl List {
    fn row(&mut self, agent: Agent, row: &Value) {
        let parts = |kind: &'static str| row["message"]["content"].as_array().into_iter().flatten().filter(move |part| part["type"] == kind);
        match agent {
            Agent::Claude if row["isSidechain"] == true => {}
            Agent::Claude => {
                for part in parts("tool_use") {
                    self.tool(part["name"].as_str().unwrap_or_default(), part["id"].as_str().unwrap_or_default(), &part["input"]);
                }
                for part in parts("tool_result") {
                    self.numbered(part["tool_use_id"].as_str().unwrap_or_default(), &steps::texts(&part["content"]));
                }
            }
            Agent::Codex if row["type"] == "response_item" && row["payload"]["type"] == "function_call" => {
                let input = row["payload"]["arguments"].as_str().and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default();
                self.tool(row["payload"]["name"].as_str().unwrap_or_default(), "", &input);
            }
            Agent::Copilot if row["type"] == "tool.execution_start" && !row["agentId"].is_string() => {
                self.tool(row["data"]["toolName"].as_str().unwrap_or_default(), "", &row["data"]["arguments"]);
            }
            Agent::Cursor => cursor::tools(row).for_each(|(id, name, input)| self.tool(name, id, input)),
            _ => {}
        }
    }

    fn tool(&mut self, name: &str, call: &str, input: &Value) {
        let text = |value: &Value, names: &[&str]| names.iter().find_map(|name| value[*name].as_str()).unwrap_or_default().to_string();
        let id = |value: &Value| value.as_str().map_or_else(|| value.to_string(), String::from);
        match name.to_ascii_lowercase().replace(['_', '-'], "").as_str() {
            "taskcreate" => {
                self.made.push(call.into());
                self.all.push(Todo { id: format!("call {call}"), text: text(input, &["subject", "description"]), state: State::Open });
            }
            "taskupdate" => {
                let wanted = id(&input["taskId"]);
                if input["status"] == "deleted" {
                    self.all.retain(|todo| todo.id != wanted);
                } else if let Some(todo) = self.all.iter_mut().find(|todo| todo.id == wanted) {
                    todo.state = input["status"].as_str().map_or(todo.state.clone(), state);
                    todo.text = input["subject"].as_str().map_or(todo.text.clone(), String::from);
                }
            }
            "todowrite" | "updateplan" | "updatetodo" | "managetodolist" | "updatetodos" => {
                let list = ["todos", "plan", "todoList"].iter().find_map(|name| input[*name].as_array());
                let Some(list) = list else {
                    // As Markdown.
                    let lines = input["todos"].as_str().unwrap_or_default().lines().filter_map(|line| line.trim().strip_prefix("- ["));
                    let lines = lines.filter_map(|line| line.split_once("] "));
                    self.all = lines.map(|(mark, text)| Todo { id: String::new(), text: text.into(), state: state(if mark == "x" { "done" } else { "" }) }).collect();
                    return;
                };
                let new = list.iter().map(|one| Todo { id: id(&one["id"]), text: text(one, &["content", "step", "title"]), state: state(one["status"].as_str().unwrap_or_default()) });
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

    /// Claude Code says the number of a new one only in what comes back: "Task #3 created …".
    fn numbered(&mut self, call: &str, output: &str) {
        static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Task #(\w+)").unwrap());
        let Some(at) = self.made.iter().position(|made| made == call) else { return };
        self.made.remove(at);
        if let (Some(todo), Some(number)) = (self.all.iter_mut().find(|todo| todo.id == format!("call {call}")), NUMBER.captures(output)) {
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
        rows.iter().for_each(|row| list.row(agent, row));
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
        assert_eq!(read(Agent::Claude, &[uses("a", "TodoWrite", json!({"todos":[]})), uses("b", "TodoWrite", json!({"todos":list}))]), "xTests >Docs -Ship");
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
        let plan = json!({"plan":[{"step":"Tests","status":"completed"},{"step":"Docs","status":"pending"}]}).to_string();
        assert_eq!(read(Agent::Codex, &[json!({"type":"response_item","payload":{"type":"function_call","name":"update_plan","arguments":plan}})]), "xTests -Docs");
        let copilot = |input: Value| json!({"type":"tool.execution_start","data":{"toolName":"update_todo","arguments":input}});
        assert_eq!(read(Agent::Copilot, &[copilot(json!({"todos":"- [x] Tests\n- [ ] Docs"}))]), "xTests -Docs");
        assert_eq!(read(Agent::Codex, &[json!({"type":"response_item","payload":{"type":"message","content":[{"text":"update_plan"}]}}), Value::Null]), "");
    }
}
