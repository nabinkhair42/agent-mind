//! The contract of every program that AgentMind runs for one session (ADR 0030). A provider says here how its sessions are
//! stopped, answered and followed. Nobody outside of its own module asks which provider that is.

use crate::{Agent, Command, LiveSession, Res, Tell, runs};
use agentmind::background::Task;
use agentmind::live::{Answer, Did, now};
use agentmind::store::{Store, held};
use std::any::Any;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Timed = (Did, i64);

/// How long an agent may wait for its server without a word, in seconds. Only a test changes it.
#[doc(hidden)]
pub static SILENCE: AtomicU64 = AtomicU64::new(10 * 60);

pub trait Line: Any + Send + Sync {
    fn id(&self) -> String;

    fn live(&self) -> LiveSession;

    /// The data folder, and the key that its program got in `runs::RUN`.
    fn run(&self) -> (&Path, &str);

    /// Comes back when the turn is over, if need be with its program. False when it was over before. Can take fifteen
    /// seconds.
    fn stop(&self, turn: &str) -> Res<bool>;

    /// An answer counts once.
    fn permit(&self, id: &str, answer: &Answer) -> Res<()>;

    fn behind(&self) -> Vec<String> {
        Vec::new()
    }

    /// What runs beside its turns, and what of that is over since its program began.
    fn tasks(&self) -> Res<Vec<Task>> {
        Ok(Vec::new())
    }

    /// Only for one without a reason in `stays`. Comes back when it is over.
    fn end_task(&self, _id: &str) -> Res<()> {
        Err("This cannot be ended from here.".into())
    }

    /// What the turn did so far, and then each new thing.
    fn join(&self) -> (Vec<Timed>, Receiver<Timed>);

    fn commands(&self) -> Vec<Command>;

    fn settle(&self, store: &Store) -> Res<()>;

    /// Whether nobody needs its program any more.
    fn rests(&self) -> bool;

    /// Ends a turn in which nothing came for so long, although no tool runs and nothing is asked. It has failed then.
    /// Codex tells itself that it waits.
    fn gives_up(&self, _limit: Duration) {}

    fn gone(&self) -> bool;

    /// Also in the middle of a turn. False when it still runs.
    fn close(&self) -> bool;
}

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

    pub fn clear(&mut self) {
        self.so_far.clear();
    }

    pub fn leave(&mut self) {
        self.pages.clear();
    }
}

static OURS: Mutex<BTreeMap<String, Arc<dyn Line>>> = Mutex::new(BTreeMap::new());

pub fn ours(session: &str) -> Option<Arc<dyn Line>> {
    held(&OURS).get(session).filter(|line| !line.gone()).cloned()
}

/// None for a session of another provider.
pub fn own<T: Line>(session: &str) -> Option<Arc<T>> {
    let line: Arc<dyn Any + Send + Sync> = ours(session)?;
    line.downcast().ok()
}

pub fn behind(session: &str) -> Vec<String> {
    ours(session).map_or(Vec::new(), |line| line.behind())
}

pub fn has(session: &str) -> bool {
    ours(session).is_some()
}

pub fn keep(line: Arc<dyn Line>) {
    let (data, key) = line.run();
    if let Err(e) = runs::begins(data, &line.id(), key) {
        eprintln!("agentmind: the key of a session was not noted, so it has to be asked for its role: {e}");
    }
    held(&OURS).insert(line.id(), line);
}

pub fn all<T: Line>() -> Vec<Arc<T>> {
    let every: Vec<_> = held(&OURS).values().cloned().collect();
    every.into_iter().filter_map(|line| (line as Arc<dyn Any + Send + Sync>).downcast().ok()).collect()
}

pub fn lives() -> Vec<LiveSession> {
    let every: Vec<_> = held(&OURS).values().cloned().collect();
    every.iter().filter(|line| !line.gone()).map(|line| line.live()).collect()
}

pub fn end(session: &str) {
    let open = held(&OURS).remove(session);
    if let Some(open) = open {
        open.close();
        runs::ends(open.run().0, session);
    }
}

/// What the agents wrote down stays, and so does each session. Can take four seconds.
pub fn end_all() {
    let all = std::mem::take(&mut *held(&OURS));
    std::thread::scope(|scope| all.values().for_each(|line| drop(scope.spawn(|| line.close()))));
    all.iter().for_each(|(id, line)| runs::ends(line.run().0, id));
}

/// Also ends the programs that nobody needs any more.
pub fn sessions(store: &Store, agent: Agent) -> Res<Vec<LiveSession>> {
    let all: Vec<_> = held(&OURS).iter().map(|(id, line)| (id.clone(), line.clone())).collect();
    let mut live = Vec::new();
    for (id, line) in all {
        if line.live().agent != agent {
            continue;
        }
        line.gives_up(Duration::from_secs(SILENCE.load(Ordering::Relaxed)));
        let now = line.live();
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
                runs::ends(line.run().0, &id);
            }
        } else {
            live.push(now);
        }
    }
    Ok(live)
}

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
