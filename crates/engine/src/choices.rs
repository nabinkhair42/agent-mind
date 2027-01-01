//! What a person chose for the next message is the same on all of their devices. The device with the session holds it.
//! The others tell it, and hear from it what is chosen (ADR 0031).

use crate::agents::Folders;
use crate::app::Reply;
use crate::graph::{Agent, Session};
use agentmind::models::{Choice, Pick, is_id, is_surely, is_used};
use agentmind::modes::{Modes, known};
use agentmind::secrets::clean;
use agentmind::store::{Store, held};
use agentmind_messaging as messaging;
use agentmind_sync::{self as sync, Error, Near};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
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
    /// The turn that runs got this model, or one before it, and its record does not show that yet.
    #[serde(default)]
    turned: bool,
    /// The device on which it was chosen. None for this one.
    from: Option<String>,
}

/// What this device still has to tell another one.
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
    /// Held while a session is given a choice, so that the last one counts.
    turning: Mutex<()>,
    /// By session: who gives it the last choice.
    turns: Mutex<HashMap<String, JoinHandle<()>>>,
    /// By session: why its running turn did not take the mode that was chosen last.
    missed: Mutex<HashMap<String, String>>,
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
            let turned = old.is_some_and(|ix| all.here.remove(ix).turned);
            if on {
                let (session, from) = (session.into(), from.map(String::from));
                all.here.push(Here { session, pick, at, left: None, turned, from });
            }
            all.changed();
        }
        let at = all.at;
        drop(all);
        self.news.notify_one();
        at
    }

    /// Like `choose`. A turn that runs takes it too where its agent can do that. For the others it stays chosen for the
    /// next message. That is in the background, because the agent can take long.
    pub fn pick(
        self: &Arc<Self>,
        folders: &Folders,
        session: &str,
        pick: Pick,
        on: bool,
        ago: u64,
        from: Option<&str>,
    ) -> i64 {
        let turned = held(&self.all).here.iter().any(|one| one.turned && one.session == session && one.pick.is(&pick));
        let at = self.choose(session, pick.clone(), on, ago, from);
        let clicked = Instant::now().checked_sub(Duration::from_millis(ago));
        if on || turned {
            let (choices, folders, id) = (self.clone(), folders.clone(), session.to_string());
            let turns =
                std::thread::spawn(move || choices.turn(&id, &pick, on, |pick| turn_to(&folders, &id, pick, clicked)));
            held(&self.turns).insert(session.into(), turns);
        }
        at
    }

    /// As they are after what was chosen here last. Can take half a minute.
    pub fn modes(&self, folders: &Folders, session: &str) -> Reply<Modes> {
        let turns = held(&self.turns).remove(session);
        drop(turns.map(JoinHandle::join));
        let missed = held(&self.missed).get(session).cloned().unwrap_or_default();
        Ok(Modes { missed, ..crate::team::session_modes(folders, session)? })
    }

    /// Whether that device has still to hear what was chosen here.
    pub fn tells(&self, computer: &str, session: &str) -> bool {
        let all = held(&self.all);
        all.there.iter().any(|one| one.computer == computer && one.session == session && one.told.is_none())
    }

    /// `turn_to` gets None for the model that the session had before.
    fn turn(&self, session: &str, pick: &Pick, on: bool, turn_to: impl Fn(Option<&Pick>) -> messaging::Res<bool>) {
        let _one = held(&self.turning);
        let chosen = || {
            let all = held(&self.all);
            all.here.iter().find(|one| one.session == session && one.pick.is_like(pick)).map(|one| one.pick.clone())
        };
        // One that another device chose before what is chosen here can come after it.
        if chosen().as_ref().is_some_and(|now| !on || !now.is(pick)) || on && chosen().is_none() {
            return;
        }
        let mut done = turn_to(on.then_some(pick));
        if on && matches!((&done, pick), (Ok(true), Pick::Model(..))) {
            for one in held(&self.all).here.iter_mut().filter(|one| one.session == session && one.pick.is_like(pick)) {
                one.turned = true;
            }
            // It was taken back meanwhile.
            if chosen().is_none() {
                done = turn_to(None);
            }
        }
        if let Pick::Mode(_) = pick {
            let mut missed = held(&self.missed);
            match &done {
                Ok(_) => drop(missed.remove(session)),
                Err(e) => drop(missed.insert(session.into(), clean(&e.to_string()))),
            }
        }
        match (done, pick) {
            (Ok(true), Pick::Mode(_)) => drop(self.choose(session, pick.clone(), false, 0, None)),
            (Ok(_), _) => {}
            (Err(e), _) => eprintln!("agentmind: what was chosen comes with the next message: {e}"),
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

    /// `connected` says which devices still are.
    pub fn of_here(&self, connected: impl Fn(&str) -> bool) -> sync::Choices {
        let all = held(&self.all);
        let ours = all.here.iter().filter(|one| one.from.as_deref().is_none_or(&connected));
        sync::Choices { at: all.at, all: ours.map(|one| (one.session.clone(), one.pick.clone())).collect() }
    }

    /// By the agent's own id. None until it was read.
    pub fn here(&self, session: &str, connected: impl Fn(&str) -> bool) -> Option<Vec<Pick>> {
        let loaded = held(&self.all).loaded;
        loaded.then(|| of(self.of_here(connected), session).collect())
    }

    /// None when that device does not say it: it is offline or has an older AgentMind.
    pub fn there(&self, near: &Near, session: &str) -> Option<Vec<Pick>> {
        let choices = near.live.choices.clone()?;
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
            find(one)
                .map_or(near.is_empty(), |near| !near.link.online() || near.live.choices.is_some() && one.open(near))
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
        let works = |id: &String| sessions.iter().any(|one| one.works() && one.id == format!("session:{id}"));
        held(&self.missed).retain(|id, _| works(id));
        let mut all = held(&self.all);
        let before = all.here.len();
        all.here.retain_mut(|one| {
            let id = format!("session:{}", one.session);
            let Some(session) = sessions.iter().find(|session| session.id == id) else { return true };
            let shows = matches!(&one.pick, Pick::Model(model, effort)
                if is_used(model, effort.as_deref(), session.model.as_deref(), session.effort.as_deref()));
            let surely =
                shows && matches!(&one.pick, Pick::Model(model, _) if is_surely(model, session.model_id.as_deref()));
            let Some(left) = one.left else { return !(one.turned && surely) };
            if session.failed.is_some() && !surely {
                one.left = None;
                return true;
            }
            let shows = surely || shows && session.queued == 0;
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

fn turn_to(folders: &Folders, session: &str, pick: Option<&Pick>, clicked: Option<Instant>) -> messaging::Res<bool> {
    if let Some(Pick::Mode(mode)) = pick {
        return messaging::turn_to(session, &mode.id, clicked);
    }
    let store = Store::open(&folders.graph())?;
    let choice = pick.map_or_else(|| messaging::last_used(&store, session), |pick| Ok(pick.choice()))?;
    messaging::turn_model(&store, &folders.homes(), session, &choice)
}

fn of(choices: sync::Choices, session: &str) -> impl Iterator<Item = Pick> {
    choices.all.into_iter().filter(move |(id, _)| id == session).map(|(_, pick)| pick)
}

/// `agent` is that of the session: a mode that it has gets its name here, so that none can pass for a harmless one.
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
    use crate::graph::State;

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
            let turned = std::cell::Cell::new(false);
            choices.turn("a", &pick, true, |_| {
                turned.set(true);
                Ok(true)
            });
            turned.get()
        };
        assert_eq!([turned(mode("acceptEdits")), turned(mode("plan"))], [false, true]);
        assert!(held(&choices.all).here.is_empty(), "nothing waits for the next message");
    }

    #[test]
    fn a_mode_that_the_turn_has_for_itself_or_not_at_all_waits_for_the_next_message() {
        let choices = Choices::default();
        let missed = || held(&choices.missed).get("a").cloned();
        let works = |state| Session { id: "session:a".into(), state, ..Session::default() };
        choices.choose("a", mode("plan"), true, 0, None);
        choices.turn("a", &mode("plan"), true, |_| Ok(false));
        assert_eq!((held(&choices.all).here.len(), missed()), (1, None));
        choices.turn("a", &mode("plan"), true, |_| Err("made up".into()));
        choices.settle(&[works(State::Working)]);
        assert_eq!((held(&choices.all).here.len(), missed().as_deref()), (1, Some("made up")));
        choices.settle(&[works(State::Ready)]);
        assert_eq!((held(&choices.all).here.len(), missed()), (1, None), "that was about the turn");
    }

    #[test]
    fn a_running_turn_takes_a_model_and_gives_it_back() {
        let choices = Choices::default();
        let model = agentmind::models::Model { id: "far/glm-7".into(), name: "GLM 7".into(), ..Default::default() };
        let pick = Pick::Model(model, None);
        let session = |name: &str, id: &str| Session {
            id: "session:a".into(),
            model: Some(name.into()),
            model_id: Some(id.into()),
            ..Session::default()
        };
        let left = || held(&choices.all).here.len();
        choices.choose("a", pick.clone(), true, 0, None);
        choices.turn("a", &pick, true, |now| Ok(now == Some(&pick)));
        choices.settle(&[session("GLM 6", "far/glm-6")]);
        assert_eq!(left(), 1, "no step came after it, so the next message goes with it too");
        choices.settle(&[session("GLM 7", "far/glm-7")]);
        assert_eq!(left(), 0);
        // Taken back while the agent still takes it.
        choices.choose("a", pick.clone(), true, 0, None);
        let given = Mutex::new(Vec::new());
        choices.turn("a", &pick, true, |now| {
            held(&given).push(now.cloned());
            choices.choose("a", pick.clone(), false, 0, None);
            Ok(true)
        });
        assert_eq!(*held(&given), [Some(pick.clone()), None]);
    }

    #[test]
    fn the_same_model_of_another_provider_waits_until_a_message_went_out_with_it() {
        let choices = Choices::default();
        let glm = |id: &str| agentmind::models::Model { id: id.into(), name: "GLM 6".into(), ..Default::default() };
        choices.choose("a", Pick::Model(glm("far/glm-6"), None), true, 0, None);
        choices.leaves("a", &Choice::new(Some("far/glm-6"), None));
        let session = Session {
            id: "session:a".into(),
            model: Some("GLM 6".into()),
            model_id: Some("near/glm-6".into()),
            ..Session::default()
        };
        let stands = |session: &Session| {
            choices.settle(std::slice::from_ref(session));
            !held(&choices.all).here.is_empty()
        };
        assert!(stands(&Session { queued: 1, ..session.clone() }));
        assert!(stands(&Session { failed: Some("no".into()), ..session.clone() }), "nothing went out with it");
        choices.leaves("a", &Choice::new(Some("far/glm-6"), None));
        assert!(!stands(&session));
        choices.choose("a", Pick::Model(glm("near/glm-6"), None), true, 0, None);
        choices.leaves("a", &Choice::new(Some("near/glm-6"), None));
        assert!(!stands(&Session { queued: 1, ..session }), "the record shows it");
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
