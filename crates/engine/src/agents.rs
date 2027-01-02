//! The background work, in parts that fail separately.

mod folders;
mod read;
mod rounds;

pub use folders::Folders;

use crate::app::{Followup, Way};
use crate::awake;
use crate::error::Res;
use crate::graph::{Agent, LiveMap};
use crate::import::{self, Reading};
#[cfg(test)]
use crate::keeper::Fact;
use crate::keeper::Keeper;
use crate::team::Others;
use crate::wanted::{Starts, look_for};
use agentmind::live::Doing;
use agentmind::models::Choice;
use agentmind::store::{Store, clip, held};
use agentmind::team::teller;
use agentmind::turns;
use agentmind::{pictures, secrets, steps};
use agentmind_messaging as messaging;
use agentmind_messaging::facts::GoesOn;
#[cfg(test)]
use agentmind_messaging::facts::Source;
#[cfg(test)]
use agentmind_sync::LiveSession;
use read::read;
use rounds::{deliver, notice, tend, watch};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, sleep, spawn};
use std::time::{Duration, Instant};

pub const PAUSE: Duration = Duration::from_secs(3);
/// Between two looks at the transcripts, and between two questions to an agent that answers at once. The window shows
/// within a second what a session does.
const LOOK: Duration = Duration::from_millis(600);
/// The same for a computer on which a look takes long.
const SELDOM: Duration = Duration::from_millis(1500);
/// While an agent works, which somebody may be watching here or on another computer.
const SOON: Duration = Duration::from_millis(500);
/// Between two looks at the queue while something is in it: the Claude Code mod takes a follow-up without telling. And
/// between two looks at what our own programs and the mod say, which costs next to nothing.
const QUICK: Duration = Duration::from_millis(200);
/// How long sub-agents are read before the sessions get another turn.
const LONG: Duration = Duration::from_secs(10);
/// Longer than an agent may take to accept a follow-up.
const LONGEST_STOP: Duration = Duration::from_secs(35);
/// How long a session that was started here is looked for apart from the reader. Afterwards the reader finds it.
const FIRST_WORDS: Duration = Duration::from_secs(60);
/// The sub-agents of one session of which another device hears what they do.
const MOST_HELPERS: usize = 100;

#[derive(Default)]
pub struct Agents {
    pub keeper: Arc<Keeper>,
    goes_on: Mutex<HashMap<&'static str, Result<bool, messaging::Blocked>>>,
    starts: Mutex<HashMap<&'static str, bool>>,
    vscode: AtomicBool,
    caught_up: AtomicBool,
    reading: Mutex<Reading>,
    /// A message wakes a part. Dropping the sender ends it.
    parts: Mutex<Vec<Running>>,
    doing: Mutex<HashMap<String, Doing>>,
    awake: AtomicBool,
    /// The computer is kept awake now.
    holds: AtomicBool,
    /// None when the person does not want that.
    after_reset: Mutex<Option<i64>>,
    /// The wishes that a person edits now, or starts as a new task. The list waits for them meanwhile.
    pub held_wishes: Mutex<HashSet<String>>,
    /// By the agent's own id, when each has credit again.
    resumes: Mutex<BTreeMap<String, i64>>,
    /// Puts away the tasks that are over, see `App::put_away_finished`. Set once there is an `App`.
    pub finished: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
}

struct Running {
    part: Part,
    wake: Sender<()>,
    thread: JoinHandle<()>,
}

/// Every agent has two parts of its own, so that one that is slow or silent holds up no other.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Watch(Agent),
    Send(Agent),
    Queue,
    Read,
    Notice,
    Team,
    Awake,
    Approvals,
}

impl Agents {
    pub fn start(self: &Arc<Self>, folders: &Folders, team: &Arc<Others>, changed: impl Fn() + Clone + Send + 'static) {
        let (tell, others) = (changed.clone(), team.clone());
        let tell_all = move || {
            tell();
            others.tell();
        };
        self.keeper.tells(tell_all.clone());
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
        let (heard, noticed, say) = (worked.clone(), folders.data.clone(), tell.clone());
        add(Part::Notice, keep("noticing what programs say", move |woken| notice(&noticed, &heard, &say, woken)));
        add(Part::Read, keep("reading sessions", move |woken| read(&f, &agents, &worked, &tell, woken)));
        let (f, agents, tell, others) = (folders.clone(), self.clone(), changed.clone(), team.clone());
        add(Part::Queue, keep("keeping the queue", move |woken| tend(&f, &agents, &tell, &|| others.tell(), woken)));
        let (f, agents, others, team) = (folders.clone(), self.clone(), team.clone(), team.clone());
        add(Part::Team, keep("team sync", move |woken| team.run(&f, &agents, &changed, woken)));
        let starts = Starts { folders: folders.clone(), agents: self.clone(), team: others };
        add(Part::Approvals, keep("starting what agents want", move |woken| look_for(&starts, woken)));
        let agents = self.clone();
        add(Part::Awake, keep("keeping this computer awake", move |woken| awake::run(&agents, woken)));
    }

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

    pub fn read_now(&self) {
        self.wake_parts(&[Part::Read]);
    }

    pub fn doing(&self, sub_agent: &str) -> Option<Doing> {
        held(&self.doing).get(sub_agent).cloned()
    }

    /// For the other devices: what each sub-agent of a session does, by its id without `subagent:`.
    pub fn helpers(&self, session: &str) -> Vec<(String, Doing)> {
        let lead = format!("{session}/");
        let of = |(id, doing): (&String, &Doing)| {
            let id = id.strip_prefix("subagent:").filter(|id| id.starts_with(&lead))?;
            Some((id.to_string(), doing.clone()))
        };
        let mut all: Vec<_> = held(&self.doing).iter().filter_map(of).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all.truncate(MOST_HELPERS);
        all
    }

    /// A session that was started or continued here comes into the graph by itself, whatever the reader is busy with.
    /// `session` is without `session:`.
    pub fn started(&self, folders: &Folders, session: &str) {
        self.wake();
        let (folders, session) = (folders.clone(), session.to_string());
        spawn(move || {
            let Ok(mut store) = Store::open(&folders.graph()) else { return };
            let (mut reader, begun, node) = (folders.reader(), Instant::now(), format!("session:{session}"));
            let known = "SELECT EXISTS (SELECT 1 FROM node WHERE id = ?1)";
            while begun.elapsed() < FIRST_WORDS {
                let _ = safely(|| Ok(reader.session(&mut store, &folders.transcripts(), &session)?));
                if store.conn.query_row(known, [&node], |r| r.get(0)).unwrap_or(false) {
                    return;
                }
                sleep(SOON);
            }
        });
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

    /// The agent's own list may say it much later.
    pub fn turned(&self, agent: Agent) {
        self.wake_parts(&[Part::Watch(agent), Part::Send(agent)]);
    }

    /// Whether an agent that did something is asked at once what its sessions do. Each question starts Claude Code's
    /// program, and a line in a transcript says nothing new while one is known to work: `watch` asks every few seconds then.
    fn asks(&self, agent: Agent, signed: bool) -> bool {
        !messaging::facts::asks_a_program(agent) || signed || !self.works(agent)
    }

    fn works(&self, agent: Agent) -> bool {
        self.keeper.live().values().any(|open| open.agent == agent.name() && open.busy == Some(true))
    }

    pub fn caught_up(&self) -> bool {
        self.caught_up.load(Ordering::Relaxed)
    }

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

    /// Without `Import::agents`, which are in the graph. Only looks at what is in memory.
    pub fn import(&self) -> import::Import {
        let reading = held(&self.reading);
        import::Import {
            agents: Vec::new(),
            reading: reading.asked || reading.before.is_some() || !self.caught_up(),
            progress: reading.progress,
            found: reading.found,
            unread: import::unread(&reading.failed),
            ask: None,
        }
    }

    /// What the last look found of each agent, from the names of the files.
    pub fn found(&self) -> Vec<(Agent, import::Found)> {
        held(&self.reading).here.clone()
    }

    #[cfg(test)]
    pub fn set_open(&self, session: &str, open: LiveSession) {
        let fact = Fact { from: Source::List, age: 0, says: open };
        self.keeper.hear(Agent::Claude, [(session.into(), vec![fact])].into(), Instant::now(), false);
    }

    #[cfg(all(test, target_os = "macos"))]
    pub fn set_resumes(&self, resumes: BTreeMap<String, i64>) {
        *held(&self.resumes) = resumes;
    }

    fn does(&self, store: &Store, session: &str) -> messaging::Does {
        let id = format!("session:{session}");
        match self.keeper.open(&id) {
            Some(open) if open.works() => messaging::Does::Works,
            Some(open) if open.busy == Some(false) => messaging::Does::Rests,
            Some(_) => messaging::Does::Unknown,
            None => {
                let path = steps::transcript(&store.conn, &id).ok().and_then(|(path, _)| path);
                match path.map(|path| Agent::of_source(&path)) {
                    Some(agent) if !self.keeper.silent().contains_key(agent.name()) => messaging::Does::Closed,
                    _ => messaging::Does::Unknown,
                }
            }
        }
    }

    /// Whether nobody can say now what a session does that no answer names as open.
    pub fn unknown(&self, store: &Store, session: &str) -> bool {
        self.does(store, session) == messaging::Does::Unknown
    }

    /// Whether a session of this device takes a message now, or begins again with one.
    pub fn takes(&self, store: &Store, session: &str) -> Res<bool> {
        let node = format!("session:{session}");
        if let Some(open) = self.keeper.open(&node) {
            return Ok(open.can_send);
        }
        let Some(path) = steps::transcript(&store.conn, &node)?.0 else { return Ok(false) };
        let agent = Agent::of_source(&path);
        if messaging::facts::takes_nothing(agent) || store.never_goes_on(&node)?.is_some() {
            return Ok(false);
        }
        Ok(match messaging::facts::way_on(agent, messaging::runs_itself(store, session)?) {
            GoesOn::Alone(_) => messaging::starts_again(store, session)?,
            GoesOn::Together(_) => self.goes_on(agent) == Some(Ok(true)),
        })
    }

    /// The sessions here whose follow-ups wait although the session is free. `live` is what `Keeper::live` returned.
    pub fn paused(&self, store: &Store, live: &LiveMap) -> Res<HashMap<String, turns::Pause>> {
        let all = turns::paused(&store.conn)?.into_iter().map(|(session, pause)| (format!("session:{session}"), pause));
        Ok(all
            .filter(|(session, pause)| match live.get(session) {
                Some(open) => open.busy != Some(true) && (!pause.over || messaging::facts::stays_stopped(&open.agent)),
                None => !pause.over,
            })
            .collect())
    }

    pub fn stays_awake(&self) -> bool {
        self.awake.load(Ordering::Relaxed)
    }

    pub fn holds_awake(&self) -> bool {
        self.holds.load(Ordering::Relaxed)
    }

    pub(crate) fn held_awake(&self, holds: bool) {
        self.holds.store(holds, Ordering::Relaxed);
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

    /// Whether a session that no answer names as open can be open all the same: its agent was not asked yet, or is silent and
    /// had it open before. An engine that was not started asks nobody.
    pub fn may_be_open(&self, agent: Agent, session: &str) -> bool {
        let asks = !held(&self.parts).is_empty();
        let silent = self.keeper.silent();
        silent.get(agent.name()).is_some_and(|last| last.as_ref().map_or(asks, |last| last.contains_key(session)))
    }

    /// Whether a session that another program has open can go on here at all.
    pub fn moves(&self, agent: Option<Agent>) -> bool {
        agent.and_then(|agent| self.goes_on(agent)) == Some(Ok(true))
    }

    /// None while nobody has asked the agent, which is no "no".
    pub fn goes_on(&self, agent: Agent) -> Option<Result<bool, messaging::Blocked>> {
        held(&self.goes_on).get(agent.name()).copied()
    }

    #[cfg(test)]
    pub fn set_goes_on(&self, agent: Agent, goes_on: Result<bool, messaging::Blocked>) {
        held(&self.goes_on).insert(agent.name(), goes_on);
    }

    /// As far as they were asked.
    pub fn starts(&self) -> Vec<Agent> {
        let known = held(&self.starts);
        messaging::ASKED.into_iter().filter(|agent| known.get(agent.name()) == Some(&true)).collect()
    }

    /// False also where nobody has asked yet.
    pub fn is_missing(&self, agent: Agent) -> bool {
        held(&self.starts).get(agent.name()) == Some(&false)
    }

    /// Says whether that is new.
    pub fn note_start(&self, agent: Agent, starts: bool) -> bool {
        held(&self.starts).insert(agent.name(), starts) != Some(starts)
    }

    /// Also those that failed and were not sent again since.
    pub fn queue(&self, store: &Store, session: &str) -> Res<Vec<Followup>> {
        Ok(self.queue_and_sent(store, session)?.0)
    }

    /// From one read, so that no row can be missing in both while it goes from one to the other.
    pub fn queue_and_sent(&self, store: &Store, session: &str) -> Res<(Vec<Followup>, Vec<i64>)> {
        let all = messaging::queued(store, bare(session))?;
        let sent = all.iter().filter(|q| q.status == "sent").map(|q| q.id).collect();
        Ok((shown(all, &store.computers()?), sent))
    }

    pub fn queues(&self, store: &Store) -> Res<HashMap<String, Vec<Followup>>> {
        let mut by_session: HashMap<String, Vec<messaging::Queued>> = HashMap::new();
        for queued in messaging::all_queued(store)? {
            by_session.entry(format!("session:{}", queued.session)).or_default().push(queued);
        }
        let names = store.computers()?;
        Ok(by_session.into_iter().map(|(session, all)| (session, shown(all, &names))).collect())
    }

    /// The person at this computer chose the folder, or it was made for the task.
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
        let id = messaging::start_typed(&store, &folders.homes(), agent, folder, account, task, choice)?;
        self.started(folders, &id);
        Ok(format!("session:{id}"))
    }
}

fn shown(mut all: Vec<messaging::Queued>, names: &HashMap<i64, (String, String)>) -> Vec<Followup> {
    let again: HashSet<i64> = all.iter().filter_map(|q| q.again).collect();
    all.retain(|q| !(q.status.starts_with("failed") && again.contains(&q.id)));
    all.into_iter().filter_map(|q| followup(q, names)).collect()
}

/// The id of an agent session tells a person nothing, and there is little room.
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
    // Only a session has an id or is named as one: a teammate's message stays the person's (ADR 0036, issue 118).
    let by = q.from().map(|(name, _)| name).filter(|name| teller(name).is_some()).map(secrets::clean);
    // The lines of its pictures stay for the person who edits it, and the window shows none of them.
    let text = pictures::cleaned(words);
    let (unsure, hidden) = (failed.as_deref().is_some_and(messaging::unsure), pictures::hides(words));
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
        by,
        failed,
        unsure,
        sending: q.sending,
        given: q.given,
        hidden,
        editable,
        choice: q.choice,
        to,
        at: q.at,
        until: q.until,
        key: q.key,
    })
}

pub(crate) fn bare(session: &str) -> &str {
    session.strip_prefix("session:").unwrap_or(session)
}

/// Until its sender is dropped. Starts it again when it fails.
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

/// It ends only what caused it.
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
