//! What a session of the Agent Client Protocol is and does at this moment, from what its program tells.

use super::link::Failed;
use super::log::Log;
use super::provider::{Provider, Steers, frees, unchecked};
use super::told::{answers, output, permission, tool};
use crate::{Command, Res};
use agentmind::live::{Did, now};
use agentmind::models::{self, Model, is_id};
use agentmind::modes::{self, Mode, Modes};
use agentmind::steps::Kind;
use agentmind::turns::Why;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::mpsc::Sender;
use std::time::Instant;

/// What the graph of this computer has to know about a session, see `acp::settle`.
#[derive(Debug, PartialEq)]
pub enum Note {
    /// The agent started on the follow-up with this key.
    Read(String),
    Stopped(Why),
    /// So much of its context window is used, and so large it is.
    Fills(i64, i64),
}

pub struct Prompt {
    /// Its key and its words, until the agent starts on it.
    pub waits: Option<(String, String)>,
    /// It went into a turn that ran.
    pub steers: bool,
}

/// The words or the thought that the agent tells just now.
struct Piece {
    id: String,
    thought: bool,
    /// So far.
    text: String,
}

pub struct Now {
    provider: &'static Provider,
    pub id: String,
    pub images: bool,
    /// Whether its server makes copies of a session.
    pub copies: bool,
    pub steers: Steers,
    pub replays: bool,
    /// The person turned the checks off.
    pub free: bool,
    /// The options that the server names: the model, how hard it thinks, the mode and others.
    options: Vec<Value>,
    /// Older forms of the same.
    older: Value,
    pub commands: Vec<Command>,
    /// The name of the turn that runs.
    pub turn: Option<String>,
    turns: u64,
    pub prompts: HashMap<u64, Prompt>,
    /// The last prompt that failed.
    pub failed: Option<(u64, Failed)>,
    /// The follow-ups that Kiro has for the running turn, by its own ids. None: it read one that nobody named yet.
    steered: HashMap<String, Option<String>>,
    /// What waits for the person, by our ids: the request, and the answers for yes and no when there are just these.
    asks: HashMap<String, (Value, Option<[String; 2]>)>,
    tools: HashMap<String, Value>,
    piece: Option<Piece>,
    pieces: u64,
    /// The turn so far, for a page that opens now.
    pub told: Vec<(Did, i64)>,
    pub pages: Vec<Sender<(Did, i64)>>,
    pub notes: Vec<Note>,
    pub last: Instant,
    pub gone: bool,
    /// Only for Cursor.
    pub log: Option<Log>,
}

/// What can be chosen.
#[derive(Clone, Copy)]
pub enum What {
    Model,
    Effort,
    Mode,
}

impl What {
    /// The category that the protocol has for it, and our own word.
    fn names(self) -> [&'static str; 2] {
        match self {
            Self::Model => ["model", "model"],
            Self::Effort => ["thought_level", "effort"],
            Self::Mode => ["mode", "mode"],
        }
    }
}

type Change = (&'static str, Value);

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
            turn: None,
            turns: 0,
            prompts: HashMap::new(),
            failed: None,
            steered: HashMap::new(),
            asks: HashMap::new(),
            tools: HashMap::new(),
            piece: None,
            pieces: 0,
            told: Vec::new(),
            pages: Vec::new(),
            notes: Vec::new(),
            last: Instant::now(),
            gone: false,
            log: None,
        }
    }

    /// Takes in what an opened session can choose.
    pub fn named(&mut self, opened: &Value) {
        if let Some(options) = opened["configOptions"].as_array() {
            self.options = options.clone();
        }
        for name in ["modes", "models"].into_iter().filter(|name| opened[*name].is_object()) {
            self.older[name] = opened[name].clone();
        }
    }

    fn option(&self, what: What) -> Option<&Value> {
        self.options.iter().find(|option| option["category"] == what.names()[0] && option["type"] != "boolean")
    }

    /// The values to choose from, each with its name, and the present one.
    fn offers(&self, what: What) -> (Vec<(&str, &str)>, Option<&str>) {
        let of = |all: &'static str, id: &'static str| {
            let older =
                |part: &str| -> &Value { &self.older[if all == "availableModes" { "modes" } else { "models" }][part] };
            let named = older(all).as_array().into_iter().flatten();
            let present = if all == "availableModes" { "currentModeId" } else { "currentModelId" };
            (
                named.filter_map(|one| Some((one[id].as_str()?, one["name"].as_str().unwrap_or_default()))).collect(),
                older(present).as_str(),
            )
        };
        match (self.option(what), what) {
            (Some(option), _) => (values(option), option["currentValue"].as_str()),
            (None, What::Mode) => of("availableModes", "id"),
            (None, What::Model) => of("availableModels", "modelId"),
            (None, What::Effort) => Default::default(),
        }
    }

    /// Our name for a value of the server.
    fn plain<'a>(&self, what: What, value: &'a str) -> &'a str {
        if let What::Mode = what { self.provider.mode(value) } else { value }
    }

    /// The request that chooses a value. None when it is chosen already.
    pub fn change(&self, what: What, wanted: &str) -> Res<Option<Change>> {
        let (all, present) = self.offers(what);
        let found = all
            .iter()
            .find(|(value, _)| self.plain(what, value) == wanted)
            .filter(|_| !matches!(what, What::Mode) || !unchecked(wanted));
        let (value, _) = found.ok_or_else(|| {
            format!("{} does not offer this {} here, so nothing was sent.", self.provider.name, what.names()[1])
        })?;
        if present == Some(value) {
            return Ok(None);
        }
        Ok(Some(match (self.option(what), what) {
            (Some(option), _) => {
                ("session/set_config_option", json!({"sessionId": self.id, "configId": option["id"], "value": value}))
            }
            (None, What::Mode) => ("session/set_mode", json!({"sessionId": self.id, "modeId": value})),
            (None, _) => ("session/set_model", json!({"sessionId": self.id, "modelId": value})),
        }))
    }

    /// Copilot's own switch for its mode without checks.
    fn switch(&self) -> Option<&Value> {
        self.options.iter().find(|option| option["id"] == "allow_all")
    }

    /// What takes a session back that would do everything unasked, unless the person wants that. Nobody sits beside it to stop
    /// a mistake.
    pub fn safer(&self) -> Res<Vec<Change>> {
        let wanted = if self.free { "on" } else { "off" };
        if self.free && self.switch().is_none() && !self.provider.opens_free() {
            return Err(format!("{} does not offer this mode here, so nothing was sent.", self.provider.name).into());
        }
        let switch = self.switch().filter(|option| option["currentValue"] != wanted);
        let mut changes: Vec<_> = switch
            .into_iter()
            .map(|option| {
                ("session/set_config_option", json!({"sessionId": self.id, "configId": option["id"], "value": wanted}))
            })
            .collect();
        let (all, present) = self.offers(What::Mode);
        if present.is_some_and(|mode| unchecked(self.provider.mode(mode))) {
            let asks = all
                .iter()
                .map(|(mode, _)| self.provider.mode(mode))
                .find(|mode| modes::known(self.provider.agent, mode).is_some() && !unchecked(mode));
            let asks = asks.ok_or_else(|| {
                format!("{} would let this session do everything unasked, so nothing was sent.", self.provider.name)
            })?;
            changes.extend(self.change(What::Mode, asks)?);
        }
        Ok(changes)
    }

    /// Takes in what the server accepted.
    pub fn changed(&mut self, asked: &Value, done: &Value) {
        if done["configOptions"].is_array() {
            return self.named(done);
        }
        if let Some(option) = self.options.iter_mut().find(|option| option["id"] == asked["configId"]) {
            option["currentValue"] = asked["value"].clone();
        }
        for (list, present, id) in [("modes", "currentModeId", "modeId"), ("models", "currentModelId", "modelId")] {
            if asked[id].is_string() && self.older[list].is_object() {
                self.older[list][present] = asked[id].clone();
            }
        }
    }

    /// How hard a model thinks is only known for the present one.
    pub fn models(&self) -> Vec<Model> {
        let (all, present) = self.offers(What::Model);
        let (efforts, effort) = self.offers(What::Effort);
        let efforts: Vec<String> = efforts.into_iter().filter(|(id, _)| is_id(id)).map(|(id, _)| id.into()).collect();
        let model = |(id, name): (&str, &str)| {
            let now = present == Some(id);
            let name = if name.trim().is_empty() { models::name(id) } else { name.trim().into() };
            Model {
                id: id.into(),
                name,
                efforts: if now { efforts.clone() } else { Vec::new() },
                effort: effort.filter(|effort| now && is_id(effort)).map(String::from),
            }
        };
        all.into_iter().filter(|(id, _)| is_id(id)).map(model).collect()
    }

    pub fn modes(&self) -> Modes {
        let (agent, (all, present)) = (self.provider.agent, self.offers(What::Mode));
        let listed: Vec<&str> = all.iter().map(|(id, _)| self.provider.mode(id)).collect();
        let present = present.map(|value| {
            (self.provider.mode(value), all.iter().find(|(id, _)| *id == value).map_or("", |(_, name)| name))
        });
        // One that the person made has only the name that they gave it.
        let now = present.map(|(id, name)| {
            modes::known(agent, id).unwrap_or_else(|| Mode { id: id.into(), name: name.into(), about: String::new() })
        });
        let (wanted, frees) = (super::modes(agent), self.switch().is_some() || self.provider.opens_free());
        let there = |mode: &Mode| if mode.is_unchecked() { frees } else { listed.contains(&mode.id.as_str()) };
        let (all, missing): (Vec<_>, Vec<_>) = wanted.into_iter().partition(there);
        let now = all.last().filter(|mode| self.free && mode.is_unchecked()).cloned().or(now);
        let note = if missing.is_empty() || all.is_empty() {
            String::new()
        } else {
            format!("{} offers no other modes here.", self.provider.name)
        };
        Modes { now, all, note }
    }

    /// Whether the agent has not started on a prompt.
    pub fn waits(&self, number: u64) -> bool {
        self.prompts.get(&number).is_some_and(|prompt| prompt.waits.is_some())
    }

    /// Whether something waits for the person, and whether it is a question that needs words.
    pub fn asks(&self) -> Option<bool> {
        (!self.asks.is_empty()).then(|| self.asks.values().all(|(_, answers)| answers.is_none()))
    }

    pub fn begin(&mut self) {
        self.turns += 1;
        self.failed = None;
        let name = format!("acp-{}", self.turns);
        self.turn = Some(name.clone());
        self.told.clear();
        self.tell(Did::Began);
        self.tell(Did::Turn(name));
    }

    /// Only a turn is told. What an agent does by itself in between has no end that anybody would hear of.
    fn tell(&mut self, did: Did) {
        if self.turn.is_none() {
            return;
        }
        let at = now();
        self.pages.retain(|page| page.send((did.clone(), at)).is_ok());
        // A page that opens later gets the pieces of a text as one.
        match (&did, self.told.last_mut()) {
            (Did::Says { id, text, more: true }, Some((Did::Says { id: last, text: all, .. }, _))) if id == last => {
                all.push_str(text)
            }
            (Did::Thinks { id, text, more: true }, Some((Did::Thinks { id: last, text: all, .. }, _)))
                if id == last =>
            {
                all.push_str(text)
            }
            _ => self.told.push((did, at)),
        }
    }

    /// The agent has what was sent to it.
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
                    match self.steered.remove(about["messageId"].as_str().unwrap_or_default()) {
                        Some(key) => self.notes.extend(key.map(Note::Read)),
                        None => drop(self.steered.insert(about["messageId"].as_str().unwrap_or_default().into(), None)),
                    }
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

    /// Kiro has a follow-up for the running turn. It may have read it already.
    pub fn steered(&mut self, id: &str, key: &str) {
        match self.steered.remove(id) {
            Some(None) => self.notes.push(Note::Read(key.into())),
            _ => drop(self.steered.insert(id.into(), Some(key.into()))),
        }
    }

    /// A piece of the words or the thought. Without an id from the server, another kind of thing in between begins a new one.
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
            });
        }
        let Some(piece) = &mut self.piece else { return };
        piece.text.push_str(text);
        let (id, text) = (piece.id.clone(), text.to_string());
        self.tell(if thought {
            Did::Thinks { id, text, more: goes_on }
        } else {
            Did::Says { id, text, more: goes_on }
        });
    }

    /// The words or the thought are whole.
    fn whole(&mut self) {
        let Some(Piece { id, thought, text }) = self.piece.take() else { return };
        if let Some(log) = self.log.as_ref().filter(|_| !thought) {
            log.agent(&text);
        }
        self.tell(Did::Ends(id));
    }

    /// Takes in what is new about a tool call, and returns all that is known.
    fn call(&mut self, news: &Value) -> (String, Value, bool) {
        let id = tool_id(&news["toolCallId"]);
        let known = self.tools.entry(id.clone()).or_insert_with(|| json!({}));
        let before = tool(known);
        for (name, value) in news.as_object().into_iter().flatten().filter(|(_, value)| !value.is_null()) {
            known[name] = value.clone();
        }
        let new = known["shown"].is_null() || before != tool(known);
        known["shown"] = true.into();
        (id, known.clone(), new)
    }

    fn uses(&mut self, news: &Value) {
        let (id, call, new) = self.call(news);
        if call["over"] == true {
            return;
        }
        self.whole();
        let (kind, about) = tool(&call);
        if new {
            self.tell(Did::Uses { id: id.clone(), kind, about });
        }
        let failed = call["status"] == "failed";
        if failed || call["status"] == "completed" {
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

    /// The agent asks before it uses a tool. The name of the question is random, and only a page of this session hears it.
    pub fn asked(&mut self, request: &Value, params: &Value) {
        let (_, call, _) = self.call(&params["toolCall"]);
        self.whole();
        let id = format!("ask-{:016x}", RandomState::new().build_hasher().finish());
        self.asks.insert(id.clone(), (request.clone(), answers(&params["options"])));
        self.tell(Did::Wants(permission(id, &call, &params["options"])));
    }

    /// The request that a person answers, and the option they take.
    pub fn permitted(&mut self, id: &str, yes: bool) -> Option<(Value, String)> {
        let (_, answers) = self.asks.get(id)?;
        let option = answers.clone()?.into_iter().nth(if yes { 0 } else { 1 })?;
        let (request, _) = self.asks.remove(id)?;
        self.tell(Did::Ends(id.into()));
        Some((request, option))
    }

    /// All that the agent asks counts no more. Returns the requests.
    pub fn withdraw(&mut self) -> Vec<Value> {
        let asks = std::mem::take(&mut self.asks);
        asks.keys().for_each(|id| self.tell(Did::Ends(id.clone())));
        asks.into_values().map(|(request, _)| request).collect()
    }

    /// A prompt was answered, which is the only sure end of its turn. Returns the requests that nobody answers any more.
    pub fn answered(&mut self, number: u64, how: Result<Value, Failed>) -> Vec<Value> {
        if !self.prompts.contains_key(&number) {
            return Vec::new(); // To a question that nobody waits for any more.
        }
        match how {
            Ok(_) => self.starts(number),
            Err(failed) => {
                self.notes.extend((!self.waits(number)).then_some(Note::Stopped(Why::Error)));
                self.failed = Some((number, failed));
            }
        }
        self.prompts.remove(&number);
        if self.prompts.is_empty() { self.end() } else { Vec::new() }
    }

    /// The program is gone, and the turn with it.
    pub fn lost(&mut self) {
        let cut = self.prompts.values().any(|prompt| prompt.waits.is_none());
        self.notes.extend(cut.then_some(Note::Stopped(Why::Error)));
        self.end();
        self.gone = true;
        self.pages.clear();
    }

    /// The turn is over. Returns the requests that nobody answers any more.
    pub fn end(&mut self) -> Vec<Value> {
        let ran = self.turn.is_some();
        self.whole();
        let open: Vec<_> = self.tools.drain().filter(|(_, call)| call["over"] != true).collect();
        open.iter().for_each(|(id, call)| self.write_down(id, call, false));
        let asks = self.withdraw();
        self.tell(Did::Over);
        if let Some(log) = self.log.as_ref().filter(|_| ran) {
            log.ends();
        }
        (self.turn, self.last) = (None, Instant::now());
        self.told.clear();
        asks
    }

    pub fn note_model(&self) {
        if let Some(log) = &self.log {
            log.note(json!({"model": self.offers(What::Model).1.filter(|model| is_id(model))}));
        }
    }
}

/// The values of an option. A server can put them into groups.
fn values(option: &Value) -> Vec<(&str, &str)> {
    let all = option["options"].as_array().into_iter().flatten();
    let one = all.flat_map(|one| one["options"].as_array().map_or_else(|| std::slice::from_ref(one), Vec::as_slice));
    one.filter_map(|one| Some((one["value"].as_str()?, one["name"].as_str().unwrap_or_default()))).collect()
}

/// Cursor can put a line break into one, and the page finds a step by it in a row of JSON.
fn tool_id(id: &Value) -> String {
    id.as_str()
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' { c } else { '_' })
        .collect()
}
