//! What a row says to a page is in `told.rs`, the same as for Codex's shared server.

use crate::codex::shared::is_sealed;
use crate::codex::told::{Told, command, given};
use crate::line::Heard;
use crate::link::Failed;
use crate::{Blocked, What};
use agentmind::background::{State, Task};
use agentmind::live::{Answer, Did, Permission, now};
use agentmind::secrets::clean;
use agentmind::store::{BODY, clip};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// Before the key of a follow-up.
const OURS: &str = "agentmind-";
/// In bytes.
const ERRORS: usize = 4000;

#[derive(Debug, PartialEq)]
pub enum Note {
    Read(String),
    /// Its turn ended before that, so the conversation does not have it.
    Unread(String),
    /// For this reason, and with the key of words that the conversation does not have.
    Failed(String, Option<String>),
    /// Only for the log.
    Log(What, String),
}

/// The number of the request that began a turn last, and what Codex said to it.
type Begun = Option<(u64, Option<Result<(), Failed>>)>;

pub struct Ran {
    pub task: Task,
    /// It goes on without its turn.
    pub behind: bool,
    /// The number with which Codex ends it.
    pub process: Value,
}

pub struct Now {
    pub thread: String,
    pub turn: Option<String>,
    pub begun: Begun,
    pub unread: Vec<String>,
    /// By our ids, with the id of Codex's request.
    asks: BTreeMap<String, (Value, Permission)>,
    pub told: Told,
    pub heard: Heard,
    pub stops: bool,
    pub answered: bool,
    error: Value,
    /// The commands that run, and those that ended in the background.
    pub ran: BTreeMap<String, Ran>,
    pub notes: Vec<Note>,
    pub last: Instant,
    pub gone: bool,
    pub errors: String,
}

impl Now {
    pub fn new() -> Self {
        Self {
            thread: String::new(),
            turn: None,
            begun: None,
            unread: Vec::new(),
            asks: BTreeMap::new(),
            told: Told::default(),
            heard: Heard::default(),
            stops: false,
            answered: false,
            error: Value::Null,
            ran: BTreeMap::new(),
            notes: vec![Note::Log(What::ProgramStarted, String::new())],
            last: Instant::now(),
            gone: false,
            errors: String::new(),
        }
    }

    pub fn busy(&self) -> bool {
        self.turn.is_some() || matches!(self.begun, Some((_, None)))
    }

    /// True for a question that needs words.
    pub fn asks(&self) -> Option<bool> {
        (!self.asks.is_empty()).then(|| self.asks.values().any(|(_, asked)| asked.question || !asked.asks.is_empty()))
    }

    pub fn behind(&self) -> impl Iterator<Item = &Task> {
        self.ran.values().filter(|ran| ran.behind).map(|ran| &ran.task)
    }

    /// Such a command ends with the program.
    pub fn serves(&self) -> bool {
        self.behind().any(|task| task.state == State::Runs)
    }

    fn runs(&mut self, method: &str, params: &Value) {
        let item = &params["item"];
        let id = item["id"].as_str().or(params["itemId"].as_str()).unwrap_or_default();
        match method {
            "item/started" if item["type"] == "commandExecution" => {
                let task = Task::new(id, "", &command(item), now());
                self.ran.insert(id.into(), Ran { task, behind: false, process: item["processId"].clone() });
            }
            "item/commandExecution/outputDelta" => {
                if let Some(ran) = self.ran.get_mut(id) {
                    ran.task.prints(params["delta"].as_str().unwrap_or_default());
                }
            }
            "item/completed" if self.ran.get(id).is_some_and(|ran| !ran.behind) => drop(self.ran.remove(id)),
            "item/completed" => {
                if let Some(Ran { task, .. }) = self.ran.get_mut(id).filter(|ran| ran.task.state == State::Runs) {
                    task.over(now(), item["exitCode"].as_i64());
                }
            }
            _ => {}
        }
    }

    /// For a request that nobody waits for at that place. The answer comes before the first row of the turn.
    pub fn answered(&mut self, number: u64, how: Result<Value, Failed>) {
        self.last = Instant::now();
        let Some((_, said)) = self.begun.as_mut().filter(|(begun, _)| *begun == number) else { return };
        let turn = how.as_ref().ok().and_then(|given| given["turn"]["id"].as_str()).map(String::from);
        *said = Some(how.map(drop));
        if let Some(turn) = turn {
            self.begin(&turn);
        }
    }

    /// A request that nobody here can answer gets what this returns, and null for one that is not known.
    pub fn hear(&mut self, message: &Value) -> Option<Value> {
        self.last = Instant::now();
        let (method, params) = (message["method"].as_str().unwrap_or_default(), &message["params"]);
        let (own, turn) = (params["threadId"] == *self.thread, &params["turn"]);
        match method {
            _ if !message["id"].is_null() => return self.asked(method, message),
            "serverRequest/resolved" => self.asks.retain(|_, (request, _)| *request != params["requestId"]),
            "item/started" if !own => {
                self.told.helper(&params["item"]);
                return None;
            }
            _ if !own => return None,
            "item/commandExecution/outputDelta" => {
                self.runs(method, params);
                return None;
            }
            "turn/started" => {
                self.begin(turn["id"].as_str().unwrap_or_default());
                return None;
            }
            "turn/completed" if turn["id"].as_str() != self.turn.as_deref() => return None,
            "item/completed" => match params["item"]["type"].as_str() {
                Some("userMessage") => self.read(params["item"]["clientId"].as_str().unwrap_or_default()),
                Some("reasoning") => {}
                _ => self.answered = true,
            },
            "error" if params["willRetry"] != true => self.error = params["error"].clone(),
            _ => {}
        }
        self.runs(method, params);
        for (did, at) in self.told.message(message) {
            self.tell(did, at);
        }
        if method == "turn/completed" {
            self.end(turn);
        }
        None
    }

    fn tell(&mut self, did: Did, at: i64) {
        if self.turn.is_some() {
            self.heard.tell(did, at);
        }
    }

    /// A turn can also begin by itself, when something waited in Codex's own queue.
    fn begin(&mut self, turn: &str) {
        if self.turn.as_deref() == Some(turn) {
            return;
        }
        self.turn = Some(turn.into());
        (self.stops, self.answered, self.error) = (false, false, Value::Null);
        self.heard.clear();
        self.tell(Did::Began, now());
        self.tell(Did::Turn(turn.into()), now());
    }

    fn read(&mut self, id: &str) {
        let key = id.strip_prefix(OURS).unwrap_or_default();
        if let Some(ix) = self.unread.iter().position(|unread| unread == key) {
            self.notes.push(Note::Read(self.unread.remove(ix)));
        }
    }

    fn end(&mut self, turn: &Value) {
        let error = if turn["error"].is_null() { std::mem::take(&mut self.error) } else { turn["error"].clone() };
        let whole = turn["status"] == "completed";
        let mut unread = std::mem::take(&mut self.unread).into_iter();
        // The transcript has the time when a used-up limit is over, and the words go on then.
        if !whole && !self.stops && !error.is_null() && !limit(&error) {
            self.notes.push(Note::Failed(why(&error), unread.next()));
        }
        self.notes.extend(unread.map(if whole { Note::Read } else { Note::Unread }));
        self.over();
    }

    fn over(&mut self) {
        self.ran.values_mut().for_each(|ran| ran.behind = true);
        self.asks.clear();
        self.turn = None;
        self.heard.clear();
    }

    pub fn lost(&mut self, code: Option<i32>) {
        let code = code.map_or(String::new(), |code| format!("code {code}"));
        self.notes.push(Note::Log(What::ProgramEnded, code));
        let unread = std::mem::take(&mut self.unread);
        if self.stops {
            self.notes.extend(unread.into_iter().map(Note::Unread)); // Else they stay as given, and `cut_off` looks after them.
        }
        if let Some((_, said @ None)) = &mut self.begun {
            *said = Some(Err(Failed::Gone));
        }
        self.tell(Did::Over, now());
        self.over();
        self.heard.leave();
        self.gone = true;
    }

    /// No other program has this session open, so what cannot be answered on the page is refused, as `codex exec` does
    /// it.
    fn asked(&mut self, method: &str, message: &Value) -> Option<Value> {
        if self.turn.is_some() {
            for (did, at) in self.told.message(message) {
                // The page lets nobody allow what it cannot show whole.
                if let Did::Wants(asked) = &did
                    && asked.answerable()
                    && asked.text.chars().count() <= BODY
                {
                    self.asks.insert(asked.id.clone(), (message["id"].clone(), asked.clone()));
                    self.tell(did, at);
                    return None;
                }
            }
        }
        Some(match method {
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                json!({ "decision": "decline" })
            }
            "item/tool/requestUserInput" => json!({ "answers": {} }),
            "item/permissions/requestApproval" => json!({ "permissions": {} }),
            "mcpServer/elicitation/request" => json!({ "action": "decline", "content": null }),
            _ => Value::Null,
        })
    }

    /// With the id of Codex's request. None when Codex did not offer that, or does not wait for it.
    pub fn permitted(&mut self, id: &str, answer: &Answer) -> Option<(Value, Value)> {
        let result = given(&self.asks.get(id)?.1, answer)?;
        let (request, _) = self.asks.remove(id)?;
        self.tell(Did::Ends(id.into()), now());
        Some((request, result))
    }

    pub fn complains(&mut self, words: &str) {
        self.errors.push_str(words);
        let from = self.errors.len().saturating_sub(ERRORS);
        self.errors = self.errors.split_off(self.errors.ceil_char_boundary(from));
    }
}

pub fn named(key: &str) -> String {
    format!("{OURS}{key}")
}

fn limit(error: &Value) -> bool {
    error["codexErrorInfo"]
        .as_str()
        .is_some_and(|what| what == "usageLimitExceeded" || what.ends_with("SpendLimitExceeded"))
}

fn why(error: &Value) -> String {
    if error["codexErrorInfo"] == "unauthorized" {
        return "Codex is not signed in any more. Sign in to it again, then send this.".into();
    }
    if is_sealed(error) {
        return Blocked::OtherThoughts.to_string();
    }
    let words = error["message"].as_str().unwrap_or_default().trim();
    let words = if words.is_empty() { "It gave no reason." } else { words };
    format!("Codex stopped with an error. {}", clip(&clean(&agentmind::turns::plain(words)), 300))
}

#[cfg(test)]
mod tests;
