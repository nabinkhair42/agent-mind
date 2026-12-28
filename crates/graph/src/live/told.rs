//! What the rows of each agent's transcript tell.

use super::{Did, Permission};
use crate::ingest::{Agent, Event, claude_running, copilot_helper, letter, said, texts};
use crate::pictures;
use crate::steps::{self, Kind, thought, thought_id, tool};
use serde_json::Value;

/// The use of a tool, or a question when that is what the tool is for.
pub fn uses(id: &str, name: &str, input: &Value) -> Did {
    match name.to_lowercase().as_str() {
        "askuserquestion" | "exitplanmode" | "ask_user" | "question" | "request_user_input" => Did::Asks(id.into()),
        _ => {
            let (kind, about) = tool(name, input);
            let why = input["description"].as_str().filter(|_| kind == Kind::Ran).unwrap_or_default().into();
            Did::Uses { id: id.into(), kind, about, why }
        }
    }
}

/// What an agent asks before it uses a tool.
pub fn permission(id: &str, name: &str, input: &Value) -> Permission {
    let question = matches!(uses(id, name, input), Did::Asks(_));
    let (kind, about) = tool(name, input);
    let command = Some(&about).filter(|about| kind == Kind::Ran && !about.is_empty()).cloned();
    // The first two say nothing about what happens, and the command stands above.
    let hidden: &[&str] = if command.is_some() { &["description", "timeout", "command"] } else { &[] };
    let rest = input.as_object().into_iter().flatten().filter(|(name, _)| !hidden.contains(&name.as_str()));
    let rest = rest.filter(|_| !question).map(|(name, value)| {
        value.as_str().map_or_else(|| format!("{name}: {value}"), |text| format!("{name}: {text}"))
    });
    let mut asked = Vec::new();
    for one in input["questions"].as_array().into_iter().flatten().filter(|_| question) {
        asked.extend(one["question"].as_str().map(String::from));
        asked.extend(
            one["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|option| Some(format!("- {}", option["label"].as_str()?))),
        );
    }
    asked.extend(input["plan"].as_str().filter(|_| question).map(String::from));
    let text = command.into_iter().chain(rest).chain(asked).collect::<Vec<_>>().join("\n");
    Permission {
        id: id.into(),
        open: !question,
        lasting: None,
        question,
        kind,
        about,
        text,
        asks: Vec::new(),
        reads: Vec::new(),
    }
}

/// What one row of a transcript tells. `helper` is true for the transcript of a sub-agent.
pub fn told(agent: Agent, row: &Value, helper: bool) -> Vec<Did> {
    match agent {
        Agent::Claude | Agent::Cline => claude(row, helper),
        Agent::Codex => codex(row),
        Agent::Copilot => copilot(row, helper),
        Agent::Antigravity => antigravity(row),
        // Its own server tells, see `messaging::listen`.
        _ => Vec::new(),
    }
}

fn claude(row: &Value, helper: bool) -> Vec<Did> {
    let mut out = Vec::new();
    if row["isSidechain"] != true && !helper && letter(row).is_some() {
        return vec![Did::Began];
    }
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
            if texts(content).any(|text| said("user", text, true).is_some()) || pictures::count(Agent::Claude, row) > 0
            {
                out.push(Did::Began);
            }
        }
        Some("assistant") => {
            out.extend(thinks(Agent::Claude, row));
            out.extend(speaks(row, texts(content)));
            out.extend(parts("tool_use").map(|part| uses(&text(&part["id"]), &text(&part["name"]), &part["input"])));
        }
        Some("system") if row["subtype"] == "turn_duration" => out.push(Did::Over),
        _ => return out,
    }
    if claude_running(row, Some(0)).is_none() {
        out.push(Did::Over);
    }
    out
}

fn codex(row: &Value) -> Vec<Did> {
    let mut out = Vec::new();
    let (p, item) = (&row["payload"], &row["payload"]["item"]);
    match (row["type"].as_str(), p["type"].as_str()) {
        (Some("event_msg"), Some("task_started")) => out.push(Did::Began),
        (Some("event_msg"), Some("task_complete" | "turn_aborted")) => out.push(Did::Over),
        (Some("response_item"), Some("message")) if p["role"] == "assistant" => {
            out.extend(speaks(row, texts(&p["content"])))
        }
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
            out.extend(thinks(Agent::Codex, row));
            // Its own row says better what a step was, and names each command of a script.
            if let Some(steps::Item { kind, about, output }) =
                steps::codex_item(item).filter(|_| p["type"] == "item_completed")
            {
                let failed = matches!(item["status"].as_str(), Some("failed" | "declined"));
                out.extend([
                    Did::Uses { id: text(&item["id"]), kind, about, why: String::new() },
                    ends(&item["id"], failed, output.into()),
                ]);
            }
        }
    }
    out
}

fn copilot(row: &Value, helper: bool) -> Vec<Did> {
    let mut out = Vec::new();
    let d = &row["data"];
    match row["type"].as_str() {
        _ if !helper && copilot_helper(row).is_some() => {}
        Some("subagent.started") => out.push(Did::Began),
        Some("subagent.completed" | "subagent.failed") => out.push(Did::Over),
        Some("user.message") if d["agentAuthored"] != true && d["isAutopilotContinuation"] != true => {
            out.push(Did::Began)
        }
        Some("assistant.message") => {
            out.extend(thinks(Agent::Copilot, row));
            out.extend(speaks(row, d["content"].as_str()));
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
        // The second one when Copilot is closed, also in the middle of a tool.
        Some("abort" | "session.shutdown") => out.push(Did::Over),
        _ => {}
    }
    out
}

/// It does not write when a tool ends or a turn does: the next row says so, or an answer without a tool.
fn antigravity(row: &Value) -> Vec<Did> {
    let mut out = vec![Did::Ends(String::new())];
    if row["source"] == "USER_EXPLICIT" {
        out.push(Did::Began);
    } else if row["type"] == "PLANNER_RESPONSE" {
        out.extend(thinks(Agent::Antigravity, row));
        let before = out.len();
        out.extend(speaks(row, row["content"].as_str()));
        let says = out.len() > before;
        let calls = row["tool_calls"].as_array().map(Vec::as_slice).unwrap_or_default();
        for call in calls {
            let input = ["args", "parameters", "input"]
                .iter()
                .map(|name| &call[*name])
                .find(|input| input.is_object())
                .unwrap_or(&Value::Null);
            out.push(uses("", &text(&call["name"]), input));
        }
        out.extend((says && calls.is_empty()).then_some(Did::Over));
    }
    out
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// A thought stands in the transcript when it is over, and so do the words of `speaks`.
fn thinks(agent: Agent, row: &Value) -> Option<Did> {
    let id = thought_id(row).filter(|_| agent == Agent::Codex).unwrap_or_default();
    thought(agent, row).map(|(text, ms)| Did::Thought { id: id.into(), text, ms })
}

/// What the conversation shows of it, see `ingest::said`.
fn speaks<'a>(row: &Value, texts: impl IntoIterator<Item = &'a str>) -> Vec<Did> {
    let place = format!("{}{}", row["timestamp"], row["step_index"]);
    let mut out = Vec::new();
    for (n, text) in texts.into_iter().enumerate() {
        if let Some(Event::Said(_, text)) = said("assistant", text, false) {
            let id = format!("{place}/{n}");
            out.extend([Did::Says { id: id.clone(), text, more: false }, Did::Ends(id)]);
        }
    }
    out
}

fn ends(id: &Value, failed: bool, output: String) -> Did {
    if failed { Did::Fails { id: text(id), output } } else { Did::Ends(text(id)) }
}
