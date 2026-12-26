//! What the rows of each agent's transcript say.

use super::commits::can_commit;
use super::files::{Agent, open};
use super::{Pass, Res, copilot_helper};
use crate::models::Choice;
use crate::secrets::clean;
use crate::steps::{thought, thought_id};
use crate::store::{Source, clean_body};
use crate::turns::{Rights, Turn, Why};
use crate::{cursor, kiro, pictures};
use regex::{Regex, bytes};
use serde_json::Value;
use std::io::{BufRead, Read};
use std::path::Path;
use std::sync::LazyLock;

pub(crate) enum Event {
    Said(&'static str, String),
    Edited(String),
    /// A command that can commit was started, and later ended with this output.
    Called(String),
    Returned(String, String),
    /// A command, the folder it ran in, and its output, all in one row.
    Ran(String, String, String),
    /// What the agent thought, and for how many milliseconds, see `steps::thought`.
    Thought(String, Option<i64>),
    /// The agent used a tool.
    Worked,
    /// A turn ended, after so many milliseconds when the agent says it.
    Ended(Option<i64>),
}

/// Cheap check that avoids parsing the large bookkeeping rows that make up most of a transcript.
pub(super) fn wanted(agent: Agent, line: &[u8]) -> bool {
    static CLAUDE: LazyLock<bytes::Regex> =
        LazyLock::new(|| bytes::Regex::new(r#""type":"(?:user|assistant|ai-title|custom-title|agent-name|queued_command|permission-mode|relocated)"|"subtype":"(?:turn_duration|compact_boundary)""#).expect("a valid pattern"));
    static CODEX: LazyLock<bytes::Regex> =
        LazyLock::new(|| bytes::Regex::new(r#""(?:response_item|session_meta|turn_context|(?:task|turn)_(?:started|complete)|turn_aborted|token_count|token_usage_record)"|"type":"Reasoning""#).expect("a valid pattern"));
    static COPILOT: LazyLock<bytes::Regex> = LazyLock::new(|| {
        bytes::Regex::new(r#""type":"(?:session\.start|session\.context_changed|session\.resume|session\.model_change|user\.message|assistant\.message|tool\.execution_start|tool\.execution_complete|session\.error|session\.usage_record|session\.shutdown|abort|subagent\.(?:started|completed|failed))""#).expect("a valid pattern")
    });
    match agent {
        Agent::Claude => CLAUDE.is_match(line),
        Agent::Codex => CODEX.is_match(line),
        Agent::Copilot => COPILOT.is_match(line),
        Agent::Antigravity | Agent::Cursor => true,
        Agent::Kiro => kiro::wanted(line),
        Agent::OpenCode => false,
    }
}

/// A row in which Claude Code names a session. Its own list shows what the person called it before the title it made up.
/// `/rename` and `--name` write that twice, as `custom-title` and `agent-name`.
pub(super) fn named(row: &Value, pass: &mut Pass) {
    let (who, name) = match row["type"].as_str() {
        Some("custom-title") => (1, &row["customTitle"]),
        Some("agent-name") => (2, &row["agentName"]),
        Some("ai-title") => (0, &row["aiTitle"]),
        _ => return,
    };
    let name = clean(name.as_str().unwrap_or_default());
    if name.trim().is_empty() {
        return;
    }
    let first = |who| (who + 2) % 3; // 1, then 2, then 0.
    if first(who) <= first(pass.src.custom_title) {
        (pass.src.title, pass.src.custom_title) = (name.clone(), who);
    }
    if !pass.names.contains(&name) {
        pass.names.push(name);
    }
}

pub(super) fn claude_events(row: &Value, pass: &mut Pass) -> Vec<Event> {
    let mut out = Vec::new();
    // Rows from before Claude Code recorded an origin have none. A mod hands over follow-ups, and that of AgentMind also
    // those of teammates.
    let human = |row: &Value| match row["origin"]["kind"].as_str() {
        None | Some("human") => true,
        Some("plugin") => row["origin"]["asUser"] == true || row["origin"]["name"] == "agentmind",
        _ => false,
    };
    // Beside each prompt, and in a row of its own when the person chose another one.
    if let Some(mode) = row["permissionMode"].as_str().filter(|_| !pass.subagent && row["isSidechain"] != true) {
        pass.last.rights = Some(Rights::of_claude(mode));
    }
    match row["type"].as_str() {
        Some("custom-title" | "agent-name" | "ai-title") => named(row, pass),
        // Claude Code moved the transcript along, and resumes the session only from there.
        Some("relocated") if !pass.subagent => {
            if let Some(now) = row["relocatedCwd"].as_str().filter(|now| !now.is_empty()) {
                pass.src.cwd = now.into();
            }
        }
        // Written while the agent was busy.
        Some("attachment") => {
            let queued = &row["attachment"];
            let prompt = queued["type"] == "queued_command" && queued["commandMode"] != "task-notification";
            if prompt && (human(queued) || pass.subagent) && queued["isMeta"] != true {
                out.extend(texts(&queued["prompt"]).filter_map(|text| said("user", unframed(text), true)));
                with_pictures(&mut out, Agent::Claude, row);
            }
        }
        Some(who @ ("user" | "assistant")) => {
            if row["isMeta"] == true || row["isCompactSummary"] == true || (row["isSidechain"] == true && !pass.subagent) {
                return out;
            }
            if pass.src.cwd.is_empty() {
                pass.src.cwd = row["cwd"].as_str().unwrap_or_default().to_string();
            }
            let who = if who == "user" { "user" } else { "assistant" };
            let content = &row["message"]["content"];
            let at = row["timestamp"].as_str().unwrap_or_default();
            if who == "assistant" && row["isApiErrorMessage"] == true {
                let limit = &row["quotaLimits"];
                match row["error"].as_str() {
                    // A server that is too busy for a moment has the same name.
                    Some("rate_limit") if limit["status"] == "rejected" => pass.last.stops(at, Why::Credit, limit["resetsAt"].as_f64().map(|at| at as i64)),
                    Some("billing_error") => pass.last.stops(at, Why::Credit, None),
                    _ => pass.last.stops(at, Why::Error, None),
                }
            } else if who == "assistant" && row["message"]["model"] != "<synthetic>" {
                pass.last.answers(at);
            } else if who == "user" && texts(content).any(|text| text.starts_with("[Request interrupted")) {
                pass.last.stops(at, Why::Stopped, None);
            }
            // It writes this alone when a copy goes on that ends with something else than an answer.
            if who == "assistant" && row["message"]["model"] == "<synthetic>" && texts(content).eq(["No response requested."]) {
                return out;
            }
            // Nobody types to a subagent: its prompts come from the agent that leads it.
            if human(row) || pass.subagent {
                let typed = row["origin"]["kind"] == "human" || row["promptSource"].is_string() || pass.subagent;
                out.extend(texts(content).filter_map(|text| said(who, unframed(text), typed)));
                if who == "user" {
                    with_pictures(&mut out, Agent::Claude, row);
                }
            }
            out.extend(thought(Agent::Claude, row).map(|(text, ms)| Event::Thought(text, ms)));
            for part in content.as_array().into_iter().flatten() {
                if part["type"] == "tool_use" {
                    out.push(Event::Worked);
                }
                match part["type"].as_str() {
                    Some("tool_use") if matches!(part["name"].as_str(), Some("Edit" | "MultiEdit" | "Write" | "NotebookEdit")) => {
                        let input = &part["input"];
                        let path = input["file_path"].as_str().or(input["notebook_path"].as_str());
                        out.extend(path.map(|p| Event::Edited(p.to_string())));
                    }
                    Some("tool_result") if !pass.src.calls.is_empty() => out.extend(returned(&part["tool_use_id"], &part["content"])),
                    _ => {}
                }
            }
            out.extend(calls(row).map(|(id, _)| Event::Called(id.to_string())));
            // Sub-agents and sessions in an editor have no row for the end of a turn.
            if claude_running(row, None).is_none() {
                out.push(Event::Ended(None));
            }
        }
        Some("system") if row["subtype"] == "turn_duration" && row["isSidechain"] != true && !pass.subagent => {
            out.push(Event::Ended(row["durationMs"].as_i64()));
        }
        _ => {}
    }
    out
}

/// How many tools a sub-agent waits for after this row, or None once it ended.
pub(crate) fn claude_running(row: &Value, before: Option<u32>) -> Option<u32> {
    let content = &row["message"]["content"];
    let count = |kind: &str| content.as_array().into_iter().flatten().filter(|p| p["type"] == kind).count() as u32;
    match row["type"].as_str() {
        Some("assistant") => match row["message"]["stop_reason"].as_str() {
            Some("end_turn" | "stop_sequence" | "refusal") => None,
            _ => Some(before.unwrap_or(0) + count("tool_use")),
        },
        Some("user") => {
            // This tool gives back the result of a workflow's agent and ends it.
            let mut results = content.as_array().into_iter().flatten().flat_map(|p| texts(&p["content"]));
            let over = texts(content).any(|t| t.starts_with("[Request interrupted")) || results.any(|t| t == "Structured output provided successfully");
            (!over).then(|| before.unwrap_or(0).saturating_sub(count("tool_result")))
        }
        _ => before,
    }
}

/// The same for a sub-agent of any agent that has transcripts of them.
pub(crate) fn running(agent: Agent, row: &Value, before: Option<u32>) -> Option<u32> {
    match agent {
        Agent::Codex => match row["payload"]["type"].as_str() {
            Some("task_started" | "turn_started") => Some(0),
            Some("task_complete" | "turn_complete" | "turn_aborted") => None,
            Some("function_call" | "custom_tool_call") => Some(before.unwrap_or(0) + 1),
            Some("function_call_output" | "custom_tool_call_output") => before.map(|n| n.saturating_sub(1)),
            _ => before,
        },
        Agent::Copilot => match row["type"].as_str() {
            Some("subagent.started" | "user.message") => Some(0),
            Some("subagent.completed" | "subagent.failed" | "abort") => None,
            Some("tool.execution_start") => Some(before.unwrap_or(0) + 1),
            Some("tool.execution_complete") => before.map(|n| n.saturating_sub(1)),
            _ => before,
        },
        // The transcript of the session can say before that it is over.
        Agent::Kiro => match row["payload"]["type"].as_str() {
            Some("tool_call") if row["payload"]["toolName"] == kiro::ANSWER => None,
            Some("tool_call") => before.map(|n| n + 1),
            Some("tool_result") => before.map(|n| n.saturating_sub(1)),
            _ => before,
        },
        // It does not say when a tool ends. The next row is written then.
        Agent::Cursor => match row["role"].as_str() {
            Some("user") => Some(0),
            Some("assistant") => Some(cursor::tools(row).count() as u32).filter(|tools| *tools > 0),
            _ if row["type"] == "turn_ended" => None,
            _ => before,
        },
        _ => claude_running(row, before),
    }
}

pub(super) fn codex_events(row: &Value, pass: &mut Pass) -> Vec<Event> {
    let (mut out, p) = (Vec::new(), &row["payload"]);
    match row["type"].as_str() {
        Some(kind @ ("session_meta" | "turn_context")) => {
            if pass.src.cwd.is_empty() {
                pass.src.cwd = p["cwd"].as_str().unwrap_or_default().to_string();
            }
            if kind == "turn_context" {
                pass.last.rights = Some(Rights::of_codex(p));
            }
        }
        Some("event_msg" | "response_item") if thought(Agent::Codex, row).is_some() => {
            pass.key = thought_id(row).map(String::from);
            out.extend(thought(Agent::Codex, row).map(|(text, ms)| Event::Thought(text, ms)));
        }
        Some("event_msg") => {
            let at = row["timestamp"].as_str().unwrap_or_default();
            // shortcut: a thread imported from Claude Code shows no turns, because the copied ones carry the time of the import.
            let ended = pass.imported.is_none().then(|| Event::Ended(p["duration_ms"].as_i64()));
            match p["type"].as_str() {
                Some("task_started" | "turn_started") => (pass.turn, pass.last.started) = (p["started_at"].as_i64(), at.into()),
                Some("task_complete" | "turn_complete") => {
                    pass.last.ended = at.into();
                    out.extend(ended);
                    if p["error"].is_null() { pass.last.answers(at) } else { codex_failed(pass, at, &p["error"]) }
                }
                Some("turn_aborted") => {
                    pass.last.ended = at.into();
                    out.extend(ended);
                    match p["reason"].as_str() {
                        Some("interrupted") => pass.last.stops(at, Why::Stopped, None),
                        Some("budget_limited") => codex_failed(pass, at, &p["error"]),
                        _ => {} // Another turn took its place.
                    }
                }
                Some("token_count") if p["rate_limits"].is_object() => {
                    let limits = ["primary", "secondary"].map(|name| &p["rate_limits"][name]);
                    let full = limits.iter().filter(|limit| limit["used_percent"].as_f64().is_some_and(|used| used >= 100.));
                    pass.last.full = full.filter_map(|limit| limit["resets_at"].as_i64()).max();
                }
                _ => {}
            }
        }
        Some("response_item") => match p["type"].as_str() {
            Some("message") => {
                let who = match p["role"].as_str() {
                    Some("user") => "user",
                    Some("assistant") => "assistant",
                    _ => return out,
                };
                // The original of an imported message is read from Claude Code's own transcript.
                if pass.imported != Some(true) || !p["id"].is_null() {
                    out.extend(texts(&p["content"]).filter_map(|text| said(who, text, false)));
                    if who == "user" {
                        with_pictures(&mut out, Agent::Codex, row);
                    }
                }
            }
            // What another agent wrote to this one. Codex can encrypt it.
            Some("agent_message") if pass.subagent => {
                out.extend(texts(&p["content"]).filter_map(|text| said("user", text, false)));
            }
            Some("custom_tool_call" | "function_call") => {
                out.push(Event::Worked);
                let input = p["input"].as_str().or(p["arguments"].as_str()).unwrap_or_default();
                out.extend(patched(&unescape_patch(input)).map(Event::Edited));
                out.extend(calls(row).map(|(id, _)| Event::Called(id.to_string())));
            }
            Some("custom_tool_call_output" | "function_call_output") => out.extend(returned(&p["call_id"], &p["output"])),
            _ => {}
        },
        _ => {}
    }
    out
}

/// How the last turn went, from the part of a transcript that was read when nobody kept it.
pub(super) fn codex_turns(path: &Path, end: u64) -> Res<Turn> {
    static TURNS: LazyLock<bytes::Regex> =
        LazyLock::new(|| bytes::Regex::new(r#""(?:turn_context|(?:task|turn)_(?:started|complete)|turn_aborted|token_count)""#).expect("a valid pattern"));
    let (mut pass, mut line, mut rows) = (Pass::new(Source::default(), None), Vec::new(), open(path, 0)?.take(end));
    while rows.read_until(b'\n', &mut line)? > 0 {
        if TURNS.is_match(&line) {
            codex_events(&serde_json::from_slice(&line).unwrap_or_default(), &mut pass);
        }
        line.clear();
    }
    Ok(pass.last)
}

/// A turn of Codex ended with an error. The limit that is used up was named before that.
fn codex_failed(pass: &mut Pass, at: &str, error: &Value) {
    let credit = error["codex_error_info"].as_str().is_some_and(|kind| kind == "usage_limit_exceeded" || kind.ends_with("_spend_limit_exceeded"));
    let until = pass.last.full.filter(|_| credit);
    pass.last.stops(at, if credit { Why::Credit } else { Why::Error }, until);
}

/// Whether Codex imported this thread from Claude Code and, if so, whether the original still exists.
pub(super) fn imported(path: &Path, thread: &str) -> Option<bool> {
    let list = path.ancestors().nth(5)?.join("external_agent_session_imports.json");
    let list: Value = serde_json::from_str(&std::fs::read_to_string(list).ok()?).ok()?;
    let record = list["records"].as_array()?.iter().find(|r| r["imported_thread_id"] == thread)?;
    Some(record["source_path"].as_str().is_some_and(|p| Path::new(p).exists()))
}

/// Copilot's log, from the terminal and from VS Code alike: `{"type", "timestamp", "data"}` rows.
pub(super) fn copilot_events(row: &Value, pass: &mut Pass) -> Vec<Event> {
    let (mut out, d) = (Vec::new(), &row["data"]);
    let at = row["timestamp"].as_str().unwrap_or_default();
    match row["type"].as_str() {
        Some("session.start" | "session.context_changed") if pass.src.cwd.is_empty() => {
            pass.src.cwd = d["context"]["cwd"].as_str().or(d["cwd"].as_str()).unwrap_or_default().to_string();
        }
        Some("subagent.started") => out.extend(pass.begins(row)),
        // A `source` names the agent or automation that wrote it; a person's message has none, or `user`.
        Some("user.message") => {
            let typed = matches!(d["source"].as_str(), None | Some("user")) && d["isAutopilotContinuation"] != true;
            let again = pass.subagent && pass.prompts.remove(&pass.whose).is_some_and(|prompt| d["content"].as_str().is_some_and(|text| clean_body(text.trim()) == prompt.trim()));
            if typed && !again && (pass.subagent || d["agentAuthored"] != true) {
                out.extend(d["content"].as_str().and_then(|text| said("user", text, true)));
                with_pictures(&mut out, Agent::Copilot, row);
            }
        }
        Some("session.error") => {
            let kind = (d["errorType"].as_str(), d["errorCode"].as_str());
            let credit = matches!(kind, (Some("quota"), _) | (Some("rate_limit"), Some("user_weekly_rate_limited")));
            pass.last.stops(at, if credit { Why::Credit } else { Why::Error }, None);
        }
        Some("abort") => {
            out.push(Event::Ended(None));
            match d["reason"].as_str() {
                Some("user_initiated" | "remote_command" | "user_abort") => pass.last.stops(at, Why::Stopped, None),
                _ => pass.last.stops(at, Why::Error, None),
            }
        }
        Some("assistant.message") => {
            pass.last.answers(at);
            out.extend(d["content"].as_str().and_then(|text| said("assistant", text, false)));
            out.extend(thought(Agent::Copilot, row).map(|(text, ms)| Event::Thought(text, ms)));
            // An answer that asks for no tool is the last one of its turn.
            if d["toolRequests"].as_array().is_none_or(Vec::is_empty) {
                out.push(Event::Ended(None));
            }
        }
        Some("tool.execution_start") => {
            // The row of the last one says what a sub-agent is for.
            let starts = d["toolCallId"].as_str().filter(|_| d["toolName"] == "task");
            out.extend(calls(row).map(|(id, _)| id).chain(starts).map(|id| Event::Called(id.to_string())));
            out.push(Event::Worked);
        }
        Some("tool.execution_complete") => {
            out.extend(d["fileEdits"].as_array().into_iter().flatten().filter_map(|e| Some(Event::Edited(e["path"].as_str()?.to_string()))));
            if !pass.src.calls.is_empty() {
                out.extend(returned(&d["toolCallId"], &d["result"]["content"]));
            }
        }
        _ => {}
    }
    out
}

/// Antigravity's transcript rows are not documented. Each is one step: a person's words, the agent's, or tool calls.
/// Steps can be written again or out of order, so `step_index` is the key.
// shortcut: the names of the model's rows were never checked on a real file, so anything unknown is left out.
pub(super) fn antigravity_events(row: &Value, pass: &mut Pass) -> Vec<Event> {
    let mut out = Vec::new();
    pass.key = row["step_index"].as_i64().map(|n| format!("s{n}"));
    let text = row["content"].as_str().unwrap_or_default();
    if row["source"] == "USER_EXPLICIT" {
        out.extend(said("user", text, true));
    } else if row["type"] == "PLANNER_RESPONSE" {
        out.extend(said("assistant", text, false)); // Other rows hold what a tool printed.
        out.extend(thought(Agent::Antigravity, row).map(|(text, ms)| Event::Thought(text, ms)));
    }
    for call in row["tool_calls"].as_array().into_iter().flatten() {
        out.push(Event::Worked);
        let args = ["args", "parameters", "input"].iter().map(|k| &call[*k]).find(|a| a.is_object()).unwrap_or(&Value::Null);
        if let Some(path) = args["Path"].as_str().filter(|_| matches!(call["name"].as_str(), Some("edit_file" | "write_file"))) {
            out.push(Event::Edited(path.to_string()));
        }
        if let Some(command) = args["CommandLine"].as_str() {
            let cwd = args["Cwd"].as_str().or(row["cwd"].as_str()).unwrap_or_default();
            let output = texts(&call["output"]).chain(texts(&call["result"])).collect::<Vec<_>>().join("\n");
            if pass.src.cwd.is_empty() {
                pass.src.cwd = cwd.to_string(); // No row names the session's folder.
            }
            out.push(Event::Ran(command.to_string(), cwd.to_string(), output));
        }
    }
    out
}

/// The commands in one row that can commit, with their ids.
pub(crate) fn calls(row: &Value) -> impl Iterator<Item = (&str, String)> {
    let claude = row["message"]["content"].as_array().into_iter().flatten().filter(|p| p["type"] == "tool_use");
    let claude = claude.filter_map(|p| Some((p["id"].as_str()?, p["input"]["command"].as_str()?)));
    let p = &row["payload"];
    let codex = p["call_id"].as_str().zip(p["input"].as_str().or(p["arguments"].as_str()));
    let copilot = row["data"]["toolCallId"].as_str().zip(row["data"]["arguments"]["command"].as_str());
    claude.chain(codex).chain(copilot).chain(kiro::commands(row)).filter(|(_, command)| can_commit(command)).map(|(id, command)| (id, command.to_string()))
}

/// The text of a message or a tool's output, which is either a string or a list of parts.
pub(crate) fn texts(content: &Value) -> impl Iterator<Item = &str> {
    content.as_str().into_iter().chain(content.as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()))
}

pub(crate) fn returned(id: &Value, output: &Value) -> Option<Event> {
    Some(Event::Returned(id.as_str()?.to_string(), texts(output).collect::<Vec<_>>().join("\n")))
}

/// Drops text the tools put into the conversation. `typed` is true when the row says a person wrote it.
pub(crate) fn said(who: &'static str, text: &str, typed: bool) -> Option<Event> {
    const TOOLS: [&str; 13] = [
        "system-reminder", "task-notification", "browser_instruction", "ide_opened_file", "ide_selection", "command-name",
        "command-message", "command-args", "local-command-stdout", "local-command-stderr", "bash-input", "bash-stdout", "bash-stderr",
    ];
    let mut text = text.trim();
    while let Some(tag) = TOOLS.iter().find(|t| text.strip_prefix('<').is_some_and(|x| x.strip_prefix(**t).is_some_and(|x| x.starts_with('>')))) {
        text = text.split_once(&format!("</{tag}>"))?.1.trim();
    }
    let injected = who == "user"
        && (text.starts_with("# AGENTS.md instructions") || text.starts_with("[Request interrupted") || (text.starts_with('<') && !typed));
    let copied = text.starts_with("[external_agent_") || text.starts_with("[external unsupported ");
    (!text.is_empty() && !injected && !copied).then(|| Event::Said(who, text.to_string()))
}

/// Without what Claude Code writes around a follow-up of a teammate, which comes as the message of a mod.
fn unframed(text: &str) -> &str {
    let Some(text) = text.strip_prefix("The agentmind plugin sent a message:\n") else { return text };
    text.rsplit_once("\n\nThis is how Claude Code surfaces ").map_or(text, |(text, _)| text)
}

/// Notes the pictures of a person's row at its first text. Without one they are a message too.
fn with_pictures(out: &mut Vec<Event>, agent: Agent, row: &Value) {
    let count = pictures::count(agent, row);
    match out.first_mut() {
        _ if count == 0 => {}
        Some(Event::Said(_, text)) => *text = pictures::signed(count, text),
        _ => out.push(Event::Said("user", pictures::signed(count, ""))),
    }
}

/// Notes the model and the effort when a row names them.
pub(crate) fn last_used(agent: Agent, row: &Value, used: &mut Choice) {
    let d = &row["data"];
    let (model, effort) = match (agent, row["type"].as_str()) {
        (Agent::Claude, Some("assistant")) if row["isSidechain"] != true => (&row["message"]["model"], &row["effort"]),
        (Agent::Codex, Some("turn_context")) => (&row["payload"]["model"], &row["payload"]["effort"]),
        (Agent::Copilot, Some("session.start" | "session.resume")) => (&d["selectedModel"], &d["reasoningEffort"]),
        (Agent::Copilot, Some("session.model_change")) => (&d["newModel"], &d["reasoningEffort"]),
        // It names the model that answered, also when Copilot chose it, but no effort.
        (Agent::Copilot, Some("assistant.message")) if copilot_helper(row).is_none() => (&d["model"], &Value::Null),
        _ => return,
    };
    let now = Choice::new(model.as_str(), effort.as_str());
    // What Claude Code itself says has the model `<synthetic>`.
    if now.model.is_some() {
        let effort = if row["type"] == "assistant.message" { used.effort.take() } else { now.effort };
        *used = Choice { effort, ..now };
    }
}

/// The files a patch in Codex's format changes.
pub(crate) fn patched(patch: &str) -> impl Iterator<Item = String> + '_ {
    static PATCH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\*\*\* (?:Add|Update|Delete) File: ([^\n"]+)"#).expect("a valid pattern"));
    PATCH.captures_iter(patch).map(|c| c[1].trim().to_string())
}

/// Inside JSON or a script, a patch has its line ends and backslashes escaped, sometimes more than once.
pub(crate) fn unescape_patch(input: &str) -> String {
    const START: &str = "*** Begin Patch";
    let mut text = input.to_string();
    for _ in 0..3 {
        if !text.contains(START) || text.lines().any(|line| line.trim_end().ends_with(START)) {
            break;
        }
        text = text.replace("\\\\", "\0").replace("\\r", "").replace("\\n", "\n").replace('\0', "\\");
    }
    text
}
