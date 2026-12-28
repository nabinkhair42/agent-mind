//! The commands that an agent runs in the background: when each began and ended, how, and what it printed. They are read
//! from the transcript when somebody looks, and never stored. So far only Claude Code writes them down.

use crate::error::Res;
use crate::ingest::Agent;
use crate::live::seconds;
use crate::secrets::clean;
use crate::steps::{LONGEST_OUTPUT, Output, end_of, texts};
use crate::store::{clean_body, clip};
use regex::Regex;
use regex::bytes::Regex as Bytes;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Runs,
    Done,
    Failed,
    /// By the agent or by a person.
    Stopped,
    /// No end was written down, and the program that it belonged to is gone.
    Unknown,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Task {
    pub id: String,
    /// What the agent says that it is for, or else the command.
    pub name: String,
    command: String,
    /// In seconds since 1970, as the end.
    pub began: i64,
    pub ended: Option<i64>,
    pub state: State,
    /// The number with which it ended, when that is not 0.
    pub code: Option<i64>,
    printed: Option<PathBuf>,
}

impl Task {
    /// The command and the end of what it printed until now. None as its text when Claude Code has thrown that away.
    pub fn output(&self) -> Output {
        let asked = clean_body(self.command.trim_end());
        let read = |path: &PathBuf| -> std::io::Result<String> {
            let mut file = File::open(path)?;
            let long = file.metadata()?.len().saturating_sub(LONGEST_OUTPUT as u64);
            file.seek(SeekFrom::Start(long))?;
            let mut bytes = Vec::new();
            file.take(LONGEST_OUTPUT as u64).read_to_end(&mut bytes)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        };
        let found = self.printed.as_ref().and_then(|path| read(path).ok()).map(|text| end_of(&text));
        let (text, cut) = found.unzip();
        Output { asked, text, cut: cut.unwrap_or_default(), pictures: 0 }
    }
}

/// The tasks of one session, and how far its transcript was read.
#[derive(Default)]
pub struct Tasks {
    path: PathBuf,
    at: u64,
    /// What was called and has not come back: the name of the tool, what it is for, the command, and when.
    calls: HashMap<String, (String, String, String, i64)>,
    all: Vec<Task>,
}

static NAMES: LazyLock<Bytes> = LazyLock::new(|| {
    Bytes::new(r#""name":"(Bash|PowerShell|Monitor|TaskStop)"|"tool_result"|<task-notification>"#)
        .expect("a valid pattern")
});

impl Tasks {
    /// Those of the session with this transcript, the latest first. `since` is when the program began that has the session
    /// open now, and None when none has.
    pub fn read(&mut self, agent: Agent, path: &Path, since: Option<i64>) -> Res<Vec<Task>> {
        if agent != Agent::Claude {
            return Ok(Vec::new());
        }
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
                self.row(&serde_json::from_slice(&line).unwrap_or_default());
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
            "user" if row["origin"]["kind"] == "task-notification" => {
                let text = content.as_str().map_or_else(|| texts(content), String::from);
                self.told(&text, at);
            }
            "user" => {
                let came = &row["toolUseResult"];
                for part in content.as_array().into_iter().flatten().filter(|part| part["type"] == "tool_result") {
                    let Some(call) = part["tool_use_id"].as_str().and_then(|id| self.calls.remove(id)) else {
                        continue;
                    };
                    let (tool, about, command, began) = call;
                    let id = came["backgroundTaskId"].as_str();
                    let Some(id) = id.or(came["taskId"].as_str().filter(|_| tool == "Monitor")) else { continue };
                    let name = [&about, &command].into_iter().map(|text| text.trim()).find(|text| !text.is_empty());
                    let name = name.and_then(|name| name.lines().next()).unwrap_or("A command");
                    self.all.push(Task {
                        id: id.into(),
                        name: clip(&clean(name), 200),
                        printed: came["backgroundOutputPath"].as_str().and_then(|path| printed(path, id)),
                        command,
                        began,
                        ended: None,
                        state: State::Runs,
                        code: None,
                    });
                }
            }
            // It stands here at once, and in the conversation when Claude Code reads it.
            "queue-operation" if row["operation"] == "enqueue" => {
                self.told(row["content"].as_str().unwrap_or_default(), at)
            }
            _ => {}
        }
    }

    /// What Claude Code tells itself when a task ends.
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

/// The file with what a task printed. A transcript is not trusted: only a file that is called like the task counts, in a folder
/// of tasks.
fn printed(path: &str, id: &str) -> Option<PathBuf> {
    let path = PathBuf::from(path);
    let plain = !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric());
    let named = path.file_name()?.to_str()? == format!("{id}.output") && path.parent()?.file_name()? == "tasks";
    (plain && named && path.is_absolute()).then_some(path)
}

#[cfg(test)]
mod tests;
