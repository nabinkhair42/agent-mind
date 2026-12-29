//! What an agent runs beside its work, and never stored. Claude Code and Copilot write it down, so it is read from the
//! transcript when somebody looks. The others tell it in `agentmind_messaging::behind`.

use crate::error::Res;
use crate::ingest::Agent;
use crate::live::seconds;
use crate::secrets::clean;
use crate::steps::{LONGEST_OUTPUT, Output, end_of, texts};
use crate::store::{clean_body, clip};
use regex::Regex;
use regex::bytes::Regex as Bytes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize, Default)]
pub enum State {
    Runs,
    Done,
    Failed,
    Stopped,
    /// No end was written down, and the program that it belonged to is gone.
    #[default]
    Unknown,
}

/// Another device gets it without the command and the place of what it printed, see `output`.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub command: String,
    /// In seconds since 1970, as the end.
    pub began: i64,
    pub ended: Option<i64>,
    pub state: State,
    /// The number with which it ended, when that is not 0.
    pub code: Option<i64>,
    #[serde(skip)]
    printed: Option<PathBuf>,
    /// What it printed, where no file has it.
    #[serde(skip)]
    pub text: Option<String>,
    /// Why it cannot be ended alone from here. Empty when it can.
    pub stays: String,
}

impl Task {
    /// One that runs. `about` is what the agent says that it is for.
    pub fn new(id: &str, about: &str, command: &str, began: i64) -> Self {
        let name = [about, command].into_iter().map(str::trim).find(|text| !text.is_empty());
        let name = name.and_then(|name| name.lines().next()).unwrap_or("A command");
        Self {
            id: id.into(),
            name: clip(&clean(name), 200),
            command: command.into(),
            began,
            state: State::Runs,
            ..Self::default()
        }
    }

    /// None of a program that ended without a number, such as after a signal.
    pub fn over(&mut self, at: i64, code: Option<i64>) {
        self.ended = Some(at.max(self.began));
        (self.state, self.code) =
            (if code == Some(0) { State::Done } else { State::Failed }, code.filter(|code| *code != 0));
    }

    /// Only the end of it is kept when it is long.
    pub fn prints(&mut self, more: &str) {
        let text = self.text.get_or_insert_default();
        text.push_str(more);
        if text.len() > 2 * LONGEST_OUTPUT {
            *text = whole_lines(&text[text.ceil_char_boundary(text.len() - LONGEST_OUTPUT)..]).into();
        }
    }

    /// For one that another computer sent.
    pub fn checked(self) -> Self {
        let time = |at: i64| at.clamp(0, i64::from(u32::MAX));
        Self {
            name: clip(&clean(&self.name), 200),
            began: time(self.began),
            ended: self.ended.map(|at| time(at).max(time(self.began))),
            stays: clip(&clean(&self.stays), 200),
            ..self
        }
    }

    /// The command and the end of what it printed until now. None as its text when nobody has that any more.
    pub fn output(&self) -> Output {
        let asked = clean_body(self.command.trim_end());
        let read = |path: &PathBuf| -> std::io::Result<String> {
            let mut file = File::open(path)?;
            let long = file.metadata()?.len().saturating_sub(LONGEST_OUTPUT as u64);
            file.seek(SeekFrom::Start(long))?;
            let mut bytes = Vec::new();
            file.take(LONGEST_OUTPUT as u64).read_to_end(&mut bytes)?;
            let text = String::from_utf8_lossy(&bytes);
            Ok(if long > 0 { whole_lines(&text) } else { &text }.into())
        };
        let found = self.text.clone().or_else(|| read(self.printed.as_ref()?).ok()).map(|text| end_of(&text));
        let (text, cut) = found.unzip();
        Output { asked, text, cut: cut.unwrap_or_default(), pictures: 0 }
    }
}

/// Without the first line, which can begin in the middle of a secret. The filter does not know it then.
fn whole_lines(text: &str) -> &str {
    text.split_once(['\n', '\r']).map_or("", |(_, rest)| rest)
}

#[derive(Default)]
pub struct Tasks {
    path: PathBuf,
    at: u64,
    /// What was called and has not come back: the name of the tool, what it is for, the command, and when.
    calls: HashMap<String, (String, String, String, i64)>,
    all: Vec<Task>,
}

static NAMES: LazyLock<Bytes> = LazyLock::new(|| {
    Bytes::new(
        r#""name":"(Bash|PowerShell|Monitor|TaskStop)"|"tool_result"|<task-notification>|"type":"(tool\.execution_(start|complete)|system\.notification)""#,
    )
    .expect("a valid pattern")
});

/// Copilot has no request for it (tried with 1.0.130).
const COPILOTS: &str = "Copilot lets only its agent end this. Ask it to.";

impl Tasks {
    /// The latest first. `since` is when the program began that has the session open now, and None when none has.
    pub fn read(&mut self, agent: Agent, path: &Path, since: Option<i64>) -> Res<Vec<Task>> {
        let mut file = File::open(path)?;
        // Another session, or another file in its place.
        if self.path != path || file.metadata()?.len() < self.at {
            *self = Self { path: path.into(), ..Self::default() };
        }
        file.seek(SeekFrom::Start(self.at))?;
        let (mut rows, mut line) = (BufReader::new(file), Vec::new());
        // A row that is still written waits for its end.
        while rows.read_until(b'\n', &mut line)? > 0 && line.ends_with(b"\n") {
            self.at += line.len() as u64;
            if NAMES.is_match(&line) {
                let row = serde_json::from_slice(&line).unwrap_or_default();
                if agent == Agent::Copilot { self.copilot(&row) } else { self.row(&row) }
            }
            line.clear();
        }
        let gone = |task: &Task| task.state == State::Runs && since.is_none_or(|since| task.began < since);
        let state = |task: &Task| if gone(task) { State::Unknown } else { task.state };
        Ok(self.all.iter().rev().map(|task| Task { state: state(task), ..task.clone() }).collect())
    }

    fn row(&mut self, row: &Value) {
        if row["isSidechain"] == true {
            return;
        }
        let at = row["timestamp"].as_str().and_then(seconds).unwrap_or_default();
        let content = &row["message"]["content"];
        match row["type"].as_str().unwrap_or_default() {
            "assistant" => {
                for part in content.as_array().into_iter().flatten().filter(|part| part["type"] == "tool_use") {
                    let (name, input) = (part["name"].as_str().unwrap_or_default(), &part["input"]);
                    if name == "TaskStop"
                        && let Some(id) = input["task_id"].as_str().or(input["shell_id"].as_str())
                    {
                        self.end(id, at, State::Stopped, None);
                    } else if let Some(id) = part["id"].as_str().filter(|_| input["command"].is_string()) {
                        let [about, command] =
                            ["description", "command"].map(|key| input[key].as_str().unwrap_or_default());
                        self.calls.insert(id.into(), (name.into(), about.into(), command.into(), at));
                    }
                }
            }
            "user" if row["origin"]["kind"] == "task-notification" => self.told(&texts(content), at),
            "user" => {
                let came = &row["toolUseResult"];
                for part in content.as_array().into_iter().flatten().filter(|part| part["type"] == "tool_result") {
                    let Some(call) = part["tool_use_id"].as_str().and_then(|id| self.calls.remove(id)) else {
                        continue;
                    };
                    let (tool, about, command, began) = call;
                    let id = came["backgroundTaskId"].as_str();
                    let Some(id) = id.or(came["taskId"].as_str().filter(|_| tool == "Monitor")) else { continue };
                    let printed = came["backgroundOutputPath"].as_str().and_then(|path| printed(path, id));
                    self.all.push(Task { printed, ..Task::new(id, &about, &command, began) });
                }
            }
            // It stands here at once, and in the conversation when Claude Code reads it.
            "queue-operation" if row["operation"] == "enqueue" => {
                self.told(row["content"].as_str().unwrap_or_default(), at)
            }
            _ => {}
        }
    }

    /// Its shells have names. What one printed stands there only where the agent read it.
    fn copilot(&mut self, row: &Value) {
        static SHELL: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)shell ?id:? *`?([\w-]+)").expect("a valid pattern"));
        if row["agentId"].is_string() {
            return;
        }
        let at = row["timestamp"].as_str().and_then(seconds).unwrap_or_default();
        let (d, text) = (&row["data"], |value: &Value| value.as_str().unwrap_or_default().to_string());
        let call = text(&d["toolCallId"]);
        match row["type"].as_str().unwrap_or_default() {
            "tool.execution_start" => {
                let input = &d["arguments"];
                let reads = matches!(d["toolName"].as_str(), Some("read_bash" | "read_powershell"));
                if input["mode"] == "async" || reads {
                    let about = if reads { String::new() } else { text(&input["description"]) };
                    self.calls.insert(call, (text(&input["shellId"]), about, text(&input["command"]), at));
                } else if matches!(d["toolName"].as_str(), Some("stop_bash" | "stop_powershell")) {
                    self.end(&text(&input["shellId"]), at, State::Stopped, None);
                }
            }
            "tool.execution_complete" => {
                let Some((shell, about, command, began)) = self.calls.remove(&call) else { return };
                let printed = texts(&d["result"]["content"]);
                if command.is_empty() {
                    if let Some(task) = self.all.iter_mut().rfind(|task| task.id == shell) {
                        task.prints(&printed);
                    }
                } else if d["success"] != false {
                    let named = SHELL.captures(&printed).map(|found| found[1].to_string());
                    let id = Some(shell).filter(|shell| !shell.is_empty()).or(named).unwrap_or(call);
                    self.all.push(Task { stays: COPILOTS.into(), ..Task::new(&id, &about, &command, began) });
                }
            }
            "system.notification" if d["kind"]["type"] == "shell_completed" => {
                let code = d["kind"]["exitCode"].as_i64();
                let state = if code == Some(0) { State::Done } else { State::Failed };
                self.end(&text(&d["kind"]["shellId"]), at, state, code.filter(|code| *code != 0));
            }
            _ => {}
        }
    }

    fn told(&mut self, text: &str, at: i64) {
        static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"exit code (\d+)\)?$").expect("a valid pattern"));
        for note in text.split("<task-notification>").skip(1) {
            let tag = |name: &str| {
                let (_, rest) = note.split_once(&format!("<{name}>"))?;
                Some(rest.split_once(&format!("</{name}>"))?.0.trim())
            };
            let state = match tag("status") {
                Some("completed") => State::Done,
                Some("failed") => State::Failed,
                Some("killed" | "stopped") => State::Stopped,
                _ => continue,
            };
            let code = tag("summary").and_then(|text| CODE.captures(text)?[1].parse().ok()).filter(|code| *code != 0);
            if let Some(id) = tag("task-id") {
                self.end(id, at, state, code);
                if let Some(task) = self.all.iter_mut().rfind(|task| task.id == id && task.printed.is_none()) {
                    task.printed = tag("output-file").and_then(|path| printed(path, id));
                }
            }
        }
    }

    /// The first word about its end counts.
    fn end(&mut self, id: &str, at: i64, state: State, code: Option<i64>) {
        if let Some(task) = self.all.iter_mut().rfind(|task| task.id == id && task.ended.is_none()) {
            (task.ended, task.state, task.code) = (Some(at.max(task.began)), state, code);
        }
    }
}

/// A transcript is not trusted: only a file that is called like the task counts, in a folder of tasks.
fn printed(path: &str, id: &str) -> Option<PathBuf> {
    let path = PathBuf::from(path);
    let plain = !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric());
    let named = path.file_name()?.to_str()? == format!("{id}.output") && path.parent()?.file_name()? == "tasks";
    (plain && named && path.is_absolute()).then_some(path)
}

#[cfg(test)]
mod tests;
