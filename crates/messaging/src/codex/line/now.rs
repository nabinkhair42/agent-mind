//! What a Codex session that AgentMind runs is and does at this moment, from the rows of its app server. What a row says to a
//! page is in `told.rs`, the same as for Codex's shared server.

use crate::What;
use crate::codex::told::{Told, given};
use crate::line::Heard;
use crate::link::Failed;
use agentmind::live::{Answer, Did, Permission, now};
use agentmind::secrets::clean;
use agentmind::store::{BODY, clip};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// How a follow-up is named to Codex, before its key.
const OURS: &str = "agentmind-";
/// How much of what the program wrote as errors is kept, in bytes.
const ERRORS: usize = 4000;

/// What the graph of this computer has to know about a session, see `line::settle`.
#[derive(Debug, PartialEq)]
pub enum Note {
    /// Codex wrote down the follow-up with this key.
    Read(String),
    /// Its turn ended before that, so the conversation does not have it.
    Unread(String),
    /// The turn ended with an error, for this reason. With the key of words that the conversation does not have.
    Failed(String, Option<String>),
    /// Only for the log: its program, and that a stop had to end it.
    Log(What, String),
}

/// The request that began a turn last: its number, and what Codex said to it.
type Begun = Option<(u64, Option<Result<(), Failed>>)>;

pub struct Now {
    pub thread: String,
    /// Codex's name for the turn that runs.
    pub turn: Option<String>,
    pub begun: Begun,
    /// The keys of the follow-ups that Codex has and did not write down yet.
    pub unread: Vec<String>,
    /// What waits for the person, by our ids, with the id of Codex's request.
    asks: BTreeMap<String, (Value, Permission)>,
    pub told: Told,
    pub heard: Heard,
    /// Somebody ends the turn.
    pub stops: bool,
    /// Something came of this turn.
    pub answered: bool,
    /// The error that Codex named last in this turn.
    error: Value,
    pub notes: Vec<Note>,
    /// When the last row came.
    pub last: Instant,
    pub gone: bool,
    /// The end of what the program wrote as errors.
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
            notes: vec![Note::Log(What::ProgramStarted, String::new())],
            last: Instant::now(),
            gone: false,
            errors: String::new(),
        }
    }

    /// It works, or has words that it said nothing to.
    pub fn busy(&self) -> bool {
        self.turn.is_some() || matches!(self.begun, Some((_, None)))
    }

    /// Whether it asks, and whether that is a question that needs words.
    pub fn asks(&self) -> Option<bool> {
        (!self.asks.is_empty()).then(|| self.asks.values().any(|(_, asked)| asked.question || !asked.asks.is_empty()))
    }

    /// The answer to a request that nobody waits for at that place. It comes before the first row of the turn.
    pub fn answered(&mut self, number: u64, how: Result<Value, Failed>) {
        self.last = Instant::now();
        let Some((_, said)) = self.begun.as_mut().filter(|(begun, _)| *begun == number) else { return };
        let turn = how.as_ref().ok().and_then(|given| given["turn"]["id"].as_str()).map(String::from);
        *said = Some(how.map(drop));
        if let Some(turn) = turn {
            self.begin(&turn);
        }
    }

    /// Takes in a row. A request that nobody here can answer gets what this returns, and null for one that is not known.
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

    /// A turn runs. One can also begin by itself, when something waited in Codex's own queue.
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

    /// Codex wrote words down.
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
        self.asks.clear();
        self.turn = None;
        self.heard.clear();
    }

    /// The program is gone, and the turn with it. `code` is how it ended, when it said so.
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

    /// Codex asks before it does something, or asks the person something. No other program has this session open, so what
    /// cannot be answered on the page is refused, as `codex exec` does it.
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

    /// The id of Codex's request, and what it gets for the answer of a person. None when it did not offer that, or does not
    /// wait for it.
    pub fn permitted(&mut self, id: &str, answer: &Answer) -> Option<(Value, Value)> {
        let result = given(&self.asks.get(id)?.1, answer)?;
        let (request, _) = self.asks.remove(id)?;
        self.tell(Did::Ends(id.into()), now());
        Some((request, result))
    }

    /// The program wrote this as an error.
    pub fn complains(&mut self, words: &str) {
        self.errors.push_str(words);
        let from = self.errors.len().saturating_sub(ERRORS);
        self.errors = self.errors.split_off(self.errors.ceil_char_boundary(from));
    }
}

/// The id under which Codex gets the follow-up with this key.
pub fn named(key: &str) -> String {
    format!("{OURS}{key}")
}

/// Whether the account has nothing left, in the words of `CodexErrorInfo`.
fn limit(error: &Value) -> bool {
    error["codexErrorInfo"]
        .as_str()
        .is_some_and(|what| what == "usageLimitExceeded" || what.ends_with("SpendLimitExceeded"))
}

fn why(error: &Value) -> String {
    if error["codexErrorInfo"] == "unauthorized" {
        return "Codex is not signed in any more. Sign in to it again, then send this.".into();
    }
    let words = error["message"].as_str().unwrap_or_default().trim();
    let words = if words.is_empty() { "It gave no reason." } else { words };
    format!("Codex stopped with an error. {}", clip(&clean(words), 300))
}

#[cfg(test)]
mod tests;
