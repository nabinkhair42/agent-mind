//! The contract of every program that AgentMind runs for one session (ADR 0030). A provider says here how its sessions are
//! stopped, answered and followed. Nobody outside of its own module asks which provider that is.

use crate::{Agent, Command, LiveSession, Res, Tell};
use agentmind::live::{Answer, Did, now};
use agentmind::store::{Store, held};
use std::any::Any;
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What happened, and when.
pub type Timed = (Did, i64);

/// A session with a program of its own.
pub trait Line: Any + Send + Sync {
    fn id(&self) -> String;

    /// What it does at this moment, and what can be done with it.
    fn live(&self) -> LiveSession;

    /// Ends the turn with this name, and comes back when it is over, if need be with its program. False when it was over
    /// before. Can take fifteen seconds.
    fn stop(&self, turn: &str) -> Res<bool>;

    /// Answers what the agent asks. An answer counts once.
    fn permit(&self, id: &str, answer: &Answer) -> Res<()>;

    /// The commands that go on in the background, each in a few words.
    fn behind(&self) -> Vec<String> {
        Vec::new()
    }

    /// What the turn did so far, and then each new thing.
    fn join(&self) -> (Vec<Timed>, Receiver<Timed>);

    fn commands(&self) -> Vec<Command>;

    /// Takes what the program said into the graph: what the agent started on, and how its turn ended.
    fn settle(&self, store: &Store) -> Res<()>;

    /// Whether nobody needs its program any more.
    fn rests(&self) -> bool;

    /// Whether its program has ended.
    fn gone(&self) -> bool;

    /// Ends the program, also in the middle of a turn. False when it still runs.
    fn close(&self) -> bool;
}

/// What the turn that runs told so far, and the pages that hear the rest.
#[derive(Default)]
pub struct Heard {
    pub so_far: Vec<Timed>,
    pages: Vec<Sender<Timed>>,
}

impl Heard {
    pub fn tell(&mut self, did: Did, at: i64) {
        self.pages.retain(|page| page.send((did.clone(), at)).is_ok());
        // A page that opens later gets the pieces of a text as one.
        match (&did, self.so_far.last_mut()) {
            (
                Did::Says { id, text, more: true } | Did::Thinks { id, text, more: true },
                Some((Did::Says { id: last, text: all, .. } | Did::Thinks { id: last, text: all, .. }, _)),
            ) if id == last => all.push_str(text),
            _ => self.so_far.push((did, at)),
        }
    }

    pub fn join(&mut self) -> (Vec<Timed>, Receiver<Timed>) {
        let (tell, told) = channel();
        self.pages.push(tell);
        (self.so_far.clone(), told)
    }

    /// Another turn begins, or none runs.
    pub fn clear(&mut self) {
        self.so_far.clear();
    }

    /// Nothing comes any more.
    pub fn leave(&mut self) {
        self.pages.clear();
    }
}

/// The sessions whose programs run.
static OURS: Mutex<BTreeMap<String, Arc<dyn Line>>> = Mutex::new(BTreeMap::new());

pub fn ours(session: &str) -> Option<Arc<dyn Line>> {
    held(&OURS).get(session).filter(|line| !line.gone()).cloned()
}

/// The same for the module of its provider, which knows more about it. None for a session of another one.
pub fn own<T: Line>(session: &str) -> Option<Arc<T>> {
    let line: Arc<dyn Any + Send + Sync> = ours(session)?;
    line.downcast().ok()
}

/// The commands that go on in the background of a session.
pub fn behind(session: &str) -> Vec<String> {
    ours(session).map_or(Vec::new(), |line| line.behind())
}

/// Whether AgentMind runs this session itself.
pub fn has(session: &str) -> bool {
    ours(session).is_some()
}

pub fn keep(line: Arc<dyn Line>) {
    held(&OURS).insert(line.id(), line);
}

/// Those of one kind of program.
pub fn all<T: Line>() -> Vec<Arc<T>> {
    let every: Vec<_> = held(&OURS).values().cloned().collect();
    every.into_iter().filter_map(|line| (line as Arc<dyn Any + Send + Sync>).downcast().ok()).collect()
}

/// What each of them does at this moment.
pub fn lives() -> Vec<LiveSession> {
    let every: Vec<_> = held(&OURS).values().cloned().collect();
    every.iter().filter(|line| !line.gone()).map(|line| line.live()).collect()
}

/// Ends the program of a session.
pub fn end(session: &str) {
    let open = held(&OURS).remove(session);
    if let Some(open) = open {
        open.close();
    }
}

/// Ends every program, when AgentMind ends. What the agents wrote down stays, and so does each session.
pub fn end_all() {
    let all = std::mem::take(&mut *held(&OURS));
    std::thread::scope(|scope| all.values().for_each(|line| drop(scope.spawn(|| line.close()))));
}

/// The sessions of an agent that AgentMind runs. Also ends the programs that nobody needs any more.
pub fn sessions(store: &Store, agent: Agent) -> Res<Vec<LiveSession>> {
    let all: Vec<_> = held(&OURS).iter().map(|(id, line)| (id.clone(), line.clone())).collect();
    let mut live = Vec::new();
    for (id, line) in all {
        let now = line.live();
        if now.agent != agent {
            continue;
        }
        // One that waits for the work of another session would be closed when that is done, and hear nothing.
        if line.rests() && !store.awaits(&id)? {
            line.close();
        }
        let gone = line.gone(); // Before its last notes are taken.
        line.settle(store)?;
        if gone {
            let mut ours = held(&OURS);
            if ours.get(&id).is_some_and(|now| Arc::ptr_eq(now, &line)) {
                ours.remove(&id);
            }
        } else {
            live.push(now);
        }
    }
    Ok(live)
}

/// As `messaging::listen`.
pub fn listen(session: &str, tell: &mut Tell) -> Res<bool> {
    let Some(line) = ours(session) else { return Ok(false) };
    let (so_far, news) = line.join();
    drop(line);
    if !std::iter::once((Did::Rested, now())).chain(so_far).all(|did| tell(Some(did))) {
        return Ok(true);
    }
    loop {
        let on = match news.recv_timeout(Duration::from_secs(1)) {
            Ok(did) => tell(Some(did)),
            Err(RecvTimeoutError::Timeout) => tell(None),
            Err(RecvTimeoutError::Disconnected) => return Ok(false), // Its program has ended.
        };
        if !on {
            return Ok(true);
        }
    }
}
