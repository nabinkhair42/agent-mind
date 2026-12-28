//! What the keeper remembers: the last answer of each agent, the stops and answers on their way, and what contradicts.

use super::{ASKED, BEHIND, Fact, STOPS, best};
use crate::graph::{Agent, LiveMap};
use agentmind::live::now;
use agentmind::store::held;
use agentmind_messaging as messaging;
use agentmind_messaging::facts::Source;
use agentmind_sync::LiveSession;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// After a stop on another device its next answer can take so long.
const HEARS: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Keeper {
    /// By the agent's name. One that is missing was not asked yet.
    said: Mutex<HashMap<&'static str, Said>>,
    /// By the graph's id of the session, here and on other devices.
    stops: Mutex<HashMap<String, Stop>>,
    /// The question that the person answered last, and when.
    answers: Mutex<HashMap<String, (String, Instant)>>,
    /// Since when two sources differ about a session, and whether the log has it.
    differ: Mutex<HashMap<String, (Instant, bool)>>,
    /// Says that something is new to see.
    tell: Mutex<Option<Box<dyn Fn() + Send>>>,
}

/// What an agent said about its open sessions when it last answered.
#[derive(Clone)]
struct Said {
    facts: HashMap<String, Vec<Fact>>,
    /// When it was asked for that.
    asked: Instant,
    /// It answered since AgentMind started.
    ever: bool,
    /// How often in a row it did not answer. One slow answer says nothing yet.
    silent: u8,
}

impl Said {
    fn counts(&self) -> bool {
        self.ever && self.silent < 2 && self.asked.elapsed().as_secs() < ASKED as u64
    }

    /// As it was when it answered.
    fn last(&self) -> LiveMap {
        self.facts.iter().filter_map(|(id, facts)| Some((id.clone(), best(facts)?.clone()))).collect()
    }
}

struct Stop {
    at: Instant,
    /// When the provider confirmed it, or said why the turn goes on.
    end: Option<(Instant, Option<String>)>,
}

impl Keeper {
    pub fn tells(&self, tell: impl Fn() + Send + 'static) {
        *held(&self.tell) = Some(Box::new(tell));
    }

    fn tell(&self) {
        held(&self.tell).iter().for_each(|tell| tell());
    }

    /// Takes in what an agent said when it was asked at `asked`. `silent` says that the provider gave no answer. Returns
    /// whether that changes anything.
    pub fn hear(&self, agent: Agent, mut facts: HashMap<String, Vec<Fact>>, asked: Instant, silent: bool) -> bool {
        let mut all = held(&self.said);
        let before = all.get(agent.name());
        // Codex does not say when a session was opened. One that was closed at the last answer was opened since.
        for (id, facts) in facts.iter_mut().filter(|_| agent == Agent::Codex) {
            for fact in facts.iter_mut().filter(|fact| fact.from != Source::Own && fact.says.started_at.is_none()) {
                fact.says.started_at = before.filter(|last| last.ever).and_then(|last| match last.facts.get(id) {
                    Some(known) => known.iter().find_map(|fact| fact.says.started_at),
                    None => Some(now() - last.asked.elapsed().as_secs() as i64),
                });
            }
        }
        let now = match before {
            _ if !silent => Said { facts, asked, ever: true, silent: 0 },
            Some(last) => {
                // What the programs of ours say is no part of the answer that did not come.
                let mut known = last.facts.clone();
                known.retain(|_, facts| facts.iter().all(|fact| fact.from != Source::Own));
                known.extend(facts);
                Said { facts: known, silent: last.silent.saturating_add(1), ..last.clone() }
            }
            None => Said { facts, asked, ever: false, silent: 1 },
        };
        let new = before.is_none_or(|before| (before.counts(), &before.facts) != (now.counts(), &now.facts));
        all.insert(agent.name(), now);
        new
    }

    /// The open sessions here, each as its best source has it.
    pub fn live(&self) -> LiveMap {
        let mut own: HashMap<String, Fact> = messaging::facts::own_facts().into_iter().map(fact).collect();
        let mut live = LiveMap::new();
        for said in held(&self.said).values() {
            for (id, facts) in &said.facts {
                let was_ours = facts.iter().any(|fact| fact.from == Source::Own);
                match own.remove(id) {
                    Some(mut fact) => {
                        // The last round found out what exactly it asks.
                        let asked = facts.iter().find_map(|fact| fact.says.needs_you.clone());
                        fact.says.needs_you = fact.says.needs_you.map(|asks| asked.unwrap_or(asks));
                        live.insert(id.clone(), self.stopped(id, fact.says, None));
                    }
                    // Its program ended meanwhile, and the list is from before that.
                    None if was_ours => {}
                    None if !said.counts() => {}
                    None => {
                        let open = best(facts).cloned();
                        live.extend(open.map(|open| (id.clone(), self.stopped(id, open, Some(said.asked)))));
                    }
                }
            }
        }
        // Those that began after the last question.
        live.extend(own.into_iter().map(|(id, fact)| (id.clone(), self.stopped(&id, fact.says, None))));
        self.forget_stops(&live, false);
        live
    }

    /// The session here with this id, when it is open.
    pub fn open(&self, session: &str) -> Option<LiveSession> {
        self.live().remove(session)
    }

    /// The same for the sessions of other devices, which know nothing of a stop at first.
    pub fn note_stops_there(&self, there: &mut LiveMap) {
        if held(&self.stops).is_empty() {
            return;
        }
        for (id, open) in there.iter_mut().filter(|(id, _)| id.contains(":@")) {
            *open = self.stopped(id, std::mem::take(open), None);
        }
        self.forget_stops(there, true);
    }

    /// What each source says about a session here, with its age now.
    pub fn facts(&self, session: &str) -> Vec<Fact> {
        let said = held(&self.said);
        let listed = said.values().filter(|said| said.counts()).find_map(|said| {
            let age = said.asked.elapsed().as_secs() as i64;
            Some(said.facts.get(session)?.iter().map(move |fact| Fact { age, ..fact.clone() }))
        });
        let own = messaging::facts::own_facts().into_iter().map(fact).filter(|(id, _)| id == session);
        let listed = listed.into_iter().flatten().filter(|fact| fact.from != Source::Own);
        listed.chain(own.map(|(_, fact)| fact)).collect()
    }

    /// How many seconds ago an agent said what it has open. None when that does not count.
    pub fn asked(&self, agent: Agent) -> Option<i64> {
        held(&self.said)
            .get(agent.name())
            .filter(|said| said.counts())
            .map(|said| said.asked.elapsed().as_secs() as i64)
    }

    /// The agents of which nobody knows what their sessions do, by name: none when it was not asked yet, or else what was
    /// open when it last answered.
    pub fn silent(&self) -> HashMap<&'static str, Option<LiveMap>> {
        let said = held(&self.said);
        let unknown = |agent: Agent| match said.get(agent.name()) {
            None => Some((agent.name(), None)),
            Some(said) => (!said.counts()).then(|| (agent.name(), Some(said.last()))),
        };
        messaging::ASKED.into_iter().filter_map(unknown).collect()
    }

    /// Asks for a stop with `work`, which comes back when the turn is over or says why it is not. Everybody sees meanwhile
    /// that the session stops, and after `STOPS` seconds that it still works.
    pub fn stop<E: ToString>(self: &Arc<Self>, session: &str, work: impl FnOnce() -> Result<(), E>) -> Result<(), E> {
        held(&self.stops).insert(session.into(), Stop { at: Instant::now(), end: None });
        self.tell();
        let late = Arc::downgrade(self);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(STOPS));
            late.upgrade().inspect(|keeper| keeper.tell());
        });
        let done = work();
        let why = done.as_ref().err().map(E::to_string);
        if let Some(stop) = held(&self.stops).get_mut(session) {
            stop.end = Some((Instant::now(), why));
        }
        self.tell();
        done
    }

    /// `read` is when the provider was asked for `open`. None is now.
    fn stopped(&self, id: &str, mut open: LiveSession, read: Option<Instant>) -> LiveSession {
        let mut stops = held(&self.stops);
        let Some(stop) = stops.get(id) else { return open };
        match &stop.end {
            // It is over, unless that answer is from before.
            Some((end, _)) if !open.works() && read.is_none_or(|read| read > *end) => drop(stops.remove(id)),
            _ if !open.works() => {}
            None if stop.at.elapsed().as_secs() < STOPS => open.stopping = true,
            None => open.still = Some(String::new()),
            Some((_, Some(why))) => open.still = Some(why.clone()),
            // It was asked before the turn ended.
            Some((over, None)) if read.is_some_and(|read| read < *over) => {
                (open.busy, open.needs_you) = (Some(false), None)
            }
            Some((over, None)) if id.contains(":@") && over.elapsed() < HEARS => open.stopping = true,
            Some(_) => drop(stops.remove(id)), // The next turn.
        }
        open
    }

    /// A stop is over with its turn.
    fn forget_stops(&self, live: &LiveMap, there: bool) {
        held(&self.stops).retain(|id, stop| {
            id.contains(":@") != there
                || stop.at.elapsed().as_secs() < ASKED as u64
                || live.get(id).is_some_and(|open| open.works())
        });
    }

    /// Gives the answer to a question with `work`.
    pub fn answer<T>(
        &self,
        session: &str,
        question: &str,
        work: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        held(&self.answers).insert(session.into(), (question.into(), Instant::now()));
        let done = work();
        if done.is_err() {
            held(&self.answers).remove(session);
        }
        done
    }

    /// Whether the answer to this question is on its way. One that is still asked after `STOPS` seconds did not arrive.
    pub fn answering(&self, session: &str, question: &str) -> bool {
        let answers = held(&self.answers);
        answers.get(session).is_some_and(|(id, at)| id == question && at.elapsed().as_secs() < STOPS)
    }

    /// What the log has to know: that two sources have differed about a session for some time, once until they agree.
    pub fn differs(&self, session: &str, better: (Source, bool), other: (Source, bool)) -> Option<String> {
        let mut differ = held(&self.differ);
        if better.1 == other.1 {
            differ.remove(session);
            return None;
        }
        let (since, noted) = differ.entry(session.into()).or_insert_with(|| (Instant::now(), false));
        if *noted || since.elapsed().as_secs() < BEHIND as u64 {
            return None;
        }
        *noted = true;
        let does = |busy| if busy { "it works" } else { "it is free" };
        Some(format!("{} says {}, and {} says {}", better.0.name(), does(better.1), other.0.name(), does(other.1)))
    }
}

#[cfg(test)]
impl Keeper {
    /// As if a stop was asked for so many seconds ago, and nobody has answered it.
    pub fn stop_of(&self, session: &str, ago: u64) {
        held(&self.stops).insert(session.into(), Stop { at: past(ago), end: None });
    }

    pub fn differs_since(&self, session: &str, ago: u64) {
        held(&self.differ).insert(session.into(), (past(ago), false));
    }
}

#[cfg(test)]
fn past(ago: u64) -> Instant {
    Instant::now().checked_sub(Duration::from_secs(ago)).unwrap()
}

/// In the form that also travels between computers, under the graph's id.
pub fn fact(fact: messaging::facts::Fact) -> (String, Fact) {
    let messaging::facts::Fact { from, live, stops, answers, behind } = fact;
    let says = LiveSession {
        agent: live.agent.name().into(),
        blocked: live.blocked.map(|b| b.to_string()),
        busy: live.busy,
        started_at: live.started_at,
        needs_you: live.needs_you,
        can_send: live.can_send,
        joins: live.joins,
        session: live.session,
        stops,
        answers,
        behind,
        ..LiveSession::default()
    };
    (format!("session:{}", says.session), Fact { from, age: 0, says })
}
