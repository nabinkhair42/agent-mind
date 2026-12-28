//! What a person chose for the next message is the same on all of their devices. The device with the session holds it.
//! The others tell it, and hear from it what is chosen (ADR 0031).

use crate::graph::{Agent, Session};
use agentmind::models::{Choice, Pick, is_id, is_used};
use agentmind::modes::{Modes, known};
use agentmind::store::{Store, held};
use agentmind_messaging as messaging;
use agentmind_sync::{self as sync, Error, Near};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;

/// Another device never gets this row.
const KEY: &str = "choices";
/// For so long after a message left with a choice, the session's record may still say nothing about it. In milliseconds.
const SHOWS: i64 = 120_000;

/// For a session of this computer, by the agent's own id.
#[derive(Clone, Serialize, Deserialize)]
struct Here {
    session: String,
    pick: Pick,
    /// In milliseconds since 1970, by the clock of this computer.
    at: i64,
    /// Since when a message is on its way with it.
    left: Option<i64>,
    /// The device on which it was chosen. None for this one.
    from: Option<String>,
}

/// For a session of another device: what this one still has to tell it.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct There {
    pub computer: String,
    pub session: String,
    pub pick: Pick,
    /// False takes it back.
    pub on: bool,
    at: i64,
    /// What the other device answered. What it tells with a lower number is from before.
    told: Option<i64>,
}

impl There {
    /// How long ago it was chosen: the clocks of two devices differ.
    pub fn ago(&self) -> u64 {
        now().saturating_sub(self.at).max(0) as u64
    }

    fn open(&self, near: &Near) -> bool {
        near.live.choices.as_ref().is_none_or(|choices| self.told.is_none_or(|told| choices.at < told))
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct All {
    /// Grows with each change of `here`.
    at: i64,
    here: Vec<Here>,
    there: Vec<There>,
    #[serde(skip)]
    loaded: bool,
    #[serde(skip)]
    unsaved: bool,
}

impl All {
    fn changed(&mut self) {
        self.at = now().max(self.at + 1);
        self.unsaved = true;
    }
}

#[derive(Default)]
pub(crate) struct Choices {
    all: Mutex<All>,
    pub news: Notify,
}

impl Choices {
    pub fn load(&self, store: &Store) {
        let mut all = held(&self.all);
        if all.loaded {
            return;
        }
        let kept = store.meta(KEY).ok().flatten().and_then(|kept| serde_json::from_str::<All>(&kept).ok());
        let kept = kept.unwrap_or_default();
        all.here.extend(kept.here);
        all.there.extend(kept.there);
        // Also when the row was lost, a number is never one from before.
        (all.at, all.loaded) = (now().max(kept.at + 1), true);
    }

    /// Returns whether there was something new.
    pub fn save(&self, store: &Store) -> bool {
        let kept = {
            let mut all = held(&self.all);
            if !std::mem::take(&mut all.unsaved) {
                return false;
            }
            // The one without checks ends with this program (ADR 0016).
            let safe = |pick: &Pick| !matches!(pick, Pick::Mode(mode) if mode.is_unchecked());
            serde_json::to_string(&All {
                at: all.at,
                here: all.here.iter().filter(|one| safe(&one.pick)).cloned().collect(),
                there: all.there.iter().filter(|one| safe(&one.pick)).cloned().collect(),
                ..All::default()
            })
        };
        if let Err(e) =
            kept.map_err(|e| e.to_string()).and_then(|kept| store.set_meta(KEY, &kept).map_err(|e| e.to_string()))
        {
            eprintln!("agentmind: what was chosen for the next messages was not saved: {e}");
            held(&self.all).unsaved = true;
        }
        true
    }

    /// `on` false takes it back while it still stands. The newest choice wins.
    pub fn choose(&self, session: &str, pick: Pick, on: bool, ago: u64, from: Option<&str>) -> i64 {
        let mut all = held(&self.all);
        let at = now().saturating_sub_unsigned(ago);
        let old = all.here.iter().position(|one| one.session == session && one.pick.is_like(&pick));
        let counts = match old.map(|ix| &all.here[ix]) {
            Some(old) if on => old.at <= at,
            Some(old) => old.pick.is(&pick),
            None => on,
        };
        if counts {
            old.map(|ix| all.here.remove(ix));
            if on {
                all.here.push(Here { session: session.into(), pick, at, left: None, from: from.map(String::from) });
            }
            all.changed();
        }
        let at = all.at;
        drop(all);
        self.news.notify_one();
        at
    }

    /// A session that AgentMind runs takes a mode while it works, and then nothing waits for the next message. For the others
    /// it stays chosen. In the background, because the agent can take long.
    pub fn at_once(self: &Arc<Self>, session: &str, pick: Pick, on: bool) {
        if on {
            let (choices, session) = (self.clone(), session.to_string());
            std::thread::spawn(move || {
                choices.turn(&session, pick, |mode| messaging::turn_to(Agent::Claude, &session, mode));
            });
        }
    }

    fn turn(&self, session: &str, pick: Pick, turn_to: impl FnOnce(&str) -> messaging::Res<bool>) {
        let Pick::Mode(mode) = &pick else { return };
        // One that another device chose before what is chosen here can come after it.
        if !held(&self.all).here.iter().any(|one| one.session == session && one.pick.is(&pick)) {
            return;
        }
        match turn_to(&mode.id) {
            Ok(true) => drop(self.choose(session, pick, false, 0, None)),
            Ok(false) => {}
            Err(e) => eprintln!("agentmind: the mode comes with the next message: {e}"),
        }
    }

    pub fn choose_there(&self, computer: &str, session: &str, pick: Pick, on: bool) {
        let mut all = held(&self.all);
        all.there.retain(|one| one.computer != computer || one.session != session || !one.pick.is_like(&pick));
        all.there.push(There { computer: computer.into(), session: session.into(), pick, on, at: now(), told: None });
        all.unsaved = true;
        drop(all);
        self.news.notify_one();
    }

    /// `mine` says which devices still are the person's.
    pub fn of_here(&self, mine: impl Fn(&str) -> bool) -> sync::Choices {
        let all = held(&self.all);
        let ours = all.here.iter().filter(|one| one.from.as_deref().is_none_or(&mine));
        sync::Choices { at: all.at, all: ours.map(|one| (one.session.clone(), one.pick.clone())).collect() }
    }

    /// By the agent's own id. None until it was read.
    pub fn here(&self, session: &str, mine: impl Fn(&str) -> bool) -> Option<Vec<Pick>> {
        let loaded = held(&self.all).loaded;
        loaded.then(|| of(self.of_here(mine), session).collect())
    }

    /// None when that device does not say it: it is offline, has an older AgentMind, or does not call this one its own.
    pub fn there(&self, near: &Near, session: &str) -> Option<Vec<Pick>> {
        let choices = near.live.choices.clone().filter(|_| near.mine)?;
        let mut picks: Vec<Pick> = of(choices, session).filter_map(|pick| tidy(pick, None)).collect();
        let all = held(&self.all);
        let own = all.there.iter().filter(|one| one.computer == near.peer.id && one.session == session);
        for one in own.filter(|one| one.open(near)) {
            picks.retain(|pick| if one.on { !pick.is_like(&one.pick) } else { !pick.is(&one.pick) });
            picks.extend(one.on.then(|| one.pick.clone()));
        }
        Some(picks)
    }

    /// Forgets what the other devices have, and what they cannot take.
    pub fn to_tell(&self, near: &[Near]) -> Vec<There> {
        let mut all = held(&self.all);
        let before = all.there.len();
        let find = |one: &There| near.iter().find(|near| near.peer.id == one.computer);
        all.there.retain(|one| {
            find(one).map_or(near.is_empty(), |near| {
                near.mine && (!near.link.online() || near.live.choices.is_some() && one.open(near))
            })
        });
        all.unsaved |= all.there.len() != before;
        let there = |one: &&There| one.told.is_none() && find(one).is_some_and(|near| near.link.online());
        all.there.iter().filter(there).cloned().collect()
    }

    /// One that was not reached is told again.
    pub fn told(&self, one: &There, said: sync::Res<i64>) {
        let mut all = held(&self.all);
        // The person can have chosen something else meanwhile.
        let same = |other: &There| {
            other.at == one.at
                && other.computer == one.computer
                && other.session == one.session
                && other.pick == one.pick
        };
        match said {
            Ok(at) => all.there.iter_mut().filter(|other| same(other)).for_each(|other| other.told = Some(at)),
            Err(Error::Told(_)) => all.there.retain(|other| !same(other)),
            Err(_) => return,
        }
        all.unsaved = true;
    }

    pub fn leaves(&self, session: &str, choice: &Choice) {
        let now = now();
        let mut all = held(&self.all);
        let ones = all.here.iter_mut().filter(|one| one.session == session && one.pick.is_in(choice));
        let left = ones.map(|one| one.left = Some(now)).count();
        all.unsaved |= left > 0;
    }

    /// Nothing went out with it, so it waits for another message.
    pub fn stays(&self, session: &str) {
        let mut all = held(&self.all);
        all.here.iter_mut().filter(|one| one.session == session).for_each(|one| one.left = None);
        all.unsaved = true;
    }

    /// Takes a choice away once the session's record shows it, or nothing after all that was sent with it.
    pub fn settle(&self, sessions: &[Session]) {
        let mut all = held(&self.all);
        let before = all.here.len();
        all.here.retain_mut(|one| {
            let id = format!("session:{}", one.session);
            let (Some(left), Some(session)) = (one.left, sessions.iter().find(|session| session.id == id)) else {
                return true;
            };
            let shows = matches!(&one.pick, Pick::Model(model, effort)
                if is_used(model, effort.as_deref(), session.model.as_deref(), session.effort.as_deref()));
            if session.failed.is_some() && !shows {
                one.left = None;
                return true;
            }
            !shows && (session.works() || session.queued > 0 || now() - left < SHOWS)
        });
        if all.here.len() != before {
            all.changed();
            self.news.notify_one();
        }
    }

    pub fn forget(&self, sessions: &[String]) {
        let mut all = held(&self.all);
        all.here.retain(|one| !sessions.contains(&one.session));
        all.changed();
    }
}

fn of(choices: sync::Choices, session: &str) -> impl Iterator<Item = Pick> {
    choices.all.into_iter().filter(move |(id, _)| id == session).map(|(_, pick)| pick)
}

/// What another device chose, with names that cannot pass for more. `agent` is that of the session: a mode that it has is
/// called what it is called here, so that none can pass for a harmless one.
pub(crate) fn tidy(pick: Pick, agent: Option<Agent>) -> Option<Pick> {
    match pick {
        Pick::Model(model, effort) => {
            let model = crate::app::their_models(vec![model]).pop()?;
            effort.as_deref().is_none_or(is_id).then_some(Pick::Model(model, effort))
        }
        Pick::Mode(mode) => {
            let mode = crate::app::their_modes(Modes { all: vec![mode], ..Modes::default() }).all.pop()?;
            Some(Pick::Mode(agent.and_then(|agent| known(agent, &mode.id)).unwrap_or(mode)))
        }
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_taken_back_stays_so_after_a_restart() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let choices = Choices::default();
        choices.load(&store);
        let choice = Choice::new(Some("gpt-made-up"), None);
        for session in ["a", "b"] {
            let model = agentmind::models::Model { id: "gpt-made-up".into(), ..Default::default() };
            choices.choose(session, Pick::Model(model, None), true, 0, None);
            choices.leaves(session, &choice);
        }
        assert!(choices.save(&store));
        choices.stays("a");
        assert!(choices.save(&store));
        choices.forget(&["b".into()]);
        assert!(choices.save(&store));
        let again = Choices::default();
        again.load(&store);
        let here = &held(&again.all).here;
        assert_eq!(here.iter().map(|one| (one.session.as_str(), one.left)).collect::<Vec<_>>(), [("a", None)]);
    }

    fn mode(id: &str) -> Pick {
        Pick::Mode(agentmind::modes::Mode { id: id.into(), name: id.into(), about: String::new() })
    }

    #[test]
    fn a_mode_that_was_chosen_earlier_and_comes_later_turns_no_session() {
        let choices = Choices::default();
        choices.choose("a", mode("plan"), true, 0, None);
        choices.choose("a", mode("acceptEdits"), true, 60_000, Some("ben"));
        let turned = |pick| {
            let mut turned = false;
            choices.turn("a", pick, |_| {
                turned = true;
                Ok(true)
            });
            turned
        };
        assert_eq!([turned(mode("acceptEdits")), turned(mode("plan"))], [false, true]);
        assert!(held(&choices.all).here.is_empty(), "nothing waits for the next message");
    }

    #[test]
    fn a_choice_that_could_not_be_saved_is_saved_later() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let choices = Choices::default();
        choices.choose("a", mode("plan"), true, 0, None);
        store.conn.execute_batch("ALTER TABLE meta RENAME TO away").unwrap();
        choices.save(&store);
        store.conn.execute_batch("ALTER TABLE away RENAME TO meta").unwrap();
        choices.save(&store);
        assert!(store.meta(KEY).unwrap().is_some_and(|kept| kept.contains("plan")));
    }
}
