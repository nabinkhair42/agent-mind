//! What a session of the Agent Client Protocol offers to choose: its models, how hard they think, and its modes.

use super::Now;
use crate::Res;
use crate::acp::provider::unchecked;
use agentmind::models::{self, Model, is_id};
use agentmind::modes::{self, Mode, Modes};
use serde_json::{Value, json};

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
    pub(super) fn offers(&self, what: What) -> (Vec<(&str, &str)>, Option<&str>) {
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

    /// Copilot's own switch for its mode without checks, and Kiro's for changing files unasked, which is on in every new session.
    fn switch(&self) -> Option<&Value> {
        self.options.iter().find(|option| option["id"] == "allow_all" || option["id"] == "autopilot")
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
        let (wanted, frees) = (crate::acp::modes(agent), self.switch().is_some() || self.provider.opens_free());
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
}

/// The values of an option. A server can put them into groups.
fn values(option: &Value) -> Vec<(&str, &str)> {
    let all = option["options"].as_array().into_iter().flatten();
    let one = all.flat_map(|one| one["options"].as_array().map_or_else(|| std::slice::from_ref(one), Vec::as_slice));
    one.filter_map(|one| Some((one["value"].as_str()?, one["name"].as_str().unwrap_or_default()))).collect()
}
