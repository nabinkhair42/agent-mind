use super::Now;
use crate::Res;
use crate::acp::provider::unchecked;
use agentmind::models::{self, Model, is_id};
use agentmind::modes::{self, Mode, Modes};
use agentmind::secrets::clean;
use agentmind::store::clip;
use serde_json::{Value, json};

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
    pub fn named(&mut self, opened: &Value) {
        if let Some(options) = opened["configOptions"].as_array() {
            self.options = options.clone();
        }
        for name in ["modes", "models"].into_iter().filter(|name| opened[*name].is_object()) {
            self.older[name] = opened[name].clone();
        }
    }

    fn option(&self, what: What) -> Option<&Value> {
        let named = |option: &&Value| option["category"] == what.names()[0] && option["type"] != "boolean";
        // The category can be missing, and the protocol gives an id no meaning. So only this very id counts, and only for
        // the model: its values are what the person chooses from, so a wrong one shows. A mode decides what goes unasked.
        let model = |option: &&Value| {
            matches!(what, What::Model)
                && self.older["models"].is_null()
                && option["category"].is_null()
                && option["id"] == "model"
                && option["type"] == "select"
        };
        self.options.iter().find(named).or_else(|| self.options.iter().find(model))
    }

    /// Each value with its name, and the present value.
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

    fn plain<'a>(&self, what: What, value: &'a str) -> &'a str {
        if let What::Mode = what { self.provider.mode(value) } else { value }
    }

    /// Whether nobody would stop a mistake in a mode of the server, by its id or its name.
    fn risky(&self, (value, name): (&str, &str)) -> bool {
        unchecked(self.provider.mode(value)) || unchecked(name)
    }

    /// None for a mode that it is in already. A server can name a model that it does not use, so that one is always said
    /// (github.com/github/copilot-cli/issues/5363).
    pub fn change(&self, what: What, wanted: &str) -> Res<Option<Change>> {
        let (all, present) = self.offers(what);
        let found = all
            .iter()
            .find(|(value, _)| self.plain(what, value) == wanted)
            .filter(|one| !matches!(what, What::Mode) || !self.risky(**one));
        let (value, _) = found.ok_or_else(|| {
            format!("{} does not offer this {} here, so nothing was sent.", self.provider.name, what.names()[1])
        })?;
        if matches!(what, What::Mode) && present == Some(value) {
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

    /// A server can say yes and stay with what it had.
    pub fn follows(&self, what: What, wanted: &str) -> Res<()> {
        match self.offers(what).1.map(|now| self.plain(what, now)) {
            Some(now) if now != wanted => {
                Err(format!("{} did not change the {}, so nothing was sent.", self.provider.name, what.names()[1])
                    .into())
            }
            _ => Ok(()),
        }
    }

    /// Copilot's own switch for its mode without checks, and Kiro's for changing files unasked, which is on in every
    /// new session.
    fn switch(&self) -> Option<&Value> {
        self.options.iter().find(|option| option["id"] == "allow_all" || option["id"] == "autopilot")
    }

    /// What takes a session back that would do everything unasked, unless the person wants that. Nobody sits beside it
    /// to stop a mistake.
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
        let named = |mode| all.iter().find(|(id, _)| *id == mode).copied().unwrap_or((mode, ""));
        // Antigravity can name the mode that the person turned on.
        let chosen = |mode| self.free && modes::unchecked(self.provider.mode(mode));
        if present.is_some_and(|mode| self.risky(named(mode)) && !chosen(mode)) {
            let asks = all
                .iter()
                .filter(|one| !self.risky(**one))
                .map(|(mode, _)| self.provider.mode(mode))
                .find(|mode| modes::known(self.provider.agent, mode).is_some());
            let asks = asks.ok_or_else(|| {
                format!("{} would let this session do everything unasked, so nothing was sent.", self.provider.name)
            })?;
            changes.extend(self.change(What::Mode, asks)?);
        }
        Ok(changes)
    }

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
        let (agent, (listed, present)) = (self.provider.agent, self.offers(What::Mode));
        // Grok Build 1 names no modes. Even its opening preset cannot be applied to a finished session.
        if agent == crate::Agent::Grok && listed.is_empty() {
            return Modes::default();
        }
        // One that the person made, or that is new, has only the name that the server gives it.
        let mode = |(value, name): (&str, &str)| {
            let id = self.provider.mode(value);
            let name = clip(&clean(if name.trim().is_empty() { id } else { name.trim() }), 40);
            modes::known(agent, id).unwrap_or_else(|| Mode { id: id.into(), name, about: String::new() })
        };
        let now = present.map(|value| mode(*listed.iter().find(|(id, _)| *id == value).unwrap_or(&(value, ""))));
        let named: Vec<Mode> = listed.into_iter().filter(|one| !self.risky(*one)).map(mode).collect();
        let (wanted, frees) = (crate::acp::modes(agent), self.switch().is_some() || self.provider.opens_free());
        let there = |mode: &Mode| if mode.is_unchecked() { frees } else { named.contains(mode) };
        let (mut all, missing): (Vec<_>, Vec<_>) = wanted.into_iter().partition(there);
        let free = all.pop_if(|mode| mode.is_unchecked());
        let others = named.into_iter().filter(|mode| is_id(&mode.id) && modes::known(agent, &mode.id).is_none());
        all.extend(others.chain(free));
        let now = all.last().filter(|mode| self.free && mode.is_unchecked()).cloned().or(now);
        // A mode that stands there alone still opens the menu, which says why.
        if all.is_empty() {
            all.extend(now.clone());
        }
        let note = if missing.is_empty() || all.is_empty() {
            String::new()
        } else {
            format!("{} offers no other modes here.", self.provider.name)
        };
        Modes { now, all, note, ..Modes::default() }
    }
}

/// A server can put them into groups.
fn values(option: &Value) -> Vec<(&str, &str)> {
    let all = option["options"].as_array().into_iter().flatten();
    let one = all.flat_map(|one| one["options"].as_array().map_or_else(|| std::slice::from_ref(one), Vec::as_slice));
    one.filter_map(|one| Some((one["value"].as_str()?, one["name"].as_str().unwrap_or_default()))).collect()
}
