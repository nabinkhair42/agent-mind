mod offers;

pub use offers::What;

use super::form::{declined, filled, form};
use super::log::Log;
use super::provider::{Provider, Steers, frees};
use super::told::{answers, output, permission, tool, why};
use crate::delivery::UNSURE;
use crate::line::Heard;
use crate::link::{Failed, USED_UP};
use crate::{Agent, Command, What as Happened, cut_off};
use agentmind::background::{State, Task};
use agentmind::live::{Answer, Did, Permission, now};
use agentmind::models::is_id;
use agentmind::steps::Kind;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// What still comes this soon after a turn belongs to it.
const AFTERMATH: Duration = Duration::from_secs(1);
/// A turn that the agent began by itself has no sure end. It counts as over after so long without a word, and while a
/// tool runs after the longer time, because a server that it started never ends.
const QUIET: Duration = Duration::from_secs(12);
const AT_WORK: Duration = Duration::from_secs(10 * 60);
/// Copilot tells of a command in the background only that it began, so its program is kept so long for it.
const SERVES: Duration = Duration::from_secs(12 * 3600);

/// Tried with a stop of its turn. The protocol has nothing for one alone.
const ALL_AT_ONCE: &str = "Antigravity ends these only all together, with a stop while it works.";

#[derive(Debug, PartialEq)]
pub enum Note {
    Read(String),
    /// It did not take the one with this key after all, or nobody knows it, for this reason.
    Unread(String, String),
    /// A stop cancelled the turn that the one with this key was meant for, so it waits for the person again.
    Waits(String),
    Failed(String),
    /// No provider says over the protocol when there is credit again.
    UsedUp,
    Log(Happened, String),
    /// The used part and the size of its context window.
    Fills(i64, i64),
}

struct Asked {
    request: Value,
    what: Wants,
}

enum Wants {
    /// With the answers for yes and no when there are just these.
    Tool(Option<[String; 2]>),
    Form(Permission, Value),
}

pub struct Given {
    pub request: Value,
    pub result: Value,
}

impl Asked {
    fn cancel(self) -> Given {
        let result = match self.what {
            Wants::Tool(_) => json!({"outcome": {"outcome": "cancelled"}}),
            Wants::Form(_, params) => declined(&params),
        };
        Given { request: self.request, result }
    }

    fn answer(&self, answer: &Answer) -> Option<Value> {
        let option = match (&self.what, answer) {
            (Wants::Form(asked, params), Answer::Says(all)) => return filled(asked, params, all),
            (Wants::Tool(Some([yes, _])), Answer::Allow) => yes,
            (Wants::Tool(Some([_, no])), Answer::Deny) => no,
            // The protocol leaves it to the agent how long an "always" lasts, and none of the five says that it ends.
            _ => return None,
        };
        Some(json!({"outcome": {"outcome": "selected", "optionId": option}}))
    }
}

pub struct Prompt {
    /// Its key and its words, until the agent starts on it.
    pub waits: Option<(String, String)>,
    pub steers: bool,
    /// Whoever gave it waits for its first sign, and hears then that it was refused.
    pub watched: bool,
}

struct Piece {
    id: String,
    thought: bool,
    text: String,
    /// Where its last part begins.
    last: usize,
}

pub struct Now {
    provider: &'static Provider,
    pub id: String,
    pub images: bool,
    pub copies: bool,
    pub steers: Steers,
    pub replays: bool,
    /// The person turned the checks off.
    pub free: bool,
    options: Vec<Value>,
    older: Value,
    pub commands: Vec<Command>,
    /// Kiro takes `/compact` as a request of its own, and answers the words as chat.
    pub compacts: bool,
    pub turn: Option<String>,
    turns: u64,
    /// The agent began the turn by itself, for example because a command in the background ended.
    pub own: bool,
    pub sign: Instant,
    pub stops: bool,
    /// AgentMind itself ends the program.
    pub closes: bool,
    /// AgentMind's own folder, where it stands that a turn runs. None for a session that is only there to be asked.
    pub data: Option<PathBuf>,
    pub prompts: HashMap<u64, Prompt>,
    pub failed: Option<(u64, Failed)>,
    /// The follow-ups that Kiro or Grok Build has for the running turn, by its own ids. None: it read one that nobody
    /// named yet.
    steered: HashMap<String, Option<String>>,
    /// What waits for the person, by our ids.
    asks: HashMap<String, Asked>,
    tools: HashMap<String, Value>,
    /// The commands that went on in the background, by their ids.
    pub behind: BTreeMap<String, Task>,
    /// When one began of which nobody hears the end.
    began_behind: Option<Instant>,
    /// The line under the turn says that the model does not answer.
    retries: bool,
    piece: Option<Piece>,
    pieces: u64,
    pub heard: Heard,
    pub notes: Vec<Note>,
    pub last: Instant,
    pub gone: bool,
    /// Only for Cursor.
    pub log: Option<Log>,
}

impl Now {
    pub fn new(provider: &'static Provider, free: bool) -> Self {
        Self {
            provider,
            id: String::new(),
            images: false,
            copies: false,
            steers: Steers::No,
            replays: false,
            free,
            options: Vec::new(),
            older: json!({}),
            commands: Vec::new(),
            compacts: false,
            turn: None,
            turns: 0,
            own: false,
            sign: Instant::now(),
            stops: false,
            closes: false,
            data: None,
            prompts: HashMap::new(),
            failed: None,
            steered: HashMap::new(),
            asks: HashMap::new(),
            tools: HashMap::new(),
            behind: BTreeMap::new(),
            began_behind: None,
            retries: false,
            piece: None,
            pieces: 0,
            heard: Heard::default(),
            notes: vec![Note::Log(Happened::ProgramStarted, String::new())],
            last: Instant::now(),
            gone: false,
            log: None,
        }
    }

    pub fn waits(&self, number: u64) -> bool {
        self.prompts.get(&number).is_some_and(|prompt| prompt.waits.is_some())
    }

    /// None: nothing waits for the person. True: a question that needs words.
    pub fn asks(&self) -> Option<bool> {
        (!self.asks.is_empty()).then(|| self.asks.values().all(|asked| !matches!(asked.what, Wants::Tool(Some(_)))))
    }

    pub fn begin(&mut self) {
        if let Some(data) = &self.data {
            cut_off::runs(data, self.provider.agent, &self.id, false);
        }
        self.turns();
    }

    /// The agent works without a prompt of anybody. False when this is only the rest of a turn.
    pub fn wakes(&mut self) -> bool {
        if self.last.elapsed() > AFTERMATH {
            self.begins_own();
        }
        self.turn.is_some()
    }

    fn begins_own(&mut self) {
        if self.turn.is_none() && !self.replays && !self.id.is_empty() {
            self.turns();
            self.own = true;
        }
    }

    fn works(&self) -> bool {
        self.tools.values().any(|call| call["over"] != true)
    }

    /// Ends a turn of its own that has gone quiet. A question to the person keeps it.
    pub fn quiets(&mut self) {
        if self.own && self.asks.is_empty() && self.sign.elapsed() > if self.works() { AT_WORK } else { QUIET } {
            self.end();
        }
    }

    /// True when it waited longer than that for its server. A tool and the person may take their time.
    pub fn gives_up(&mut self, limit: Duration) -> bool {
        let silent =
            self.turn.is_some() && !self.own && !self.works() && self.asks.is_empty() && self.sign.elapsed() > limit;
        if silent {
            let why = format!("{} sent nothing for 10 minutes.", self.provider.name);
            let unread: Vec<_> = self.prompts.values_mut().filter_map(|prompt| prompt.waits.take()).collect();
            self.notes.extend(unread.is_empty().then(|| Note::Failed(why.clone())));
            self.notes.extend(unread.into_iter().map(|(key, _)| Note::Unread(key, why.clone())));
            self.stops = true;
            self.settled();
        }
        silent
    }

    fn turns(&mut self) {
        self.turns += 1;
        (self.failed, self.stops, self.retries, self.sign) = (None, false, false, Instant::now());
        let name = format!("acp-{}", self.turns);
        self.turn = Some(name.clone());
        self.heard.clear();
        self.tell(Did::Began);
        self.tell(Did::Turn(name));
    }

    fn tell(&mut self, did: Did) {
        if self.turn.is_some() {
            self.heard.tell(did, now());
        }
    }

    /// The turn that runs needs nobody any more who lets it go on after the next start.
    pub fn settled(&self) {
        if let Some(data) = &self.data {
            cut_off::over(data, self.provider.agent, &self.id);
        }
    }

    fn starts(&mut self, number: u64) {
        if let Some((key, words)) = self.prompts.get_mut(&number).and_then(|prompt| prompt.waits.take()) {
            if let Some(log) = &self.log {
                log.person(&words);
            }
            self.notes.push(Note::Read(key));
        }
    }

    pub fn update(&mut self, update: &Value) {
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        self.sign = Instant::now();
        if matches!(kind, "agent_message_chunk" | "agent_thought_chunk" | "tool_call") {
            self.wakes();
            if std::mem::take(&mut self.retries) {
                self.tell(Did::Word(String::new()));
            }
        }
        match kind {
            "available_commands_update" => {
                let command = |one: &Value| {
                    Some(Command {
                        name: one["name"].as_str()?.trim_start_matches('/').into(),
                        about: one["description"].as_str().unwrap_or_default().into(),
                    })
                };
                self.commands = update["availableCommands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(command)
                    .filter(|command| !frees(&command.name))
                    .collect();
                if self.compacts && !self.commands.iter().any(|command| command.name == COMPACT) {
                    self.commands.push(Command { name: COMPACT.into(), about: "Summarize the conversation".into() });
                }
            }
            "config_option_update" => self.named(update),
            "current_mode_update" => {
                if self.older["modes"].is_object() {
                    self.older["modes"]["currentModeId"] = update["currentModeId"].clone();
                }
                if let Some(option) = self.options.iter_mut().find(|option| option["category"] == "mode") {
                    option["currentValue"] = update["currentModeId"].clone();
                }
            }
            _ if self.replays => {}
            "usage_update" => {
                self.notes.extend(
                    update["used"].as_i64().zip(update["size"].as_i64()).map(|(used, size)| Note::Fills(used, size)),
                );
            }
            "session_info_update" => {
                if let (Some(log), Some(_)) = (&self.log, update["title"].as_str()) {
                    log.note(json!({"title": update["title"]}));
                }
                let about = &update["_meta"]["kiro"];
                if about["kind"] == "steering_injected" {
                    self.injected(about["messageId"].as_str().unwrap_or_default());
                }
            }
            "user_message_chunk"
            | "agent_message_chunk"
            | "agent_thought_chunk"
            | "tool_call"
            | "tool_call_update"
            | "plan" => {
                let new: Vec<u64> =
                    self.prompts.iter().filter(|(_, prompt)| !prompt.steers).map(|(number, _)| *number).collect();
                new.into_iter().for_each(|number| self.starts(number));
                match kind {
                    "agent_message_chunk" => self.piece(false, update),
                    "agent_thought_chunk" => self.piece(true, update),
                    "tool_call" | "tool_call_update" => self.uses(update),
                    "plan" => {
                        let present = update["entries"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|entry| entry["status"] == "in_progress");
                        self.tell(Did::Word(
                            present.and_then(|entry| entry["content"].as_str()).unwrap_or_default().into(),
                        ));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub fn grok(&mut self, method: &str, params: &Value) -> Vec<Given> {
        let text = |value: &Value| value.as_str().filter(|text| !text.is_empty()).map(String::from);
        let update = &params["update"];
        match update["sessionUpdate"].as_str() {
            // Too late for the turn that ran, it becomes one of its own, so the agent has it either way.
            None if method == "_x.ai/session/steer_settled" => {
                self.injected(params["interjectionId"].as_str().unwrap_or_default());
            }
            None if method == "_x.ai/queue/changed" && params["runningPromptId"].is_string() => self.begins_own(),
            Some("task_backgrounded") => {
                let [about, command] = ["description", "command"].map(|key| update[key].as_str().unwrap_or_default());
                self.behind.extend(text(&update["task_id"]).map(|id| {
                    let task = Task::new(&id, about, command, now());
                    (id, task)
                }));
            }
            Some("task_completed") => {
                let ended = &update["task_snapshot"];
                if let Some(task) = self.behind.get_mut(ended["task_id"].as_str().unwrap_or_default()) {
                    task.over(now(), ended["exit_code"].as_i64());
                }
            }
            Some("retry_state") if update["type"] == "retrying" => {
                (self.retries, self.sign) = (true, Instant::now());
                let (attempt, most) = (&update["attempt"], &update["max_retries"]);
                self.tell(Did::Word(format!("No answer from {}, try {attempt} of {most}", self.provider.name)));
            }
            Some("turn_completed") if self.own => return self.end(),
            _ => {}
        }
        Vec::new()
    }

    pub fn serves(&self) -> bool {
        self.behind.values().any(|task| task.state == State::Runs)
            || self.began_behind.is_some_and(|at| at.elapsed() < SERVES)
    }

    /// The agent has read the follow-up with this id. That can come before it names the id.
    fn injected(&mut self, id: &str) {
        match self.steered.remove(id) {
            Some(key) => self.notes.extend(key.map(Note::Read)),
            None => drop(self.steered.insert(id.into(), None)),
        }
    }

    /// It may have read it already.
    pub fn steered(&mut self, id: &str, key: &str) {
        match self.steered.remove(id) {
            Some(None) => self.notes.push(Note::Read(key.into())),
            _ => drop(self.steered.insert(id.into(), Some(key.into()))),
        }
    }

    /// Without an id from the server, another kind of thing in between begins a new one.
    fn piece(&mut self, thought: bool, update: &Value) {
        let Some(text) = update["content"]["text"].as_str().filter(|text| !text.is_empty()) else { return };
        let named = update["messageId"].as_str();
        let goes_on = self
            .piece
            .as_ref()
            .is_some_and(|last| last.thought == thought && named.is_none_or(|name| last.id.ends_with(name)));
        if !goes_on {
            self.whole();
            self.pieces += 1;
            self.piece = Some(Piece {
                id: format!("piece-{}/{}", self.pieces, named.unwrap_or_default()),
                thought,
                text: String::new(),
                last: 0,
            });
        }
        let Some(piece) = &mut self.piece else { return };
        piece.last = piece.text.len();
        piece.text.push_str(text);
        let (id, text) = (piece.id.clone(), text.to_string());
        self.tell(if thought {
            Did::Thinks { id, text, more: goes_on }
        } else {
            Did::Says { id, text, more: goes_on }
        });
    }

    fn whole(&mut self) {
        let Some(Piece { id, thought, text, .. }) = self.piece.take() else { return };
        if let Some(log) = self.log.as_ref().filter(|_| !thought && !text.is_empty()) {
            log.agent(&text);
        }
        self.tell(Did::Ends(id));
    }

    fn call(&mut self, news: &Value) -> (String, Value) {
        let id = tool_id(&news["toolCallId"]);
        let known = self.tools.entry(id.clone()).or_insert_with(|| json!({}));
        for (name, value) in news.as_object().into_iter().flatten().filter(|(_, value)| !value.is_null()) {
            known[name] = value.clone();
        }
        (id, known.clone())
    }

    fn uses(&mut self, news: &Value) {
        let (id, call) = self.call(news);
        if call["over"] == true {
            return;
        }
        self.whole();
        let (kind, about) = tool(&call);
        let shown = format!("{kind:?} {about}");
        if call["shown"] != shown {
            self.tools.entry(id.clone()).and_modify(|call| call["shown"] = shown.into());
            self.tell(Did::Uses { id: id.clone(), kind, about, why: why(&call) });
        }
        let failed = call["status"] == "failed";
        if failed || call["status"] == "completed" {
            if let Some(task) = self.behind.get_mut(&id).filter(|task| task.state == State::Runs) {
                task.over(now(), if failed { None } else { Some(0) });
                task.text = Some(output(&call));
            }
            if !failed && self.provider.agent == Agent::Copilot && call["rawInput"]["mode"] == "async" {
                self.began_behind = Some(Instant::now());
            }
            self.tools.entry(id.clone()).and_modify(|call| call["over"] = true.into());
            self.write_down(&id, &call, failed);
            self.tell(if failed { Did::Fails { id, output: output(&call) } } else { Did::Ends(id) });
        }
    }

    /// In the names that `agentmind::steps::tool` knows.
    fn write_down(&self, id: &str, call: &Value, failed: bool) {
        let Some(log) = &self.log else { return };
        let (kind, about) = tool(call);
        let (name, field) = match kind {
            Kind::Ran => ("Shell", "command"),
            Kind::Read => ("Read", "path"),
            Kind::Searched => ("Grep", "pattern"),
            Kind::Changed => ("Write", "path"),
            Kind::Asked => ("Task", "description"),
            _ => (about.as_str(), "about"),
        };
        log.tool(id, name, json!({field: about}), failed, &output(call));
    }

    /// The name of the question is random, and only a page of this session hears it.
    pub fn asked(&mut self, request: &Value, params: &Value) {
        let (_, call) = self.call(&params["toolCall"]);
        self.whole();
        let id = name();
        let what = Wants::Tool(answers(&params["options"]));
        self.asks.insert(id.clone(), Asked { request: request.clone(), what });
        self.tell(Did::Wants(permission(id, &call, &params["options"])));
    }

    /// False when nobody can answer that here.
    pub fn elicits(&mut self, request: &Value, params: &Value) -> bool {
        let Some(asked) = form(name(), params) else { return false };
        self.whole();
        let what = Wants::Form(asked.clone(), params.clone());
        self.asks.insert(asked.id.clone(), Asked { request: request.clone(), what });
        self.tell(Did::Wants(asked));
        true
    }

    /// None when the agent did not offer that, or does not wait for it.
    pub fn permitted(&mut self, id: &str, answer: &Answer) -> Option<Given> {
        let result = self.asks.get(id)?.answer(answer)?;
        let Asked { request, .. } = self.asks.remove(id)?;
        self.sign = Instant::now();
        self.tell(Did::Ends(id.into()));
        Some(Given { request, result })
    }

    pub fn withdraw(&mut self) -> Vec<Given> {
        let asks = std::mem::take(&mut self.asks);
        asks.keys().for_each(|id| self.tell(Did::Ends(id.clone())));
        asks.into_values().map(Asked::cancel).collect()
    }

    /// The words of an error are none of the agent's, so they leave its text.
    fn failure(&mut self, end: &Value) -> Option<Failed> {
        let piece = self.piece.as_mut().filter(|piece| !piece.thought)?;
        let failed = self.provider.failure(&piece.text[piece.last..], end)?;
        piece.text.truncate(piece.last);
        Some(failed)
    }

    /// The answer to a prompt is the only sure end of its turn.
    pub fn answered(&mut self, number: u64, how: Result<Value, Failed>) -> Vec<Given> {
        if !self.prompts.contains_key(&number) {
            return Vec::new(); // To a question that nobody waits for any more.
        }
        match how.and_then(|end| self.failure(&end).map_or(Ok(end), Err)) {
            // What was meant for the turn that ran was cancelled with it, so it waits again, as with Codex.
            Ok(end) if end["stopReason"] == "cancelled" && self.prompts[&number].steers => {
                let waits = self.prompts.get_mut(&number).and_then(|prompt| prompt.waits.take());
                self.notes.extend(waits.map(|(key, _)| Note::Waits(key)));
            }
            Ok(_) => self.starts(number),
            Err(failed) => {
                let used_up = matches!(failed, Failed::Refused(USED_UP, _));
                self.notes.extend(used_up.then_some(Note::UsedUp));
                match self.prompts.get(&number) {
                    Some(Prompt { waits: Some(_), watched: true, .. }) => self.failed = Some((number, failed)),
                    Some(Prompt { waits: Some((key, _)), .. }) => {
                        self.notes.push(Note::Unread(key.clone(), self.provider.why(failed, "take this")));
                    }
                    _ if self.stops || used_up => {}
                    _ => self.notes.push(Note::Failed(self.provider.why(failed, "finish this"))),
                }
            }
        }
        self.prompts.remove(&number);
        if !self.prompts.is_empty() {
            return Vec::new();
        }
        self.settled();
        self.end()
    }

    pub fn lost(&mut self, code: Option<i32>) {
        if !self.stops {
            let begun = self.own || self.prompts.values().any(|prompt| prompt.waits.is_none());
            let why = format!("{} ended in the middle of this.", self.provider.name);
            self.notes.extend(begun.then_some(Note::Failed(why)));
            let unread =
                self.prompts.values().filter(|prompt| !prompt.watched).filter_map(|prompt| prompt.waits.as_ref());
            self.notes.extend(unread.map(|(key, _)| Note::Unread(key.clone(), UNSURE.into())));
        }
        // What AgentMind ended is told after its next start.
        if !self.closes {
            self.settled();
        }
        let code = code.map_or(String::new(), |code| format!("code {code}"));
        self.notes.push(Note::Log(Happened::ProgramEnded, code));
        self.end();
        self.behind.clear();
        self.gone = true;
        self.heard.leave();
    }

    /// Returns what the requests get that nobody answers any more.
    pub fn end(&mut self) -> Vec<Given> {
        let ran = self.turn.is_some();
        self.whole();
        let open: Vec<_> = self.tools.drain().filter(|(_, call)| call["over"] != true).collect();
        open.iter().for_each(|(id, call)| self.write_down(id, call, false));
        // Only for Antigravity such a command goes on, and there a stop ends all of them.
        if self.provider.agent == Agent::Antigravity {
            if self.stops {
                for task in self.behind.values_mut().filter(|task| task.state == State::Runs) {
                    (task.state, task.ended) = (State::Stopped, Some(now()));
                }
            } else {
                let goes_on = open.iter().map(|(id, call)| (id.clone(), tool(call)));
                self.behind.extend(goes_on.filter(|(_, (kind, _))| *kind == Kind::Ran).map(|(id, (_, about))| {
                    let mut task = Task::new(&id, "", &about, now());
                    task.stays = ALL_AT_ONCE.into();
                    (id, task)
                }));
            }
        }
        let asks = self.withdraw();
        self.tell(Did::Over);
        if let Some(log) = self.log.as_ref().filter(|_| ran) {
            log.ends();
        }
        (self.turn, self.own, self.last) = (None, false, Instant::now());
        self.heard.clear();
        asks
    }

    pub fn note_model(&self) {
        if let Some(log) = &self.log {
            log.note(json!({"model": self.offers(What::Model).1.filter(|model| is_id(model))}));
        }
    }
}

fn name() -> String {
    format!("ask-{:016x}", RandomState::new().build_hasher().finish())
}

/// Cursor can put a line break into one, and the page finds a step by it in a row of JSON.
fn tool_id(id: &Value) -> String {
    id.as_str()
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' { c } else { '_' })
        .collect()
}

/// Kiro's name for it (T3 Code's recording with 2.33.1).
pub const COMPACT: &str = "compact";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::provider::provider;

    #[test]
    fn kiro_offers_compact_where_it_names_its_request() {
        let update =
            json!({"sessionUpdate": "available_commands_update", "availableCommands": [{"name": "quick-spec"}]});
        let mut now = Now::new(provider(Agent::Kiro).unwrap(), false);
        now.update(&update);
        assert_eq!(now.commands.len(), 1);
        now.compacts = true;
        now.update(&update);
        assert_eq!(now.commands.iter().map(|command| &*command.name).collect::<Vec<_>>(), ["quick-spec", COMPACT]);
    }

    #[test]
    fn grok_without_modes_does_not_offer_even_the_preset() {
        let now = Now::new(provider(Agent::Grok).unwrap(), false);
        assert!(now.modes().all.is_empty());
        assert!(crate::start_modes(Agent::Grok).is_empty());
    }

    #[test]
    fn what_the_agent_does_by_itself_is_a_turn_until_it_falls_silent() {
        let ago = |time: Duration| Instant::now().checked_sub(time).unwrap();
        let says = json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Built"}});
        let uses = json!({"sessionUpdate": "tool_call", "toolCallId": "t", "status": "in_progress"});
        let mut now = Now::new(provider(Agent::Grok).unwrap(), false);
        now.id = "a".into();
        now.update(&says);
        assert_eq!((now.turn.is_none(), now.own), (true, false), "the rest of the turn before");
        now.last = ago(AFTERMATH * 2);
        now.update(&says);
        assert_eq!((now.turn.is_some(), now.own), (true, true));
        now.update(&uses);
        now.sign = ago(QUIET * 2);
        now.quiets();
        assert!(now.turn.is_some(), "its tool still runs");
        now.asked(&json!(1), &json!({"toolCall": {"toolCallId": "t"}, "options": []}));
        now.sign = ago(AT_WORK * 2);
        now.quiets();
        assert!(now.turn.is_some(), "it waits for the person");
        now.withdraw();
        now.quiets();
        assert_eq!((now.turn.is_none(), now.own), (true, false));
    }

    #[test]
    fn a_mode_that_stands_alone_says_why() {
        let mut now = Now::new(provider(Agent::Cursor).unwrap(), false);
        now.named(&json!({"modes": {"currentModeId": "debug", "availableModes": []}}));
        let modes = now.modes();
        assert_eq!(modes.now.as_ref().map(|mode| mode.name.as_str()), Some("debug"));
        assert_eq!((modes.all, modes.note.as_str()), (Vec::from_iter(modes.now), "Cursor offers no other modes here."));
    }

    #[test]
    fn a_model_without_a_category_is_found_only_when_nothing_else_can_be_meant() {
        let all = json!([{"value": "small", "name": "Small"}, {"value": "big", "name": "Big"}]);
        let option = |id: &str, more: Value| {
            let mut option =
                json!({"id": id, "name": "Model", "type": "select", "currentValue": "small", "options": all});
            option.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            option
        };
        let asked = |opened: Value| {
            let mut now = Now::new(provider(Agent::Cursor).unwrap(), false);
            now.named(&opened);
            now.change(What::Model, "big").ok().flatten().map(|(method, asked)| (method, asked["configId"].clone()))
        };
        let none = || json!({});
        let sets = |id: &str| Some(("session/set_config_option", json!(id)));
        assert_eq!(asked(json!({"configOptions": [option("speed", none()), option("model", none())]})), sets("model"));
        let named = option("llm", json!({"category": "model"}));
        assert_eq!(asked(json!({"configOptions": [option("model", none()), named]})), sets("llm"), "that one says it");
        for other in [option("model", json!({"category": "_theirs"})), option("helper_model", none())] {
            assert_eq!(asked(json!({"configOptions": [other]})), None, "it can be another setting");
        }
        let older = json!({"currentModelId": "small", "availableModels": [{"modelId": "big", "name": "Big"}]});
        let both = asked(json!({"configOptions": [option("model", none())], "models": older}));
        assert_eq!(both.map(|(method, _)| method), Some("session/set_model"), "the older form says it for sure");
    }

    #[test]
    fn only_a_mode_without_checks_that_the_person_chose_is_kept() {
        let changes = |free| {
            let mut now = Now::new(provider(Agent::Antigravity).unwrap(), free);
            let all = json!([{"id": "default", "name": "Default"}, {"id": "always-proceed", "name": "Always proceed"}]);
            now.named(&json!({"modes": {"currentModeId": "always-proceed", "availableModes": all}}));
            now.safer().unwrap().len()
        };
        assert_eq!([changes(true), changes(false)], [0, 1]);
    }

    #[test]
    fn a_tool_that_needs_a_yes_before_its_call_is_told_is_a_step_too() {
        let mut now = Now::new(provider(Agent::Grok).unwrap(), false);
        now.begin();
        let call = json!({"toolCallId": "t", "kind": "execute", "rawInput": {"command": "ls"}});
        now.asked(&json!(1), &json!({"toolCall": call, "options": []}));
        for status in ["in_progress", "completed"] {
            let mut update = call.clone();
            (update["sessionUpdate"], update["status"]) = ("tool_call_update".into(), status.into());
            now.update(&update);
        }
        let steps = now.heard.so_far.iter().filter(|(did, _)| matches!(did, Did::Uses { about, .. } if about == "ls"));
        assert_eq!(steps.count(), 1);
    }

    #[test]
    fn a_command_in_the_background_keeps_the_program() {
        // As Grok Build 2.0.25 told it.
        let mut now = Now::new(provider(Agent::Grok).unwrap(), false);
        now.id = "a".into();
        let told = |now: &mut Now, update: Value| now.grok("_x.ai/session_notification", &json!({"update": update}));
        told(
            &mut now,
            json!({"sessionUpdate": "task_backgrounded", "task_id": "t", "command": "npm run dev", "description": "Dev server"}),
        );
        assert_eq!((now.serves(), now.behind.values().next().map(|task| &*task.name)), (true, Some("Dev server")));
        told(
            &mut now,
            json!({"sessionUpdate": "task_completed", "task_snapshot": {"task_id": "t", "exit_code": 4}, "will_wake": true}),
        );
        assert!(!now.serves());
        now.last = Instant::now().checked_sub(AFTERMATH * 2).unwrap();
        now.wakes();
        told(&mut now, json!({"sessionUpdate": "turn_completed", "prompt_id": "task-completed-t"}));
        assert!(now.turn.is_none());

        now.begin();
        told(&mut now, json!({"sessionUpdate": "retry_state", "type": "retrying", "attempt": 2, "max_retries": 3}));
        now.update(&json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Back"}}));
        let words = now
            .heard
            .so_far
            .iter()
            .filter_map(|(did, _)| if let Did::Word(word) = did { Some(word.as_str()) } else { None });
        assert_eq!(words.collect::<Vec<_>>(), ["No answer from Grok Build, try 2 of 3", ""]);

        // The tool of a daemon has no end when the turn of Antigravity ends, and a stop ends it.
        let uses = |status: &str| json!({"sessionUpdate": "tool_call_update", "toolCallId": "t", "kind": "execute", "status": status, "rawInput": {"CommandLine": "npm run dev"}});
        for stops in [false, true] {
            let mut now = Now::new(provider(Agent::Antigravity).unwrap(), false);
            now.begin();
            now.update(&uses("in_progress"));
            now.stops = stops;
            now.end();
            let runs = |now: &Now| now.behind.values().map(|task| (task.name.clone(), task.state)).collect::<Vec<_>>();
            assert_eq!(runs(&now), if stops { vec![] } else { vec![("npm run dev".into(), State::Runs)] });
            now.update(&uses("completed"));
            assert!(!now.serves() && runs(&now).iter().all(|(_, state)| *state == State::Done));
        }
        let mut now = Now::new(provider(Agent::Copilot).unwrap(), false);
        now.begin();
        now.update(&json!({"sessionUpdate": "tool_call", "toolCallId": "t", "kind": "execute", "status": "completed", "rawInput": {"command": "npm run dev", "mode": "async"}}));
        now.end();
        assert!(now.serves() && now.behind.is_empty(), "nobody knows when it ends, so nothing is said about it");
    }

    /// Antigravity answers it with "cancelled" and writes nothing down, so nobody read it.
    #[test]
    fn a_prompt_for_the_running_turn_that_a_stop_cancelled_waits_for_the_person_again() {
        let mut now = Now::new(provider(Agent::Antigravity).unwrap(), false);
        now.begin();
        now.prompts.insert(1, Prompt { waits: Some(("k".into(), "go on".into())), steers: true, watched: false });
        now.stops = true;
        assert!(now.answered(1, Ok(json!({"stopReason": "cancelled"}))).is_empty());
        assert_eq!(now.notes.last(), Some(&Note::Waits("k".into())));
    }
}
