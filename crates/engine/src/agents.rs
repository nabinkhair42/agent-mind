//! The background work, in parts that fail separately: reading transcripts, watching agents, delivering follow-ups and
//! keeping in touch with the team.

mod folders;
mod read;
mod rounds;

pub use folders::Folders;

use crate::app::{Followup, Way};
use crate::awake;
use crate::error::Res;
use crate::graph::{Agent, LiveMap};
use crate::import::{self, Reading};
use crate::team::Others;
use agentmind::live::{Doing, now};
use agentmind::models::Choice;
use agentmind::store::{Store, clip, held};
use agentmind::turns;
use agentmind::{pictures, secrets, steps};
use agentmind_messaging as messaging;
use agentmind_sync::LiveSession;
use read::read;
use rounds::{deliver, tend, watch};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, sleep, spawn};
use std::time::{Duration, Instant};

pub const PAUSE: Duration = Duration::from_secs(3);
/// Between two looks at the transcripts. The team wants to see a new message within 2 seconds.
const LOOK: Duration = Duration::from_millis(1500);
/// The same while an agent works, which somebody may be watching here or on another computer.
const SOON: Duration = Duration::from_millis(500);
/// Between two looks at the queue while something is in it: the Claude Code mod takes a follow-up without telling.
const QUICK: Duration = Duration::from_millis(200);
/// How long sub-agents are read before the sessions get another turn.
const LONG: Duration = Duration::from_secs(10);
/// Longer than an agent may take to accept a follow-up.
const LONGEST_STOP: Duration = Duration::from_secs(35);

#[derive(Default)]
pub struct Agents {
    /// By the agent's name. One that is missing was not asked yet.
    said: Mutex<HashMap<&'static str, Said>>,
    /// By the agent's name, what `messaging::goes_on` said last.
    goes_on: Mutex<HashMap<&'static str, Result<bool, messaging::Blocked>>>,
    /// By the agent's name, whether a new task can start with it here.
    starts: Mutex<HashMap<&'static str, bool>>,
    /// VS Code ran when its sessions were last asked for.
    vscode: AtomicBool,
    /// Every transcript was read once since the start.
    caught_up: AtomicBool,
    reading: Mutex<Reading>,
    /// A message wakes a part. Dropping the sender ends it.
    parts: Mutex<Vec<Running>>,
    /// What the sub-agents on this computer do, as the reader saw it.
    doing: Mutex<HashMap<String, Doing>>,
    /// This computer does not go to sleep by itself while an agent works.
    awake: AtomicBool,
    /// Since when sessions go on by themselves once they have credit again. None when the person does not want that.
    after_reset: Mutex<Option<i64>>,
    /// Those that will, by the agent's own id, and when each has credit again.
    resumes: Mutex<BTreeMap<String, i64>>,
}

struct Running {
    part: Part,
    wake: Sender<()>,
    thread: JoinHandle<()>,
}

/// The work that goes on at the same time. Every agent has two parts of its own, so that one that is slow or silent holds
/// up no other.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Watch(Agent),
    Send(Agent),
    Queue,
    Read,
    Team,
    Awake,
}

/// What an agent said about its open sessions when it last answered.
#[derive(Clone, PartialEq, Default)]
struct Said {
    live: LiveMap,
    known: bool,
    /// It did not answer the last time. The second time in a row, `live` no longer counts.
    silent: bool,
    /// When it last answered, in seconds since 1970.
    at: Option<i64>,
}

impl Agents {
    pub fn start(self: &Arc<Self>, folders: &Folders, team: &Arc<Others>, changed: impl Fn() + Clone + Send + 'static) {
        let (tell, others) = (changed.clone(), team.clone());
        let tell_all = move || {
            tell();
            others.tell();
        };
        // Until all are there, nobody can wake another one.
        let mut parts = held(&self.parts);
        let mut add = |part, (wake, thread)| parts.push(Running { part, wake, thread });
        for agent in messaging::ASKED {
            let (f, agents, tell) = (folders.clone(), self.clone(), tell_all.clone());
            add(Part::Watch(agent), keep("watching an agent", move |woken| watch(agent, &f, &agents, &tell, woken)));
            let (f, agents) = (folders.clone(), self.clone());
            add(Part::Send(agent), keep("sending follow-ups", move |woken| deliver(agent, &f, &agents, woken)));
        }
        let (f, agents, tell) = (folders.clone(), self.clone(), tell_all);
        let worked = move |who: &[Agent], signed: bool| {
            for agent in who {
                if agents.asks(*agent, signed) {
                    agents.wake_parts(&[Part::Watch(*agent)]);
                }
                agents.wake_parts(&[Part::Send(*agent)]);
            }
            agents.wake_parts(&[Part::Queue]);
        };
        let agents = self.clone();
        add(Part::Read, keep("reading sessions", move |woken| read(&f, &agents, &worked, &tell, woken)));
        let (f, agents, tell, others) = (folders.clone(), self.clone(), changed.clone(), team.clone());
        add(Part::Queue, keep("keeping the queue", move |woken| tend(&f, &agents, &tell, &|| others.tell(), woken)));
        let (f, agents, team) = (folders.clone(), self.clone(), team.clone());
        add(Part::Team, keep("team sync", move |woken| team.run(&f, &agents, &changed, woken)));
        let agents = self.clone();
        add(Part::Awake, keep("keeping this computer awake", move |woken| awake::run(&agents, woken)));
    }

    /// False when something still goes on after `LONGEST_STOP`.
    pub fn stop(&self) -> bool {
        let parts = std::mem::take(&mut *held(&self.parts));
        // Asking agents what they do can be left halfway, and one may not answer.
        let threads: Vec<_> = parts
            .into_iter()
            .filter(|running| !matches!(running.part, Part::Watch(_)))
            .map(|running| running.thread)
            .collect();
        let begun = Instant::now();
        while threads.iter().any(|t| !t.is_finished()) && begun.elapsed() < LONGEST_STOP {
            sleep(Duration::from_millis(10));
        }
        // After the last follow-up went, which can start one.
        messaging::end_ours();
        threads.iter().all(JoinHandle::is_finished)
    }

    /// Reads what is new in the transcripts at once.
    pub fn read_now(&self) {
        self.wake_parts(&[Part::Read]);
    }

    pub fn doing(&self, sub_agent: &str) -> Option<Doing> {
        held(&self.doing).get(sub_agent).cloned()
    }

    pub fn wake(&self) {
        for running in held(&self.parts).iter() {
            let _ = running.wake.send(());
        }
    }

    fn wake_parts(&self, these: &[Part]) {
        for running in held(&self.parts).iter().filter(|running| these.contains(&running.part)) {
            let _ = running.wake.send(());
        }
    }

    /// A page saw a turn begin or end, which the agent's own list may say much later.
    pub fn turned(&self, agent: Agent) {
        self.wake_parts(&[Part::Watch(agent), Part::Send(agent)]);
    }

    /// Whether an agent that did something is asked at once what its sessions do. Each question starts Claude Code's
    /// program, and a line in a transcript says nothing new while one is known to work: `watch` asks every few seconds then.
    fn asks(&self, agent: Agent, signed: bool) -> bool {
        agent != Agent::Claude || signed || !self.works(agent)
    }

    /// Whether a session of this agent worked when it was last asked.
    fn works(&self, agent: Agent) -> bool {
        held(&self.said).get(agent.name()).is_some_and(|said| said.live.values().any(|open| open.busy == Some(true)))
    }

    pub fn caught_up(&self) -> bool {
        self.caught_up.load(Ordering::Relaxed)
    }

    /// Looks at every file once more, also those that look as before.
    pub fn import_again(&self) {
        {
            let mut reading = held(&self.reading);
            if reading.before.is_some() || !self.caught_up() {
                return;
            }
            (reading.asked, reading.progress, reading.found) = (true, None, None);
        }
        self.wake();
    }

    /// Everything about the import but the agents, which are in the graph. Only looks at what is in memory.
    pub fn import(&self) -> import::Import {
        let reading = held(&self.reading);
        import::Import {
            agents: Vec::new(),
            reading: reading.asked || reading.before.is_some() || !self.caught_up(),
            progress: reading.progress,
            found: reading.found,
            unread: import::unread(&reading.failed),
        }
    }

    /// The session on this computer with this id, when it is open.
    pub fn open(&self, session: &str) -> Option<LiveSession> {
        held(&self.said).values().filter(|said| said.known).find_map(|said| said.live.get(session).cloned())
    }

    #[cfg(test)]
    pub fn set_open(&self, session: &str, open: LiveSession) {
        self.hear(Agent::Claude, Some([(session.into(), open)].into()));
    }

    #[cfg(test)]
    pub fn set_resumes(&self, resumes: BTreeMap<String, i64>) {
        *held(&self.resumes) = resumes;
    }

    /// The open sessions of every agent that answers.
    pub fn live(&self) -> LiveMap {
        held(&self.said).values().filter(|said| said.known).flat_map(|said| said.live.clone()).collect()
    }

    /// What a session here does, by the agent's own id.
    fn does(&self, store: &Store, session: &str) -> messaging::Does {
        let id = format!("session:{session}");
        match self.open(&id) {
            Some(open) if open.needs_you.is_some() || open.busy == Some(true) => messaging::Does::Works,
            Some(open) if open.busy == Some(false) => messaging::Does::Rests,
            Some(_) => messaging::Does::Unknown,
            None => {
                let path = steps::transcript(&store.conn, &id).ok().and_then(|(path, _)| path);
                match path.map(|path| Agent::of_source(&path)) {
                    Some(agent) if !self.silent().contains_key(agent.name()) => messaging::Does::Closed,
                    _ => messaging::Does::Unknown,
                }
            }
        }
    }

    /// The sessions here whose follow-ups wait although the session is free, by the graph's id. `live` is what `live`
    /// returned.
    pub fn paused(&self, store: &Store, live: &LiveMap) -> Res<HashMap<String, turns::Pause>> {
        let all = turns::paused(&store.conn)?.into_iter().map(|(session, pause)| (format!("session:{session}"), pause));
        Ok(all
            .filter(|(session, pause)| match live.get(session) {
                Some(open) => open.busy != Some(true) && (!pause.over || open.agent == Agent::Codex.name()),
                None => !pause.over,
            })
            .collect())
    }

    pub fn stays_awake(&self) -> bool {
        self.awake.load(Ordering::Relaxed)
    }

    pub fn stay_awake(&self, on: bool) {
        self.awake.store(on, Ordering::Relaxed);
        self.wake_parts(&[Part::Awake]);
    }

    pub fn resumes(&self) -> BTreeMap<String, i64> {
        held(&self.resumes).clone()
    }

    pub fn go_on_after_reset(&self, since: Option<i64>) {
        *held(&self.after_reset) = since;
        self.wake_parts(&[Part::Queue]);
    }

    pub fn vscode_runs(&self) -> bool {
        self.vscode.load(Ordering::Relaxed)
    }

    /// The agents of which nobody knows what their sessions do, by name: none when it was not asked yet, or else what was
    /// open when it last answered.
    pub fn silent(&self) -> HashMap<&'static str, Option<LiveMap>> {
        let said = held(&self.said);
        let unknown = |agent: Agent| match said.get(agent.name()) {
            None => Some((agent.name(), None)),
            Some(said) => (!said.known).then(|| (agent.name(), Some(said.live.clone()))),
        };
        messaging::ASKED.into_iter().filter_map(unknown).collect()
    }

    /// Whether a session that no answer names as open can be open all the same: its agent was not asked yet, or is silent and
    /// had it open before. An engine that was not started asks nobody.
    pub fn may_be_open(&self, agent: Agent, session: &str) -> bool {
        let asks = !held(&self.parts).is_empty();
        let silent = self.silent();
        silent.get(agent.name()).is_some_and(|last| last.as_ref().map_or(asks, |last| last.contains_key(session)))
    }

    /// Takes in what an agent answered, or that it did not. Returns whether that is new.
    fn hear(&self, agent: Agent, answer: Option<LiveMap>) -> bool {
        let mut all = held(&self.said);
        let before = all.get(agent.name());
        let now = match answer {
            Some(mut live) => {
                // Codex does not say when a session was opened. One that was closed at the last answer was opened since.
                for (id, open) in live.iter_mut().filter(|_| agent == Agent::Codex) {
                    open.started_at = before.and_then(|said| said.live.get(id).map_or(said.at, |open| open.started_at));
                }
                Said { live, known: true, silent: false, at: Some(now()) }
            }
            None => {
                let last = before.cloned().unwrap_or_default();
                // One slow answer says nothing yet.
                Said { known: last.known && !last.silent, silent: true, ..last }
            }
        };
        let new = before.is_none_or(|before| (before.known, &before.live) != (now.known, &now.live));
        all.insert(agent.name(), now);
        new
    }

    /// Whether the finished sessions of an agent here go on with a follow-up, or why it cannot do that yet. None while
    /// nobody has asked it, which is no "no".
    pub fn goes_on(&self, agent: Agent) -> Option<Result<bool, messaging::Blocked>> {
        held(&self.goes_on).get(agent.name()).copied()
    }

    #[cfg(test)]
    pub fn set_goes_on(&self, agent: Agent, goes_on: Result<bool, messaging::Blocked>) {
        held(&self.goes_on).insert(agent.name(), goes_on);
    }

    /// The agents that a new task can start with here, as far as they were asked.
    pub fn starts(&self) -> Vec<Agent> {
        let known = held(&self.starts);
        messaging::ASKED.into_iter().filter(|agent| known.get(agent.name()) == Some(&true)).collect()
    }

    /// Says whether that is new.
    pub fn note_start(&self, agent: Agent, starts: bool) -> bool {
        held(&self.starts).insert(agent.name(), starts) != Some(starts)
    }

    /// Follow-ups still to be delivered, and those that failed and were not sent again since.
    pub fn queue(&self, store: &Store, session: &str) -> Res<Vec<Followup>> {
        Ok(shown(messaging::queued(store, bare(session))?, &store.computers()?))
    }

    /// The same for every session at once, by the graph's id of the session.
    pub fn queues(&self, store: &Store) -> Res<HashMap<String, Vec<Followup>>> {
        let mut by_session: HashMap<String, Vec<messaging::Queued>> = HashMap::new();
        for queued in messaging::all_queued(store)? {
            by_session.entry(format!("session:{}", queued.session)).or_default().push(queued);
        }
        let names = store.computers()?;
        Ok(by_session.into_iter().map(|(session, all)| (session, shown(all, &names))).collect())
    }

    pub fn send(&self, store: &Store, session: &str, message: &str, command: bool, choice: &Choice) -> Res<i64> {
        let enqueue = if command { messaging::enqueue_command } else { messaging::enqueue_with };
        let id = enqueue(store, bare(session), message, choice)?;
        self.wake();
        Ok(id)
    }

    /// Lets a paused queue go on.
    pub fn go_on(&self, store: &Store, session: &str) -> Res<()> {
        messaging::go_on(store, bare(session))?;
        self.wake();
        Ok(())
    }

    /// Sends a failed follow-up again as it was written, which the window never sees if it holds a secret.
    pub fn send_again(&self, store: &Store, session: &str, id: i64) -> Res<()> {
        messaging::send_again(store, bare(session), id)?;
        self.wake();
        Ok(())
    }

    pub fn reword(&self, store: &Store, session: &str, id: i64, was: &str, message: &str, command: bool) -> Res<()> {
        messaging::reword(store, bare(session), id, was, message, command)?;
        self.wake();
        Ok(())
    }

    pub fn send_now(&self, store: &Store, session: &str, id: i64) -> Res<()> {
        messaging::send_now(store, bare(session), id)?;
        self.wake();
        Ok(())
    }

    pub fn hold_followup(&self, store: &Store, session: &str, id: i64, held: bool) -> Res<()> {
        messaging::hold(store, bare(session), id, held)?;
        if !held {
            self.wake();
        }
        Ok(())
    }

    pub fn remove_followup(&self, store: &Store, session: &str, id: i64) -> Res<()> {
        messaging::remove(store, bare(session), id)?;
        self.wake();
        Ok(())
    }

    /// Starts a task in a folder that the person at this computer chose, or that was made for it, and returns its session's id.
    pub fn start_in(
        &self,
        folders: &Folders,
        agent: Agent,
        account: Option<&messaging::Account>,
        folder: &Path,
        task: &str,
        choice: &Choice,
    ) -> Res<String> {
        // Its own connection, because the agent can take half a minute.
        let store = Store::open(&folders.graph())?;
        let id = messaging::start_in(&store, &folders.homes(), agent, folder, account, task, choice)?;
        self.wake();
        Ok(format!("session:{id}"))
    }

    /// Goes on from a session of this computer, or from one message of it, in a new one, and returns its id.
    pub fn fork(
        &self,
        folders: &Folders,
        store: &Store,
        agent: Agent,
        session: &str,
        at: Option<&str>,
        task: &str,
    ) -> Res<String> {
        let id = match at {
            Some(at) => messaging::fork_at(store, &folders.homes(), bare(session), at, task)?,
            None => messaging::fork(store, &folders.homes(), agent, bare(session), task)?,
        };
        self.wake();
        Ok(format!("session:{id}"))
    }

    /// Goes on with other words in place of a message, and returns the id of the session that does.
    pub fn edit(
        &self,
        folders: &Folders,
        store: &Store,
        session: &str,
        at: &str,
        text: &str,
        choice: &Choice,
    ) -> Res<String> {
        let id = messaging::edit(store, &folders.homes(), bare(session), at, text, choice)?;
        self.wake();
        Ok(format!("session:{id}"))
    }
}

/// Leaves out what was delivered, and a failure that was sent again since.
/// `names` is what `Store::computers` returns.
fn shown(mut all: Vec<messaging::Queued>, names: &HashMap<i64, (String, String)>) -> Vec<Followup> {
    let again: HashSet<i64> = all.iter().filter_map(|q| q.again).collect();
    all.retain(|q| !(q.status.starts_with("failed") && again.contains(&q.id)));
    all.into_iter().filter_map(|q| followup(q, names)).collect()
}

/// Who sent something, for a person to read. The id of an agent session tells them nothing, and there is little room.
pub fn sender(name: &str) -> String {
    let name = secrets::clean(name).to_string();
    name.split_once(" (session:").map_or(name.clone(), |(title, _)| format!("{} (session)", clip(title, 40)))
}

fn followup(q: messaging::Queued, names: &HashMap<i64, (String, String)>) -> Option<Followup> {
    if q.status == "sent" {
        return None;
    }
    let failed = q.status.strip_prefix("failed").map(|why| secrets::clean(why.trim_start_matches(':').trim()));
    let (from, words) = q.from().map_or((None, q.text.as_str()), |(name, words)| (Some(sender(name)), words));
    // The lines of its pictures stay for the person who edits it, and the window shows none of them.
    let text = pictures::cleaned(words);
    let (unsure, hidden) = (failed.as_deref().is_some_and(messaging::unsure), text != words);
    let editable = !q.theirs && !q.sending && !q.there && failed.is_none() && !hidden;
    let way = if q.there {
        Way::There
    } else if q.sending {
        Way::Leaving
    } else {
        Way::Here
    };
    let to = q.computer.map(|computer| {
        (names.values().find(|(id, _)| *id == computer).map_or(String::new(), |(_, name)| name.clone()), way)
    });
    Some(Followup {
        id: q.id,
        text,
        from,
        failed,
        unsure,
        sending: q.sending,
        given: q.given,
        hidden,
        editable,
        to,
        at: q.at,
        until: q.until,
    })
}

/// The graph's id for a session, without its prefix, is the agent's own id.
fn bare(session: &str) -> &str {
    session.strip_prefix("session:").unwrap_or(session)
}

/// Runs one part of the work until its sender is dropped, and starts it again when it fails.
fn keep(name: &'static str, work: impl Fn(&Receiver<()>) -> Res<()> + Send + 'static) -> (Sender<()>, JoinHandle<()>) {
    let (wake, woken) = channel();
    let thread = spawn(move || {
        while let Err(e) = safely(|| work(&woken)) {
            eprintln!("agentmind: {name} stopped, trying again: {e}");
            if !wait(&woken, PAUSE) {
                return;
            }
        }
    });
    (wake, thread)
}

/// Turns a panic into an error, so it ends only what caused it.
fn safely<T>(work: impl FnOnce() -> Res<T>) -> Res<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err("an unexpected problem in AgentMind".into()))
}

/// Returns early when woken, and false when the engine stops.
pub fn wait(woken: &Receiver<()>, pause: Duration) -> bool {
    let goes_on = woken.recv_timeout(pause) != Err(RecvTimeoutError::Disconnected);
    woken.try_iter().for_each(drop);
    goes_on
}

/// The graph holds conversations, so only this user may open the folder.
fn create_private(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

#[cfg(test)]
mod tests;
