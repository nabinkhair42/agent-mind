use super::{Drafts, SHOWS};
use crate::app::{Mode, Model, Modes, Pick, Reply, is_surely};
use crate::graph::Session;
use crate::task::Picked;
use crate::words::{Notice, Step};
use serde::{Deserialize, Serialize};

/// It holds for each text until the session's own record shows it.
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
    /// What the session works with already needs no choice, unless something before it changes that.
    pub fn choose(&mut self, session: &Session, picked: Picked) {
        let same = surely(&picked, session) && picked.effort == session.effort;
        if same && self.sent.get(&session.id).is_none_or(Vec::is_empty) {
            self.drop_model(&session.id);
        } else {
            self.picks.extend(model(&picked).map(|pick| (session.id.clone(), pick, true)));
            self.chosen.insert(session.id.clone(), Chosen { picked, left: None });
        }
    }

    /// The model that the next text of a session goes with, while the record does not show it.
    pub fn chosen(&self, key: &str) -> Option<Picked> {
        self.chosen.get(key).map(|chosen| chosen.picked.clone()).filter(|picked| picked.model.is_some())
    }

    /// Why the next text cannot go with what is chosen. None for the models or the modes is not known yet: then the agent is
    /// asked when the text is there.
    pub fn unusable(&self, key: &str, models: Option<&Reply<Vec<Model>>>, modes: Option<&Modes>) -> Option<Notice> {
        // Once a text is on its way with it, the others follow that one.
        let model = self.chosen.get(key).filter(|chosen| chosen.left.is_none());
        let mode = self.modes.get(key).filter(|chosen| chosen.left.is_none());
        model.and_then(|chosen| chosen.picked.unusable(models?)).or_else(|| {
            // By its id: another device can say it in other words.
            let (mode, modes) = (&mode?.mode, modes?);
            let short = format!("{} is not offered now", mode.name);
            let whole = format!("{short}. {}", modes.note);
            let gone = modes.all.iter().all(|one| one.id != mode.id);
            gone.then(|| Notice { whole: whole.trim().into(), short, step: Some(Step::OwnMode) })
        })
    }

    /// Also the mode that the session seems to be in: only a new answer of it takes that away, see `is_in`. One choice too many
    /// changes nothing, and without one the next text could get more rights than the person sees.
    pub fn choose_mode(&mut self, key: &str, mode: Mode) {
        self.picks.push((key.into(), Pick::Mode(mode.clone()), true));
        self.modes.insert(key.into(), ChosenMode { mode, left: None });
    }

    /// The mode that the turn began with and that nobody saw in the record yet.
    pub fn turned(&self, key: &str) -> Option<&str> {
        self.turned.get(key).map(|(mode, _)| mode.as_str())
    }

    /// The mode that a text without a choice gets: that of the last one before it, as far as this window knows it better
    /// than the record.
    pub fn mode_then(&self, key: &str) -> Option<&str> {
        let waits = self.sent.get(key).into_iter().flatten().rev().find_map(|s| s.choice.mode.as_deref());
        waits.or_else(|| self.turned(key))
    }

    /// The mode that the next text of a session goes with, while the session is not in it.
    pub fn mode(&self, key: &str) -> Option<Mode> {
        self.modes.get(key).map(|chosen| chosen.mode.clone())
    }

    pub fn drop_model(&mut self, key: &str) {
        let pick = self.chosen.remove(key).and_then(|chosen| model(&chosen.picked));
        self.picks.extend(pick.map(|pick| (key.into(), pick, false)));
    }

    pub fn drop_mode(&mut self, key: &str) {
        let pick = self.modes.remove(key).map(|chosen| Pick::Mode(chosen.mode));
        self.picks.extend(pick.map(|pick| (key.into(), pick, false)));
    }

    /// On whichever device it was chosen. What a text left with stays until the record shows it. True when something
    /// changed.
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

    /// The session says `now`. Before its record shows what the turn began with, or while a text with another mode is on its way,
    /// that is from before and takes no choice away. Nor does a mode that holds only until the turn ends. With `at_once`
    /// its program says it, and not the record.
    pub fn is_in(&mut self, key: &str, modes: &Modes) {
        let Some(now) = &modes.now else { return };
        self.turned.retain(|of, (mode, _)| of != key || *mode != now.id && !modes.at_once);
        let chosen = !modes.for_turn && self.modes.get(key).is_some_and(|chosen| chosen.mode.id == now.id);
        if chosen && self.mode_then(key).is_none_or(|then| then == now.id) {
            self.drop_mode(key);
        }
    }

    pub(super) fn settle_mode(&mut self, session: &Session, failed: bool, now: i64) {
        // Nothing says it any more.
        self.turned.retain(|key, (_, at)| *key != session.id || session.works() || now - *at <= SHOWS);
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
        } else if failed && !(shows && surely(&chosen.picked, session)) {
            chosen.left = None;
        } else if shows || other || !session.works() && now - at > SHOWS {
            self.drop_model(&session.id);
        }
    }
}

fn surely(picked: &Picked, session: &Session) -> bool {
    picked.model.as_ref().is_some_and(|model| is_surely(model, session.model_id.as_deref()))
}

fn model(picked: &Picked) -> Option<Pick> {
    picked.model.clone().map(|model| Pick::Model(model, picked.effort.clone()))
}
