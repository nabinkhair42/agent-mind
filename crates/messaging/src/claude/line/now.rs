//! What a Claude Code session that AgentMind runs is and does at this moment, from the rows of its program
//! (`docs/providers/claude-code.md`, "The direct line").

use crate::agents::BUILT_IN;
use crate::claude::asked::{decision, wants};
use crate::claude::live::Told;
use crate::line::Heard;
use crate::{Command, What};
use agentmind::live::{Answer, Did, blocked, now};
use agentmind::models::is_id;
use agentmind::modes::BYPASS;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq)]
pub enum Note {
    Read(String),
    /// A stop took this one back before Claude Code read it. It knows the key, and would not take it again.
    Back(String),
    /// A stop came before Claude Code wrote this one down, so the conversation does not have it.
    Unread(String),
    Failed,
    /// The conversation has the words, and no answer to them.
    Unreached,
    /// The organization of the account that is signed in now may not go on with the conversation. These words had no answer.
    Refused(String),
    /// Only for the log.
    Log(What, String),
    /// With the key of the words that the conversation does not have.
    Silent(Option<String>),
}

struct Prompt {
    id: String,
    key: String,
    words: String,
    /// It works on them. Only with the first piece of an answer it also writes them down, and until then they are lost when
    /// its program ends.
    begun: bool,
}

pub struct Now {
    /// So that no turn of an earlier program has the same name.
    name: String,
    pub turn: Option<String>,
    pub began: Instant,
    turns: u64,
    prompts: Vec<Prompt>,
    /// For the case that nobody may answer them.
    words: String,
    tells: bool,
    asks: BTreeMap<String, Value>,
    /// Why auto mode blocked a call, by its id. The end of the turn says what it was.
    denied: BTreeMap<String, String>,
    /// For a page that opens after the turn.
    pub blocked: Option<Did>,
    /// The tools that run, also those of sub-agents.
    tools: HashSet<String>,
    pub background: bool,
    pub behind: Vec<String>,
    limit: bool,
    retries: bool,
    /// With another account than the one it began with.
    pub switched: bool,
    pub stops: bool,
    pub answered: bool,
    pub mode: Option<String>,
    /// Claude Code takes the mode without checks only at a start, so until then AgentMind says yes for the person.
    pub free: bool,
    /// While a turn on somebody else's words has the mode that the person chose in it: the one from before.
    pub lent: Option<String>,
    /// The last of them. Claude Code is asked for it once more with the next message, because nobody waits for its yes at
    /// the end of a turn.
    pub before: Option<String>,
    /// The mode without checks is for the next words of the person too.
    pub stays: bool,
    /// They turned the checks on again in a program that began without.
    pub checked: bool,
    pub commands: Vec<Command>,
    /// As `initialize` gave them, and the names of the skills among them from `system/init`. None from an older Claude
    /// Code, which names none.
    listed: Value,
    skills: Option<Vec<String>>,
    terminal: Vec<String>,
    /// The commands changed since they were last written down.
    pub relisted: bool,
    pub pid: Option<u64>,
    told: Told,
    step: u64,
    pub heard: Heard,
    pub notes: Vec<Note>,
    pub last: Instant,
    pub gone: bool,
    pub errors: String,
}

impl Now {
    pub fn new(name: String, switched: bool) -> Self {
        Self {
            name,
            turn: None,
            began: Instant::now(),
            turns: 0,
            prompts: Vec::new(),
            words: String::new(),
            tells: false,
            asks: BTreeMap::new(),
            denied: BTreeMap::new(),
            blocked: None,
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
            lent: None,
            before: None,
            stays: false,
            checked: false,
            commands: Vec::new(),
            listed: Value::Null,
            skills: None,
            terminal: Vec::new(),
            relisted: false,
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

    pub fn busy(&self) -> bool {
        self.turn.is_some() || self.prompts.iter().any(|prompt| !prompt.begun)
    }

    /// Nobody gave it words yet, and it began no turn by itself.
    pub fn unused(&self) -> bool {
        self.turns == 0 && self.prompts.is_empty()
    }

    pub fn prompted(&mut self, id: &str, key: &str, words: &str) {
        self.prompts.push(Prompt { id: id.into(), key: key.into(), words: words.into(), begun: false });
    }

    pub fn waits(&self, id: &str) -> bool {
        self.prompts.iter().any(|prompt| prompt.id == id && !prompt.begun)
    }

    /// True for a question that needs words.
    pub fn asks(&self) -> Option<bool> {
        let words = |asked: &Value| matches!(asked["name"].as_str(), Some("AskUserQuestion" | "ExitPlanMode"));
        (!self.asks.is_empty()).then(|| self.asks.values().any(words))
    }

    /// Claude Code waits for its server. A tool, the person and a used-up limit may take their time.
    pub fn silent(&self, limit: Duration) -> bool {
        self.turn.is_some()
            && self.tools.is_empty()
            && self.asks.is_empty()
            && !self.limit
            && self.last.elapsed() > limit
    }

    pub fn begins(&mut self, said: &Value) {
        self.listed = said["commands"].clone();
        // The person's own first, and otherwise in Claude Code's order.
        if let Some(all) = self.listed.as_array_mut() {
            all.sort_by_key(|one| one["builtin"] == true);
        }
        self.offer();
        self.mode = said["current_permission_mode"].as_str().map(String::from);
        self.pid = said["pid"].as_u64();
    }

    /// Those that give the agent something to do: the person's own, and of Claude Code's own the skills and `BUILT_IN`.
    /// Never those that only its terminal can show, or one whose name begins with `_`.
    fn offered(&self, one: &Value) -> bool {
        let Some(name) = one["name"].as_str() else { return false };
        let own = BUILT_IN.contains(&name) || self.skills.iter().flatten().any(|skill| skill == name);
        !name.starts_with('_') && !self.terminal.iter().any(|only| only == name) && (one["builtin"] != true || own)
    }

    fn offer(&mut self) {
        let all = self.listed.as_array().into_iter().flatten();
        let about = |one: &Value| one["description"].as_str().unwrap_or_default().to_string();
        self.commands = all
            .filter(|one| self.offered(one))
            .map(|one| Command { name: one["name"].as_str().unwrap_or_default().into(), about: about(one) })
            .collect();
    }

    /// In the form of `initialize`, where an offered one of Claude Code's own counts as the person's.
    pub fn listed(&self) -> Value {
        let mark = |one: &Value| {
            let mut one = one.clone();
            if self.offered(&one) {
                one["builtin"] = false.into();
            } else if one["builtin"] != true {
                one["builtin"] = true.into(); // Hidden.
            }
            one
        };
        self.listed.as_array().into_iter().flatten().map(mark).collect()
    }

    /// A request that nobody here can answer gets the answer that this returns.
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
                self.blocks(&row["permission_denials"]);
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
            "init" => {
                if let Some(skills) = row["skills"].as_array() {
                    let names = |all: &[Value]| all.iter().filter_map(Value::as_str).map(String::from).collect();
                    self.skills = Some(names(skills));
                    self.terminal =
                        names(row["terminal_slash_commands"].as_array().map(Vec::as_slice).unwrap_or_default());
                    self.offer();
                    self.relisted = true;
                }
                self.begin();
            }
            // Another reason is a rule of the person or a hook, which words do not change.
            "permission_denied" if row["decision_reason_type"] == "classifier" => {
                let text = |name: &str| row[name].as_str().unwrap_or_default().to_string();
                self.denied.insert(text("tool_use_id"), text("decision_reason"));
            }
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

    fn blocks(&mut self, denials: &Value) {
        let denied = std::mem::take(&mut self.denied);
        let last = denials.as_array().into_iter().flatten().rev().find_map(|one| {
            let id = one["tool_use_id"].as_str()?;
            Some(blocked(id, one["tool_name"].as_str()?, &one["tool_input"], denied.get(id)?))
        });
        if let Some(last) = last.map(Did::Blocked) {
            self.tell(last.clone());
            self.blocked = Some(last);
        }
    }

    /// A turn can also begin by itself, when a command in the background has ended.
    fn begin(&mut self) {
        if self.turn.is_some() {
            return;
        }
        self.turns += 1;
        let name = format!("{}-{}", self.name, self.turns);
        self.turn = Some(name.clone());
        self.began = Instant::now();
        (self.stops, self.answered, self.step, self.told) = (false, false, 0, Told::default());
        self.words.clear();
        self.denied.clear();
        self.blocked = None;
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

    fn read(&mut self, id: &str) {
        if let Some(ix) = self.prompts.iter().position(|prompt| prompt.id == id) {
            let Prompt { key, words, .. } = self.prompts.remove(ix);
            self.words = words;
            self.notes.push(Note::Read(key));
        }
    }

    pub fn unread(&mut self) -> Option<String> {
        let ix = self.prompts.iter().position(|prompt| prompt.begun)?;
        Some(self.prompts.remove(ix).key)
    }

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

    /// In the words in which the add-on tells it.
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

    /// Returns the answers for what it asks already. A question to the person stays.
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

    /// None when Claude Code did not offer that, or does not wait for it.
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
