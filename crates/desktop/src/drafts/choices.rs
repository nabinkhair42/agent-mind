//! The model and the mode that a person chose for a session, until the agent uses them.

use super::{Drafts, SHOWS};
use crate::app::{Mode, Model, Modes, Pick, Reply};
use crate::graph::Session;
use crate::task::Picked;
use serde::{Deserialize, Serialize};

/// The model that the person chose for a session. It holds for each text until the session's own record shows it.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Chosen {
    picked: Picked,
    /// Once a text left with it: what the record said then, and when one still waited.
    pub(super) left: Option<(Option<String>, Option<String>, i64)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct ChosenMode {
    pub(super) mode: Mode,
    /// Once a text left with it: when one still waited.
    pub(super) left: Option<i64>,
}

impl Drafts {
    /// The person chose a model. What the session works with already needs no choice, unless something before it changes that.
    pub fn choose(&mut self, session: &Session, picked: Picked) {
        let same = picked.is_in(session.model.as_deref(), session.effort.as_deref()) && picked.effort == session.effort;
        if same && self.sent.get(&session.id).is_none_or(Vec::is_empty) {
            self.drop_model(&session.id);
        } else {
            self.picks.extend(model(&picked).map(|pick| (session.id.clone(), pick, true)));
            self.chosen.insert(session.id.clone(), Chosen { picked, left: None });
        }
    }

    /// The model that the next text of a session goes with, while the record does not show it. `list` are those that can be
    /// chosen now, and None is not known yet.
    pub fn chosen(&self, key: &str, list: Option<&Reply<Vec<Model>>>) -> Option<Picked> {
        let chosen = self.chosen.get(key)?;
        // Its first text is on its way, so the others follow it.
        let picked = if chosen.left.is_some() { chosen.picked.clone() } else { chosen.picked.among(list) };
        picked.model.is_some().then_some(picked)
    }

    /// The person chose a mode. `now` is the one that the session is in.
    pub fn choose_mode(&mut self, key: &str, mode: Mode, now: Option<&Mode>) {
        if now.is_some_and(|now| now.id == mode.id) && self.sent.get(key).is_none_or(Vec::is_empty) {
            self.drop_mode(key);
        } else {
            self.picks.push((key.into(), Pick::Mode(mode.clone()), true));
            self.modes.insert(key.into(), ChosenMode { mode, left: None });
        }
    }

    /// The mode that the next text of a session goes with, while the session is not in it. None for the modes is not known yet.
    pub fn mode(&self, key: &str, modes: Option<&Modes>) -> Option<Mode> {
        let chosen = self.modes.get(key)?;
        // By its id: another device can say it in other words.
        let can =
            chosen.left.is_some() || modes.is_none_or(|modes| modes.all.iter().any(|one| one.id == chosen.mode.id));
        can.then(|| chosen.mode.clone())
    }

    fn drop_model(&mut self, key: &str) {
        let pick = self.chosen.remove(key).and_then(|chosen| model(&chosen.picked));
        self.picks.extend(pick.map(|pick| (key.into(), pick, false)));
    }

    fn drop_mode(&mut self, key: &str) {
        let pick = self.modes.remove(key).map(|chosen| Pick::Mode(chosen.mode));
        self.picks.extend(pick.map(|pick| (key.into(), pick, false)));
    }

    /// What the engine says is chosen for a session, on whichever device. What a text left with stays until the record shows
    /// it. True when something is another one now.
    pub fn follow(&mut self, key: &str, picks: Vec<Pick>) -> bool {
        let before = (self.chosen.get(key).cloned(), self.modes.get(key).cloned());
        let (mut picked, mut mode) = (None, None);
        for pick in picks {
            match pick {
                Pick::Model(model, effort) => picked = Some(Picked { model: Some(model), effort }),
                Pick::Mode(one) => mode = Some(one),
            }
        }
        match (picked, &before.0) {
            (Some(picked), Some(old)) if old.picked.choice() == picked.choice() => {}
            (Some(picked), _) => drop(self.chosen.insert(key.into(), Chosen { picked, left: None })),
            (None, Some(old)) if old.left.is_none() => drop(self.chosen.remove(key)),
            (None, _) => {}
        }
        match (mode, &before.1) {
            (Some(mode), Some(old)) if old.mode.id == mode.id => {}
            (Some(mode), _) => drop(self.modes.insert(key.into(), ChosenMode { mode, left: None })),
            (None, Some(old)) if old.left.is_none() => drop(self.modes.remove(key)),
            (None, _) => {}
        }
        before != (self.chosen.get(key).cloned(), self.modes.get(key).cloned())
    }

    /// The session says that it is in this mode now.
    pub fn is_in(&mut self, key: &str, now: Option<&Mode>) {
        if self.modes.get(key).is_some_and(|chosen| now.is_some_and(|now| now.id == chosen.mode.id)) {
            self.drop_mode(key);
        }
    }

    pub(super) fn settle_mode(&mut self, session: &Session, failed: bool, now: i64) {
        let Some(chosen) = self.modes.get_mut(&session.id) else { return };
        let list = self.sent.get(&session.id).map(Vec::as_slice).unwrap_or_default();
        if list.iter().any(|s| s.choice.mode.as_ref() == Some(&chosen.mode.id)) {
            chosen.left = Some(now);
        } else if let Some(at) = chosen.left.filter(|_| list.is_empty()) {
            if failed {
                chosen.left = None;
            } else if !session.works() && now - at > SHOWS {
                self.drop_mode(&session.id);
            }
        }
    }

    /// Takes a choice away once the record shows it, or something else after all that was sent with it.
    pub(super) fn settle(&mut self, session: &Session, failed: bool, now: i64) {
        let Some(chosen) = self.chosen.get_mut(&session.id) else { return };
        let list = self.sent.get(&session.id).map(Vec::as_slice).unwrap_or_default();
        let record = (session.model.clone(), session.effort.clone());
        let own = chosen.picked.choice();
        if list.iter().any(|s| (&s.choice.model, &s.choice.effort) == (&own.model, &own.effort)) {
            let (model, effort) = chosen.left.take().map_or(record, |(model, effort, _)| (model, effort));
            chosen.left = Some((model, effort, now));
            return;
        }
        let Some((model, effort, at)) = &chosen.left else { return };
        let shows = chosen.picked.is_in(session.model.as_deref(), session.effort.as_deref());
        let other = (model, effort) != (&record.0, &record.1);
        if !list.is_empty() {
        } else if failed && !shows {
            chosen.left = None;
        } else if shows || other || !session.works() && now - at > SHOWS {
            self.drop_model(&session.id);
        }
    }
}

fn model(picked: &Picked) -> Option<Pick> {
    picked.model.clone().map(|model| Pick::Model(model, picked.effort.clone()))
}
