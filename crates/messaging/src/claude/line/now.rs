//! What a Claude Code session that AgentMind runs is and does at this moment, from the rows of its program
//! (`docs/agents.md`, "The direct line to Claude Code").

use crate::agents::BUILT_IN;
use crate::claude::asked::{decision, wants};
use crate::claude::live::Told;
use crate::line::Heard;
use crate::{Command, What};
use agentmind::live::{Answer, Did, now};
use agentmind::models::is_id;
use agentmind::modes::BYPASS;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

/// What the graph of this computer has to know about a session, see `line::settle`.
#[derive(Debug, PartialEq)]
pub enum Note {
    /// Claude Code wrote down the follow-up with this key.
    Read(String),
    /// A stop took this one back before Claude Code read it. It knows the key, and would not take it again.
    Back(String),
    /// A stop came before Claude Code wrote this one down, so the conversation does not have it.
    Unread(String),
    /// The turn ended with an error.
    Failed,
    /// Claude Code gave up to reach its server. The conversation has the words, and no answer to them.
    Unreached,
    /// The organization of the account that is signed in now may not go on with the conversation. These words had no answer.
    Refused(String),
    /// Only for the log: its program, and that a stop had to end it.
    Log(What, String),
    /// Nothing came for too long, so the turn was ended. With the key of the words that the conversation does not have.
    Silent(Option<String>),
}

/// Words that Claude Code got.
struct Prompt {
    id: String,
    key: String,
    words: String,
    /// It works on them. Only with the first piece of an answer it also writes them down, and until then they are lost when
    /// its program ends.
    begun: bool,
}

pub struct Now {
    /// What the names of its turns begin with, so that none of an earlier program has the same one.
    name: String,
    /// The name of the turn that runs.
    pub turn: Option<String>,
    turns: u64,
    prompts: Vec<Prompt>,
    /// The words of the turn that runs, for the case that nobody may answer them.
    words: String,
    /// It says itself when a turn begins and ends.
    tells: bool,
    /// What waits for the person, by the id of the request.
    asks: BTreeMap<String, Value>,
    /// The tools that run, also those of sub-agents.
    tools: HashSet<String>,
    /// Commands or agents go on behind the turn.
    pub background: bool,
    /// Those that are commands, each in a few words.
    pub behind: Vec<String>,
    /// It waits until a used-up limit is over.
    limit: bool,
    /// It tries again to reach its server.
    retries: bool,
    /// The session goes on with another account than the one it began with.
    pub switched: bool,
    /// Somebody ends the turn.
    pub stops: bool,
    /// An answer came in this turn.
    pub answered: bool,
    pub mode: Option<String>,
    /// The person turned off all checks while it worked. Claude Code takes that mode only at a start, so until then AgentMind
    /// says yes for them.
    pub free: bool,
    pub commands: Vec<Command>,
    /// The process, as it says itself.
    pub pid: Option<u64>,
    told: Told,
    step: u64,
    pub heard: Heard,
    pub notes: Vec<Note>,
    /// When the last row came.
    pub last: Instant,
    pub gone: bool,
    /// What it wrote as an error.
    pub errors: String,
}

impl Now {
    pub fn new(name: String, switched: bool) -> Self {
        Self {
            name,
            turn: None,
            turns: 0,
            prompts: Vec::new(),
            words: String::new(),
            tells: false,
            asks: BTreeMap::new(),
            tools: HashSet::new(),
            background: false,
            behind: Vec::new(),
            limit: false,
            retries: false,
            switched,
            stops: false,
            answered: false,
            mode: None,
            free: false,
            commands: Vec::new(),
            pid: None,
            told: Told::default(),
            step: 0,
            heard: Heard::default(),
            notes: vec![Note::Log(What::ProgramStarted, String::new())],
            last: Instant::now(),
            gone: false,
            errors: String::new(),
        }
    }

    /// It works, or has words that it did not begin on.
    pub fn busy(&self) -> bool {
        self.turn.is_some() || self.prompts.iter().any(|prompt| !prompt.begun)
    }

    pub fn prompted(&mut self, id: &str, key: &str, words: &str) {
        self.prompts.push(Prompt { id: id.into(), key: key.into(), words: words.into(), begun: false });
    }

    /// Whether Claude Code has not begun on these words.
    pub fn waits(&self, id: &str) -> bool {
        self.prompts.iter().any(|prompt| prompt.id == id && !prompt.begun)
    }

    /// Whether it asks, and whether that is a question that needs words.
    pub fn asks(&self) -> Option<bool> {
        let words = |asked: &Value| matches!(asked["name"].as_str(), Some("AskUserQuestion" | "ExitPlanMode"));
        (!self.asks.is_empty()).then(|| self.asks.values().any(words))
    }

    /// Whether Claude Code waits for its server and heard nothing for so long. A tool, the person and a used-up limit may take
    /// their time.
    pub fn silent(&self, limit: Duration) -> bool {
        self.turn.is_some()
            && self.tools.is_empty()
            && self.asks.is_empty()
            && !self.limit
            && self.last.elapsed() > limit
    }

    /// What it said about itself when it began.
    pub fn begins(&mut self, said: &Value) {
        let command = |one: &Value| {
            let name = one["name"].as_str()?;
            (one["builtin"] != true || BUILT_IN.contains(&name))
                .then(|| Command { name: name.into(), about: one["description"].as_str().unwrap_or_default().into() })
        };
        self.commands = said["commands"].as_array().into_iter().flatten().filter_map(command).collect();
        self.mode = said["current_permission_mode"].as_str().map(String::from);
        self.pid = said["pid"].as_u64();
    }

    /// Takes in a row. A request that nobody here can answer gets the answer that this returns.
    pub fn hear(&mut self, row: &Value) -> Option<Value> {
        (self.last, self.limit) = (Instant::now(), false);
        let own = row["parent_tool_use_id"].is_null();
        for id in row["user_message_uuids"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            self.prompts.iter_mut().filter(|prompt| prompt.id == id).for_each(|prompt| prompt.begun = true);
        }
        match row["type"].as_str().unwrap_or_default() {
            "system" => self.system(row),
            "control_request" => return self.asked(&row["request_id"], &row["request"]),
            // It asks no more, or somebody else answered.
            "control_cancel_request" => self.closed(row["request_id"].as_str().unwrap_or_default()),
            "user" if row["isReplay"] == true => self.read(row["uuid"].as_str().unwrap_or_default()),
            "user" => self.results(&row["message"]["content"], own),
            "assistant" => {
                self.answered |= own && row["is_api_error_message"] != true;
                let parts = row["message"]["content"].as_array().into_iter().flatten();
                self.tools.extend(
                    parts
                        .filter(|part| part["type"] == "tool_use")
                        .filter_map(|part| Some(part["id"].as_str()?.into())),
                );
            }
            "stream_event" if own => {
                if std::mem::take(&mut self.retries) {
                    self.tell(Did::Word(String::new()));
                }
                self.piece(&row["event"]);
            }
            "result" => {
                let refused = self.switched && row["api_error_status"] == 403;
                // Seen with 2.1.358 after ten tries in three minutes.
                let unreached = row["api_error"] == "connection_failed";
                let failed = if unreached { Note::Unreached } else { Note::Failed };
                self.notes.extend((row["is_error"] == true && !self.stops).then_some(failed));
                self.notes.extend(refused.then(|| Note::Refused(std::mem::take(&mut self.words))));
                if !self.tells {
                    self.end();
                }
            }
            _ => {}
        }
        None
    }

    fn system(&mut self, row: &Value) {
        if let Some(mode) = row["permissionMode"].as_str().filter(|_| !self.free) {
            self.mode = Some(mode.into());
        }
        match row["subtype"].as_str().unwrap_or_default() {
            "session_state_changed" => {
                self.tells = true;
                if row["state"] == "idle" { self.end() } else { self.begin() }
            }
            "init" => self.begin(),
            "background_tasks_changed" => {
                let tasks = row["tasks"].as_array().map(Vec::as_slice).unwrap_or_default();
                (self.background, self.behind) = (!tasks.is_empty(), crate::claude::commands_behind(tasks));
            }
            "api_retry" => {
                self.limit = row["usage_limit"].is_object();
                if !self.limit {
                    self.retries = true;
                    self.tell(Did::Word(format!(
                        "No answer from Claude, try {} of {}",
                        row["attempt"], row["max_retries"]
                    )));
                }
            }
            _ => {}
        }
    }

    /// A turn runs. One can also begin by itself, when a command in the background has ended.
    fn begin(&mut self) {
        if self.turn.is_some() {
            return;
        }
        self.turns += 1;
        let name = format!("{}-{}", self.name, self.turns);
        self.turn = Some(name.clone());
        (self.stops, self.answered, self.step, self.told) = (false, false, 0, Told::default());
        self.words.clear();
        self.heard.clear();
        self.tell(Did::Began);
        self.tell(Did::Turn(name));
    }

    fn end(&mut self) {
        self.tools.clear();
        self.withdraw();
        while let Some(key) = self.unread() {
            self.notes.push(if self.stops { Note::Unread(key) } else { Note::Read(key) });
        }
        if self.turn.is_none() {
            return;
        }
        self.tell(Did::Over);
        self.turn = None;
        self.heard.clear();
    }

    /// The program is gone, and the turn with it. `code` is how it ended, when it said so.
    pub fn lost(&mut self, code: Option<i32>) {
        let code = code.map_or(String::new(), |code| format!("code {code}"));
        self.notes.push(Note::Log(What::ProgramEnded, code));
        if !self.stops {
            while self.unread().is_some() {} // They stay as given, and `cut_off` gives them again.
        }
        self.end();
        self.gone = true;
        self.heard.leave();
    }

    fn tell(&mut self, did: Did) {
        if self.turn.is_some() {
            self.heard.tell(did, now());
        }
    }

    /// Claude Code wrote words down.
    fn read(&mut self, id: &str) {
        if let Some(ix) = self.prompts.iter().position(|prompt| prompt.id == id) {
            let Prompt { key, words, .. } = self.prompts.remove(ix);
            self.words = words;
            self.notes.push(Note::Read(key));
        }
    }

    /// The key of words that it works on and has not written down. It is asked for once.
    pub fn unread(&mut self) -> Option<String> {
        let ix = self.prompts.iter().position(|prompt| prompt.begun)?;
        Some(self.prompts.remove(ix).key)
    }

    /// A stop took back these words.
    pub fn back(&mut self, id: &str) {
        if let Some(ix) = self.prompts.iter().position(|prompt| prompt.id == id) {
            self.notes.push(Note::Back(self.prompts.remove(ix).key));
        }
    }

    fn results(&mut self, content: &Value, own: bool) {
        for part in content.as_array().into_iter().flatten().filter(|part| part["type"] == "tool_result") {
            let id = part["tool_use_id"].as_str().unwrap_or_default().to_string();
            self.tools.remove(&id);
            if own {
                let output = part["content"].as_str().unwrap_or_default().into();
                self.tell(if part["is_error"] == true { Did::Fails { id, output } } else { Did::Ends(id) });
            }
        }
    }

    /// A piece of the answer, in the words in which the add-on tells it.
    fn piece(&mut self, event: &Value) {
        let (index, delta, block) = (&event["index"], &event["delta"], &event["content_block"]);
        let row = match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                self.step += 1;
                json!({ "kind": "step", "step": self.step })
            }
            "content_block_start" if block["type"] == "tool_use" => {
                json!({ "kind": "tool", "index": index, "id": block["id"], "name": block["name"] })
            }
            "content_block_delta" => match delta["type"].as_str().unwrap_or_default() {
                "text_delta" => json!({ "kind": "text", "index": index, "text": delta["text"] }),
                "thinking_delta" => json!({ "kind": "thinking", "index": index, "text": delta["thinking"] }),
                "input_json_delta" => json!({ "kind": "input", "index": index, "json": delta["partial_json"] }),
                _ => return,
            },
            "content_block_stop" => json!({ "kind": "stop", "index": index }),
            _ => return,
        };
        self.told.row(&row).into_iter().for_each(|did| self.tell(did));
    }

    /// Claude Code asks before it uses a tool, or asks the person something.
    fn asked(&mut self, id: &Value, request: &Value) -> Option<Value> {
        let name = id.as_str().filter(|id| is_id(id));
        let (Some(name), "can_use_tool") = (name, request["subtype"].as_str().unwrap_or_default()) else {
            let error = "AgentMind does not know this request.";
            return Some(
                json!({ "type": "control_response", "response": { "subtype": "error", "request_id": id, "error": error } }),
            );
        };
        // Where its own window offers no lasting yes, there is none here.
        let once = request["suppress_always_allow_rule"] == true || request["auto_mode_unchecked"] == true;
        let suggestions = request["permission_suggestions"].as_array().filter(|_| !once).cloned().unwrap_or_default();
        let asked = json!({ "name": request["tool_name"], "input": request["input"], "suggestions": suggestions });
        self.begin();
        let wants = wants(name, &asked);
        self.asks.insert(name.into(), asked);
        if self.free && !wants.question {
            return self.permitted(name, &Answer::Allow);
        }
        self.tell(Did::Wants(wants));
        None
    }

    /// From now on it works without checks. Returns the answers for what it asks already. A question to the person stays.
    pub fn freed(&mut self) -> Vec<Value> {
        (self.free, self.mode) = (true, Some(BYPASS.into()));
        let asks: Vec<String> =
            self.asks.iter().filter(|(id, asked)| !wants(id, asked).question).map(|(id, _)| id.clone()).collect();
        asks.iter().filter_map(|id| self.permitted(id, &Answer::Allow)).collect()
    }

    fn closed(&mut self, id: &str) {
        if self.asks.remove(id).is_some() {
            self.tell(Did::Ends(id.into()));
        }
    }

    fn withdraw(&mut self) {
        let asks: Vec<String> = self.asks.keys().cloned().collect();
        asks.iter().for_each(|id| self.closed(id));
    }

    /// What Claude Code gets for the answer of a person. None when it did not offer that, or does not wait for it.
    pub fn permitted(&mut self, id: &str, answer: &Answer) -> Option<Value> {
        let asked = self.asks.get(id)?;
        let mut decision = decision(asked, answer)?;
        if decision["behavior"] == "allow" && decision["updatedInput"].is_null() {
            decision["updatedInput"] = asked["input"].clone();
        }
        self.closed(id);
        Some(
            json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id, "response": decision } }),
        )
    }
}

#[cfg(test)]
mod tests;
