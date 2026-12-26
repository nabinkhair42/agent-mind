//! The background work, in parts that fail separately: reading transcripts, watching agents, delivering follow-ups and
//! keeping in touch with the team.

mod folders;

pub use folders::Folders;

use crate::app::{Followup, Way};
use crate::awake;
use crate::graph::{Agent, LiveMap};
use crate::import::{self, Failed, RETRY, Reading};
use crate::live::wants;
use crate::team::Others;
use agentmind::live::Doing;
use agentmind::models::Choice;
use agentmind::opencode::{Database, Session};
use agentmind::{pictures, secrets};
use agentmind::store::{Store, clip, held};
use agentmind::turns;
use agentmind::usage;
use agentmind_messaging as messaging;
use agentmind_sync::LiveSession;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::error::Error;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, sleep, spawn};
use std::time::{Duration, Instant};

pub type Res<T> = Result<T, Box<dyn Error>>;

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

type Running = (Part, Sender<()>, JoinHandle<()>);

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
        let mut add = |part, (wake, thread)| parts.push((part, wake, thread));
        for agent in messaging::ASKED {
            let (f, agents, tell) = (folders.clone(), self.clone(), tell_all.clone());
            add(Part::Watch(agent), keep("watching an agent", move |woken| watch(agent, &f, &agents, &tell, woken)));
            let (f, agents) = (folders.clone(), self.clone());
            add(Part::Send(agent), keep("sending follow-ups", move |woken| deliver(agent, &f, &agents, woken)));
        }
        let (f, agents, tell) = (folders.clone(), self.clone(), tell_all);
        let worked = move |who: &[Agent]| {
            who.iter().for_each(|agent| agents.wake_parts(&[Part::Watch(*agent), Part::Send(*agent)]));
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
        let threads: Vec<_> = parts.into_iter().filter(|(part, ..)| !matches!(part, Part::Watch(_))).map(|(.., thread)| thread).collect();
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
        for (_, wake, _) in held(&self.parts).iter() {
            let _ = wake.send(());
        }
    }

    fn wake_parts(&self, these: &[Part]) {
        for (_, wake, _) in held(&self.parts).iter().filter(|(part, ..)| these.contains(part)) {
            let _ = wake.send(());
        }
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

    /// Takes in what an agent answered, or that it did not. Returns whether that is new.
    fn hear(&self, agent: Agent, answer: Option<LiveMap>) -> bool {
        let mut all = held(&self.said);
        let before = all.get(agent.name());
        let now = match answer {
            Some(live) => Said { live, known: true, silent: false },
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

    /// Whether the finished sessions of an agent here go on with a follow-up, or why it cannot do that yet. False while
    /// nobody has asked it.
    pub fn goes_on(&self, agent: Agent) -> Result<bool, messaging::Blocked> {
        held(&self.goes_on).get(agent.name()).copied().unwrap_or(Ok(false))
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
    pub fn start_in(&self, folders: &Folders, agent: Agent, folder: &Path, task: &str, choice: &Choice) -> Res<String> {
        let id = messaging::start_in(&folders.homes(), agent, folder, task, choice)?;
        self.wake();
        Ok(format!("session:{id}"))
    }

    /// Goes on from a session of this computer, or from one message of it, in a new one, and returns its id.
    pub fn fork(&self, folders: &Folders, store: &Store, agent: Agent, session: &str, at: Option<&str>, task: &str) -> Res<String> {
        let id = match at {
            Some(at) => messaging::fork_at(store, &folders.homes(), bare(session), at, task)?,
            None => messaging::fork(store, &folders.homes(), agent, bare(session), task)?,
        };
        self.wake();
        Ok(format!("session:{id}"))
    }

    /// Goes on with other words in place of a message, and returns the id of the session that does.
    pub fn edit(&self, folders: &Folders, store: &Store, session: &str, at: &str, text: &str, choice: &Choice) -> Res<String> {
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
    let way = if q.there { Way::There } else if q.sending { Way::Leaving } else { Way::Here };
    let to = q.computer.map(|computer| (names.values().find(|(id, _)| *id == computer).map_or(String::new(), |(_, name)| name.clone()), way));
    Some(Followup { id: q.id, text, from, failed, unsure, sending: q.sending, given: q.given, hidden, editable, to, at: q.at, until: q.until })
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

/// One thing to read. Sessions are separate too, so that the engine can stop or let others write between them.
enum Source<'a> {
    File(Agent),
    Session(&'a Database, &'a Session),
}

/// `worked` hears which agents did something.
fn read(folders: &Folders, agents: &Agents, worked: &impl Fn(&[Agent]), changed: &impl Fn(), woken: &Receiver<()>) -> Res<()> {
    let mut store = Store::open(&folders.graph())?;
    let (mut ingester, mut new) = (folders.reader(), HashSet::new());
    if let Err(e) = safely(|| ingester.move_quiet(&mut store)) {
        eprintln!("agentmind: sessions stay under the old names of their projects until the next start: {e}");
        ingester = folders.reader();
    }
    let (mut ask_opencode, mut seen) = (Instant::now(), messaging::signs(&folders.data));
    // When to count more tokens of old sessions. None when all are counted.
    let (mut count_at, mut unread) = (Some(Instant::now()), HashSet::new());
    loop {
        let (mut updated, mut last) = (Vec::new(), Instant::now());
        if held(&agents.reading).asked {
            let before = import::sessions(&store.conn)?;
            import::forget_looks(&store.conn)?;
            ingester = folders.reader(); // It remembers the same in memory.
            ask_opencode = last;
            let mut reading = held(&agents.reading);
            (reading.asked, reading.before) = (false, Some(before));
            reading.failed.values_mut().for_each(|failed| failed.tried = None);
        }
        let (mut opencode, db) = (None, folders.opencode.join("opencode.db"));
        if ask_opencode <= last {
            // Version 1 has no quick way to say what changed: with 3,000 sessions it takes a fifth of a second.
            let rest = match safely(|| Database::open(&db)) {
                Ok(open) => {
                    let there: HashSet<PathBuf> = open.iter().flat_map(|open| &open.sessions).map(|s| db.join(&s.id)).collect();
                    held(&agents.reading).failed.retain(|path, _| there.contains(path) || !path.starts_with(&db));
                    opencode = open;
                    // While somebody works with it, what it does matters more.
                    let open = held(&agents.said).get(Agent::OpenCode.name()).is_some_and(|said| !said.live.is_empty());
                    (last.elapsed() * if open { 10 } else { 100 }).min(10 * PAUSE)
                }
                Err(e) => {
                    eprintln!("agentmind: skipped OpenCode's database: {e}");
                    held(&agents.reading).failed.insert(db.clone(), Failed::new(&db, "Its database cannot be read."));
                    RETRY
                }
            };
            ask_opencode = Instant::now() + rest;
        }
        // Claude Code keeps sub-agents in a folder of this name. They come last, because there can be thousands, and after
        // an update all of them are read again.
        let helper = |path: &Path| path.iter().any(|part| part == "subagents");
        let files = folders.transcripts().into_iter().map(|(agent, path)| (path, Source::File(agent)));
        let (helpers, files): (Vec<_>, Vec<_>) = files.partition(|(path, _)| helper(path));
        let (begun, mut more) = (Instant::now(), false);
        let (mut checked, all) = (0, files.len() + helpers.len());
        {
            let mut reading = held(&agents.reading);
            if !reading.failed.is_empty() {
                // Those that were deleted. OpenCode's sessions are in no file, and not looked at each time.
                let there: HashSet<&Path> = files.iter().chain(&helpers).map(|(path, _)| path.as_path()).collect();
                reading.failed.retain(|path, _| there.contains(path.as_path()) || path.starts_with(&folders.opencode));
            }
            reading.progress = (reading.before.is_some() || !agents.caught_up()).then(|| (reading.progress.map_or(0, |(checked, _)| checked.min(all)), all));
        }
        let sessions = opencode.iter().flat_map(|open| open.sessions.iter().map(|s| (db.join(&s.id), Source::Session(open, s))));
        for (path, source) in files.into_iter().chain(sessions).chain(helpers) {
            if woken.try_recv() == Err(TryRecvError::Disconnected) {
                return Ok(());
            }
            let (agent, file) = match source {
                Source::File(agent) => (agent, true),
                Source::Session(..) => (Agent::OpenCode, false),
            };
            checked += file as usize;
            {
                let mut reading = held(&agents.reading);
                if let Some((shown, _)) = &mut reading.progress {
                    // After a break for the open sessions it begins again, and soon gets to where it was.
                    *shown = checked.max(*shown);
                }
                if reading.failed.get(&path).is_some_and(|failed| failed.waits(&path)) {
                    continue;
                }
            }
            let done = safely(|| {
                Ok(match source {
                    Source::File(agent) => ingester.file(&mut store, agent, &path),
                    Source::Session(open, session) => open.read(&mut ingester, &mut store, session),
                })
            });
            if done.is_err() {
                ingester = folders.reader(); // It may be left half changed by the panic.
            }
            match done.and_then(|done| done) {
                Ok(some) => {
                    held(&agents.reading).failed.remove(&path);
                    if some {
                        new.insert(agent.name());
                    }
                    if some && !updated.contains(&agent) {
                        updated.push(agent);
                    }
                    // What open sessions say must not wait for all of them.
                    more = some && helper(&path) && begun.elapsed() > LONG;
                }
                Err(e) => {
                    eprintln!("agentmind: skipped {:?}: {e}", path.file_name().unwrap_or_default());
                    if let Some(why) = import::why(&*e) {
                        let failed = Failed::new(&path, why);
                        held(&agents.reading).failed.insert(path, failed);
                    }
                }
            }
            // The first scan can take minutes. SQLite looks every 100 ms whether it can write, so this lets others in.
            if last.elapsed() > Duration::from_secs(1) {
                import::note(&store.conn, &mut new)?;
                sleep(Duration::from_millis(110));
                last = Instant::now();
            }
            if more {
                break;
            }
        }
        import::note(&store.conn, &mut new)?;
        let looked = begun.elapsed();
        let found = if !more && held(&agents.reading).before.is_some() { Some(import::sessions(&store.conn)?) } else { None };
        let first = !more && !agents.caught_up.swap(true, Ordering::Relaxed);
        if !more {
            let mut reading = held(&agents.reading);
            reading.progress = None;
            if let Some((now, before)) = found.zip(reading.before.take()) {
                reading.found = Some(now.saturating_sub(before));
            }
        }
        *held(&agents.doing) = ingester.doing();
        if !updated.is_empty() || first {
            changed();
        }
        let signs = messaging::signs(&folders.data);
        if std::mem::replace(&mut seen, signs) != signs {
            updated.push(Agent::Claude);
        }
        if !updated.is_empty() || first {
            worked(if first { &messaging::ASKED } else { &updated });
        }
        // After all else, and a little each time, so that what happens now is still read at once.
        let due = |at: Option<Instant>| at.is_some_and(|at| at <= Instant::now());
        if !more && due(count_at) {
            count_at = match safely(|| usage::fill(&mut store, Duration::from_secs(1), &mut unread)) {
                Ok(true) => count_at,
                Ok(false) if unread.is_empty() => None,
                Ok(false) => {
                    unread.clear();
                    Some(Instant::now() + RETRY)
                }
                Err(e) => {
                    eprintln!("agentmind: could not count the tokens of old sessions: {e}");
                    None
                }
            };
        }
        let works = held(&agents.said).values().any(|said| said.known && said.live.values().any(|open| open.busy == Some(true)));
        // One that just took a follow-up may not say yet that it works.
        let works = works || messaging::standing(&store)?.iter().any(|(status, ..)| matches!(status.as_str(), "sending" | "given"));
        // With very many transcripts a look takes longer, and must not become all that this computer does.
        let rest = if works { SOON.max(looked * 10).min(LOOK) } else { LOOK };
        if !more && !wait(woken, if due(count_at) { Duration::from_millis(110) } else { rest }) {
            return Ok(());
        }
    }
}

/// Asks an agent again when one of its sessions did something, or when the mod in one says so. Otherwise it rests a
/// hundred times as long as the agent took to answer, because a question can start its whole program.
fn watch(agent: Agent, folders: &Folders, agents: &Agents, changed: &impl Fn(), woken: &Receiver<()>) -> Res<()> {
    let store = Store::open(&folders.graph())?;
    loop {
        let asked = Instant::now();
        let answer = safely(|| messaging::live_sessions(&store, &folders.homes(), agent));
        if let Ok(open) = &answer {
            safely(|| messaging::note_sizes(&store, &folders.homes(), agent, open)).unwrap_or_else(|e| eprintln!("agentmind: no size of a context window: {e}"));
        }
        if agent == Agent::Copilot {
            let runs = messaging::vscode_runs(&folders.homes());
            if agents.vscode.swap(runs, Ordering::Relaxed) != runs {
                changed();
            }
        }
        let rest = asked.elapsed() * if answer.is_ok() { 100 } else { 1 };
        let answer = answer.map(|sessions| {
            let named = |s: messaging::LiveSession| (format!("session:{}", s.session), shared(s));
            let mut live: LiveMap = sessions.into_iter().map(named).collect();
            for (id, open) in &mut live {
                if open.needs_you.as_deref() == Some("It needs your permission to continue.") {
                    open.needs_you = wants(&store.conn, id).or(open.needs_you.take());
                }
            }
            live
        });
        if agents.hear(agent, answer.ok()) {
            changed();
            // One of its sessions may be free now.
            agents.wake_parts(&[Part::Send(agent)]);
        }
        // Afterwards, because an agent that does not answer takes ten seconds.
        let now = messaging::goes_on(agent);
        if held(&agents.goes_on).insert(agent.name(), now) != Some(now) {
            changed();
        }
        // These two answer slowly each time, and no other computer asks for them.
        if !matches!(agent, Agent::Claude | Agent::Codex) && agents.note_start(agent, messaging::can_start(&folders.homes(), agent)) {
            changed();
        }
        if !wait(woken, rest.clamp(PAUSE, 10 * PAUSE)) {
            return Ok(());
        }
    }
}

/// In the form that also travels between computers.
fn shared(s: messaging::LiveSession) -> LiveSession {
    let (agent, blocked) = (s.agent.name().into(), s.blocked.map(|b| b.to_string()));
    LiveSession { agent, session: s.session, busy: s.busy, started_at: s.started_at, needs_you: s.needs_you, can_send: s.can_send, blocked, paused: None, joins: s.joins, does: Default::default() }
}

fn deliver(agent: Agent, folders: &Folders, agents: &Agents, woken: &Receiver<()>) -> Res<()> {
    let store = Store::open(&folders.graph())?;
    loop {
        let before = store.conn.total_changes();
        messaging::deliver(&store, &folders.homes(), agent)?;
        if store.conn.total_changes() != before {
            agents.wake_parts(&[Part::Queue]);
        }
        if !wait(woken, PAUSE) {
            return Ok(());
        }
    }
}

/// `answered` says that a teammate who sent a follow-up here can hear more about it.
fn tend(folders: &Folders, agents: &Agents, changed: &impl Fn(), answered: &impl Fn(), woken: &Receiver<()>) -> Res<()> {
    let store = Store::open(&folders.graph())?;
    let (mut seen, mut theirs, mut queue) = ((0, 0), (0, 0, 0), Vec::new());
    loop {
        messaging::tend(&store)?;
        let before = std::mem::replace(&mut queue, messaging::standing(&store)?);
        if before != queue {
            agents.read_now(); // What an agent took stands in its transcript soon.
        }
        // Before the first reading, one that went on meanwhile still looks stopped.
        let since = held(&agents.after_reset).filter(|_| agents.caught_up());
        let resumes = since.map(|since| messaging::go_on_after_reset(&store, since)).transpose()?.unwrap_or_default();
        let before = std::mem::replace(&mut *held(&agents.resumes), resumes.clone());
        if before != resumes {
            changed();
        }
        // Moves on when this connection or any other, such as the Claude Code mod's, writes to the graph.
        let now = (store.conn.total_changes(), written(&store)?);
        if std::mem::replace(&mut seen, now) != now {
            changed();
            // Not for every write: a sync writes too, and would bring about the next one.
            let now = messaging::from_teammates(&store)?;
            if std::mem::replace(&mut theirs, now) != now {
                answered();
            }
        }
        if !rest(&store, &queue, now.1, woken)? {
            return Ok(());
        }
    }
}

/// Another number after each write of another connection.
fn written(store: &Store) -> Res<i64> {
    Ok(store.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?)
}

/// Waits like `wait`, and also ends when somebody changed the `queue`, as it was when the graph had this `version`.
fn rest(store: &Store, queue: &[(String, i64, i64)], mut version: i64, woken: &Receiver<()>) -> Res<bool> {
    if !queue.iter().any(|(status, ..)| matches!(status.as_str(), "waiting" | "sending" | "given")) {
        return Ok(wait(woken, PAUSE));
    }
    let begun = Instant::now();
    while begun.elapsed() < PAUSE {
        match woken.recv_timeout(QUICK) {
            Ok(()) => {
                woken.try_iter().for_each(drop);
                break;
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(false),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = written(store)?;
        if std::mem::replace(&mut version, now) != now && messaging::standing(store)? != queue {
            break;
        }
    }
    Ok(true)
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
