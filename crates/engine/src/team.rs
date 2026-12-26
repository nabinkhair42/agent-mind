//! The other computers of the team: asks them about their sessions, and answers what they ask about this one's.

use crate::agents::{Agents, Folders, PAUSE, Res, wait};
use crate::app::{self, Reply, text};
use crate::files;
use crate::graph;
use crate::states::{Works, note_states};
use agentmind::attached::{self, Attached};
use agentmind::models::{Choice, Model};
use agentmind::modes::Modes;
use agentmind::pictures;
use agentmind::secrets::clean;
use agentmind::store::{Store, held};
use agentmind::team::Peer;
use agentmind::steps::{Output, Step, record, stretch};
use agentmind::usage::{self, Breakdown};
use agentmind_changes::{self as changes, Diff, FileChange, Scope};
use agentmind_messaging::{self as messaging, Agent, Outcome};
use agentmind_sync::{self as sync, Changed, Delivery, Fate, Handler, Link, Live, Near, Network, Opened, Reach, Team, Work, random_id};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::runtime::Runtime;
use tokio::sync::{Notify, Semaphore, watch};
use tokio::task::{JoinHandle, block_in_place};
use tokio::time::{sleep, timeout};

const WAIT: Duration = Duration::from_secs(5);
/// Between two looks for questions of the sessions here.
const ASKED: Duration = Duration::from_secs(1);
/// So many sessions here answer other computers at the same time. Each is an agent that starts and spends credit.
const ANSWERING: usize = 2;

pub struct Others {
    network: Network,
    running: Mutex<Option<(Arc<Runtime>, Arc<Team>)>>,
    started: Condvar,
    /// As team sync knew them a moment ago, so that nobody has to wait for it.
    near: Mutex<(Vec<Near>, Reach)>,
    /// There may be follow-ups to hand over now.
    post: Notify,
    /// `near` has news that the board does not know yet.
    news: AtomicBool,
    /// The ids of requests that may have arrived although the answer was lost. With the same id they are not done twice.
    unsure: Mutex<HashMap<[String; 3], String>>,
}

impl Others {
    pub fn new(network: Network) -> Self {
        let (running, started) = Default::default();
        Self { network, running, started, near: Mutex::default(), post: Notify::new(), news: AtomicBool::default(), unsure: Mutex::default() }
    }

    /// Keeps up the connections to the team until the engine stops.
    pub fn run(
        self: &Arc<Self>,
        folders: &Folders,
        agents: &Arc<Agents>,
        changed: &(impl Fn() + Clone + Send + 'static),
        woken: &Receiver<()>,
    ) -> Res<()> {
        let store = Arc::new(Mutex::new(Store::open(&folders.graph())?));
        let here = Here { folders: folders.clone(), store: store.clone(), agents: agents.clone(), offer: Mutex::default(), works: Works::default(), answering: Semaphore::new(ANSWERING) };
        let runtime = Arc::new(Runtime::new()?);
        let team = Team::open(&folders.data, store.clone(), here, self.network.clone());
        let news = team.changes();
        runtime.block_on(self.look(&team)).map_err(text)?;
        let syncing = runtime.spawn(team.clone().run());
        *held(&self.running) = Some((runtime.clone(), team.clone()));
        self.started.notify_all();
        let watching = runtime.spawn(self.clone().watch(team.clone(), news, changed.clone()));
        let sending = runtime.spawn(self.clone().send_all(team.clone(), store.clone(), folders.data.clone(), changed.clone()));
        let asking = runtime.spawn(self.clone().ask_all(team.clone(), Store::open(&folders.graph())?));
        let mut noted = None;
        let end = loop {
            if !wait(woken, PAUSE) {
                break Ok(());
            }
            if let Err(e) = note_states(&held(&store), agents, &self.near(), &mut noted) {
                eprintln!("agentmind: the states of the sessions were not noted: {e}");
            }
            if syncing.is_finished() || watching.is_finished() || sending.is_finished() || asking.is_finished() {
                break Err("the connection to the team ended".into());
            }
        };
        *held(&self.running) = None;
        let _ = runtime.block_on(async { timeout(WAIT, team.close()).await });
        // One that is busy with the graph would go on after the runtime is gone, and panic at its next pause.
        for task in [syncing, watching, sending, asking] {
            task.abort();
            let _ = runtime.block_on(task);
        }
        end
    }

    async fn watch(self: Arc<Self>, team: Arc<Team>, mut news: tokio::sync::watch::Receiver<()>, changed: impl Fn()) {
        let mut stored = team.stored();
        loop {
            // Another process can change the team too, so look now and then without news.
            tokio::select! {
                Ok(()) = stored.changed() => self.news.store(true, Ordering::SeqCst),
                _ = timeout(PAUSE, news.changed()) => {}
            }
            if let Err(e) = self.look(&team).await {
                eprintln!("agentmind: the team cannot be read: {e}");
            }
            if self.news.swap(false, Ordering::SeqCst) {
                changed();
            }
        }
    }

    /// Hands over the follow-ups that wait for computers which can be reached now.
    async fn send_all(self: Arc<Self>, team: Arc<Team>, store: Arc<Mutex<Store>>, data: PathBuf, changed: impl Fn() + Clone + Send + 'static) {
        let mut sending: HashMap<String, JoinHandle<()>> = HashMap::new();
        let (mut gone, mut noted) = (HashSet::new(), HashMap::new());
        loop {
            let awaited = block_in_place(|| messaging::awaited(&held(&store)).map_err(text));
            sending.retain(|_, task| !task.is_finished());
            // Also those for computers that stay away, which nothing else looks at.
            if awaited.as_ref().is_ok_and(|all| !all.is_empty()) && block_in_place(|| messaging::fail_old(&held(&store)).is_ok_and(|n| n > 0)) {
                changed();
            }
            for near in self.near().iter().filter(|near| near.link.online()) {
                block_in_place(|| note_open(&held(&store), near, &mut noted));
            }
            for computer in newly_gone(&self.near(), &mut gone) {
                if let Err(e) = block_in_place(|| never_answered(&held(&store), &computer).map_err(text)) {
                    eprintln!("agentmind: what became of some follow-ups was not saved: {e}");
                    gone.remove(&computer);
                }
            }
            // One that no longer knows this computer says so to each of them.
            for near in self.near().into_iter().filter(|near| (near.link.online() || near.link == Link::Removed) && awaited.as_ref().is_ok_and(|all| all.contains(&near.peer.id))) {
                // One after the other to each computer, and none waits for another computer.
                let send = || tokio::spawn(send_to(team.clone(), store.clone(), data.clone(), near.peer.id.clone(), changed.clone()));
                sending.entry(near.peer.id.clone()).or_insert_with(send);
            }
            if let Err(e) = awaited {
                eprintln!("agentmind: the follow-ups for other computers cannot be read: {e}");
            }
            let _ = timeout(PAUSE, self.post.notified()).await;
        }
    }

    /// Has the sessions of other computers answer what `agentmind ask` wrote down here.
    async fn ask_all(self: Arc<Self>, team: Arc<Team>, store: Store) {
        let store = Arc::new(Mutex::new(store));
        loop {
            let asked = block_in_place(|| messaging::questions(&held(&store)).map_err(text));
            for asked in asked.unwrap_or_else(|e| {
                eprintln!("agentmind: the questions for other computers cannot be read: {e}");
                Vec::new()
            }) {
                let (others, team, store) = (self.clone(), team.clone(), store.clone());
                tokio::spawn(async move {
                    let answer = match others.apart(&asked.computer) {
                        Some(why) => Err(why),
                        None => team.ask_session(&asked.computer, &asked.session, &asked.text).await.map_err(text),
                    };
                    if let Err(e) = block_in_place(|| messaging::told(&held(&store), asked.id, answer).map_err(text)) {
                        eprintln!("agentmind: the answer of another computer was not saved: {e}");
                    }
                });
            }
            sleep(ASKED).await;
        }
    }

    /// Tells that a follow-up for another computer was written.
    pub fn post(&self) {
        self.post.notify_one();
    }

    /// Takes over how the team is now, and notes whether the board has to show something else.
    async fn look(&self, team: &Team) -> sync::Res<()> {
        let now = (team.computers().await?, team.reach().await);
        let shown = |all: &[Near]| all.iter().map(|n| (n.peer.id.clone(), n.peer.name.clone(), n.link.online(), n.link.apart(), n.mine, n.live.clone())).collect::<Vec<_>>();
        let new = shown(&now.0);
        let old = std::mem::replace(&mut *held(&self.near), now);
        if shown(&old.0) != new {
            self.news.store(true, Ordering::SeqCst);
            self.post.notify_one(); // Somebody may be back, for whom follow-ups wait.
        }
        Ok(())
    }

    pub fn near(&self) -> Vec<Near> {
        held(&self.near).0.clone()
    }

    pub fn reach(&self) -> Reach {
        held(&self.near).1
    }

    /// Changes something about the team, and shows it at once.
    pub fn change<T>(&self, ask: impl AsyncFnOnce(&Team) -> sync::Res<T>) -> Reply<T> {
        self.with(async |team| {
            let done = ask(team).await;
            self.look(team).await?;
            done
        })
    }

    pub fn with<T>(&self, ask: impl AsyncFnOnce(&Arc<Team>) -> sync::Res<T>) -> Reply<T> {
        let running = self.started.wait_timeout_while(held(&self.running), WAIT, |running| running.is_none());
        let running = running.unwrap_or_else(|e| e.into_inner()).0.clone();
        let (runtime, team) = running.ok_or("Team sync is not running. Try again in a moment.")?;
        runtime.block_on(ask(&team)).map_err(text)
    }

    /// Lets the team know of a change here, if team sync runs. Otherwise they hear of it when it does.
    pub fn tell(&self) {
        if let Some((_, team)) = &*held(&self.running) {
            team.tell();
        }
    }

    /// Why nobody can ask a computer now: it is known to be offline, and finding that out again takes long, or a person
    /// ended the connection.
    fn apart(&self, computer: &str) -> Option<String> {
        let near = self.near().into_iter().find(|near| near.peer.id == computer && (near.link == Link::Offline || near.link.apart()))?;
        Some(near.link.problem(&near.peer.name).unwrap_or_default())
    }

    /// Asks one computer, but not when it is `apart`.
    pub fn ask<T>(&self, computer: &str, ask: impl AsyncFnOnce(&Arc<Team>) -> sync::Res<T>) -> Reply<T> {
        self.apart(computer).map_or_else(|| self.with(ask), Err)
    }

    /// Has a computer tell what one of its agents does. `id` is the one it has there. None while team sync does not run.
    pub(crate) fn follow(&self, computer: &str, id: &str) -> Option<Theirs> {
        let (runtime, team) = held(&self.running).clone()?;
        let (tell, told) = watch::channel(None);
        let (computer, id) = (computer.to_string(), id.to_string());
        let task = runtime.spawn(async move {
            let ended = team.follow_page(&computer, &id, |live| drop(tell.send_replace(Some(Ok(live))))).await;
            tell.send_replace(ended.err().map(|e| Err(text(e))));
        });
        Some(Theirs { told, task })
    }

    /// Asks for something that must not happen twice.
    pub fn send(&self, to: [&str; 3], ask: impl AsyncFnOnce(&Team, &str) -> sync::Res<String>) -> Reply<String> {
        let key = to.map(String::from);
        let id = held(&self.unsure).remove(&key).unwrap_or_else(random_id);
        let done = self.ask(to[0], async |team| ask(team, &id).await);
        if done.as_ref().is_err_and(|e| e.ends_with(sync::RETRY)) {
            held(&self.unsure).insert(key, id);
        }
        done
    }
}

/// What another computer tells about a page of its own. Dropping it hangs up.
pub(crate) struct Theirs {
    /// The latest picture, or why there are no more.
    pub told: watch::Receiver<Option<Reply<agentmind::live::Live>>>,
    task: JoinHandle<()>,
}

impl Theirs {
    pub fn ended(&self) -> bool {
        self.task.is_finished()
    }
}

impl Drop for Theirs {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The sessions that were open on a computer, and why one of them took no follow-ups.
type Open = BTreeMap<String, Option<String>>;

/// Keeps what is open on a computer, and which of its sessions are in a worktree, for when it is offline, also after a
/// restart here. `noted` saves writing the same again.
fn note_open(store: &Store, near: &Near, noted: &mut HashMap<String, String>) {
    let open: Open = near.live.sessions.iter().map(|s| (s.session.clone(), graph::refusal(s).as_deref().map(clean))).collect();
    for (what, now) in [("open", serde_json::to_string(&open)), ("worktrees", serde_json::to_string(&near.live.worktrees))] {
        let (key, Ok(now)) = (format!("{what}:{}", near.peer.id), now) else { continue };
        if noted.get(&key) != Some(&now) && store.set_meta(&key, &now).is_ok() {
            noted.insert(key, now);
        }
    }
}

/// What was open on a computer when it was last online. None when that is not known.
pub fn last_open_on(store: &Store, computer: &str) -> Option<Open> {
    serde_json::from_str(&store.meta(&format!("open:{computer}")).ok()??).ok()
}

/// The sessions of a computer that worked in a worktree when it was last online, by its own ids, each with the branch.
pub fn worktrees_on(store: &Store, computer: &str) -> BTreeMap<String, Option<String>> {
    let noted = store.meta(&format!("worktrees:{computer}")).ok().flatten();
    noted.and_then(|noted| serde_json::from_str(&noted).ok()).unwrap_or_default()
}

/// The computers that have stopped knowing this one since the last time. Each comes once: what it takes after that shows
/// that it has taken this one back, also while the last known link still says otherwise.
fn newly_gone(near: &[Near], gone: &mut HashSet<String>) -> Vec<String> {
    let now: HashSet<String> = near.iter().filter(|near| near.link == Link::Removed).map(|near| near.peer.id.clone()).collect();
    let new = now.difference(gone).cloned().collect();
    *gone = now;
    new
}

/// A computer that no longer knows this one has follow-ups that it will never say more about.
fn never_answered(store: &Store, computer: &str) -> agentmind_messaging::Res<()> {
    let status = "failed: That computer no longer knows this one, so it cannot say what became of this. It may have arrived.";
    loop {
        let all = messaging::unanswered(store, computer)?;
        if all.is_empty() {
            return Ok(());
        }
        for request in all {
            messaging::ended(store, computer, &request, status)?;
        }
    }
}

/// `again` says that an earlier try may have arrived.
fn outcome(delivery: Delivery, again: bool) -> Outcome {
    let may_be_there = if again { " This may have arrived before that. Ask there before you send it again." } else { "" };
    match delivery {
        Delivery::Done => Outcome::There,
        Delivery::Refused(why) => Outcome::Failed(why),
        Delivery::NotSent(Link::Removed) => Outcome::Failed(format!("That computer no longer knows this one, so it needs a new invite.{may_be_there}")),
        Delivery::NotSent(_) => Outcome::NotSent,
        Delivery::Unsure => Outcome::Unsure,
    }
}

/// Brings the pictures and files that a text names to another computer, and gives the text that names them there.
pub(crate) async fn give(team: &Team, data: &Path, computer: &str, text: &str) -> Result<String, Delivery> {
    let (text, files) = attached::pack(data, text).map_err(|e| Delivery::Refused(app::text(e)))?;
    team.give_files(computer, &files).await.map(|()| text)
}

/// Until all are handed over, or one is not taken now. That one goes first the next time.
// shortcut: a large file holds up the later messages for the same computer, send short ones past it when that is felt.
async fn send_to(team: Arc<Team>, store: Arc<Mutex<Store>>, data: PathBuf, computer: String, changed: impl Fn()) {
    let next = || block_in_place(|| messaging::next_for(&held(&store), &computer).map_err(text));
    loop {
        let sent = match next() {
            Ok(Some(sent)) => sent,
            Ok(None) => return,
            Err(e) => return eprintln!("agentmind: a follow-up for another computer cannot be read: {e}"),
        };
        changed();
        let delivery = match give(&team, &data, &computer, &sent.text).await {
            Ok(text) => team.follow_up(&computer, &sent.request, &sent.session, &text, &sent.choice).await,
            Err(not_given) => not_given,
        };
        let outcome = outcome(delivery, sent.again);
        if let Err(e) = block_in_place(|| messaging::tried(&held(&store), &sent, &outcome).map_err(text)) {
            // It stays marked as being sent, and goes again with the same request.
            return eprintln!("agentmind: what became of a follow-up was not saved: {e}");
        }
        changed();
        if matches!(outcome, Outcome::NotSent | Outcome::Unsure) {
            return;
        }
    }
}

/// This computer, as teammates reach it. What they name is checked against what is really here.
struct Here {
    folders: Folders,
    store: Arc<Mutex<Store>>,
    agents: Arc<Agents>,
    offer: Mutex<Option<Offer>>,
    works: Works,
    answering: Semaphore,
}

/// Where a new task could start and with which agents, as it was after the last change of this computer's own rows.
/// Finding that out reads every session, and every teammate asks.
struct Offer {
    at: Instant,
    change: i64,
    folders: Vec<String>,
    /// The project of each folder.
    projects: Vec<String>,
    agents: Vec<String>,
    /// See `messaging::again`.
    again: Vec<(Agent, bool, String)>,
    stuck: BTreeMap<String, Vec<String>>,
    worktrees: BTreeMap<String, Option<String>>,
}

/// A folder can be removed without a change in the graph. Until this is over, a task there fails with a message.
const OFFER: Duration = Duration::from_secs(10 * 60);

impl Handler for Here {
    fn trusts(&self, peer: &Peer) -> bool {
        held(&self.store).is_mine(&peer.id).unwrap_or(false)
    }

    fn follow_up(&self, session: &str, text: &str, choice: &Choice, sender: &Peer) -> Reply<String> {
        let store = held(&self.store);
        let sources = graph::sources(&store.conn).map_err(app::text)?;
        let (agent, _) = sources.get(&own(session)).ok_or("that session is not on this computer")?;
        if let Err(why) = self.agents.goes_on(*agent)
            && !self.agents.live().contains_key(&own(session))
        {
            return Err(why.to_string());
        }
        let text = attached::unpack(&self.folders.data, &sender.id, text).map_err(app::text)?;
        let id = messaging::enqueue_from(&store, session, sender, &text, choice).map_err(app::text)?;
        self.agents.wake();
        Ok(id.to_string())
    }

    fn new_task(&self, agent: &str, folder: &str, text: &str, choice: &Choice, sender: &Peer) -> Reply<String> {
        let agent = Agent::named(agent).ok_or("that agent is not known on this computer")?;
        let text = attached::unpack(&self.folders.data, &sender.id, text).map_err(app::text)?;
        // Its own connection, because the agent can take half a minute.
        let store = Store::open(&self.folders.graph()).map_err(app::text)?;
        let id = messaging::start_from(&store, &self.folders.homes(), agent, folder, sender, &text, choice).map_err(app::text)?;
        self.agents.wake();
        Ok(id)
    }

    fn models(&self, agent: &str) -> Reply<Vec<Model>> {
        messaging::task_models(&self.folders.homes(), known(agent)?).map_err(text)
    }

    fn task_modes(&self, agent: &str) -> Reply<Modes> {
        Ok(Modes { now: None, all: messaging::task_modes(&self.folders.homes(), known(agent)?).map_err(text)?, ..Modes::default() })
    }

    fn session_models(&self, session: &str) -> Reply<Vec<Model>> {
        session_models(&self.folders, session)
    }

    fn session_modes(&self, session: &str) -> Reply<Modes> {
        session_modes(&self.folders, session)
    }

    fn stop(&self, session: &str, turn: &str) -> Reply<()> {
        stop(&self.folders, session, turn)?;
        self.agents.wake();
        Ok(())
    }

    fn permit(&self, session: &str, id: &str, yes: bool) -> Reply<()> {
        permit(&self.folders, session, id, yes)?;
        self.agents.wake();
        Ok(())
    }

    fn live(&self) -> Live {
        let live = self.agents.live();
        let mut works = self.works.of(&self.store, live.keys());
        let store = held(&self.store);
        let paused = self.agents.paused(&store, &live).unwrap_or_default();
        let pause = |id: &str| paused.get(id).map(|pause| sync::Paused { why: pause.why.name().into(), until: pause.until });
        let mut sessions: Vec<_> = live.into_iter().map(|(id, session)| sync::LiveSession { paused: pause(&id), does: works.remove(&id).unwrap_or_default(), ..session }).collect();
        sessions.sort_by(|a, b| a.session.cmp(&b.session));
        let change = store.conn.query_row("SELECT coalesce(max(seq), 0) FROM change", [], |r| r.get(0)).unwrap_or_default();
        let mut offer = held(&self.offer);
        if !offer.as_ref().is_some_and(|o| o.change == change && o.at.elapsed() < OFFER) {
            let (projects, folders) = graph::folders(&store.conn).unwrap_or_default().into_iter().map(|f| (f.project, f.path)).unzip();
            // An agent that has worked here is installed here.
            let sources = graph::sources(&store.conn).unwrap_or_default();
            let worktrees = graph::worktrees(&sources);
            let mut agents: Vec<_> = sources.into_values().map(|s| s.0.name().into()).collect();
            agents.sort();
            agents.dedup();
            let again = messaging::again(&store).unwrap_or_default();
            let stuck = messaging::stuck(&store).unwrap_or_default();
            *offer = Some(Offer { at: Instant::now(), change, folders, projects, agents, again, stuck, worktrees });
        }
        let (folders, projects, agents, again, stuck, worktrees) = offer.as_ref().map(|o| (o.folders.clone(), o.projects.clone(), o.agents.clone(), o.again.clone(), o.stuck.clone(), o.worktrees.clone())).unwrap_or_default();
        let goes_on = [Agent::Claude, Agent::Codex].into_iter().filter(|agent| self.agents.goes_on(*agent) == Ok(true)).map(|agent| agent.name().into());
        let starts = self.agents.starts();
        // One of OpenCode needs only the program with which tasks start.
        let here = |agent: Agent, vscode: bool| if vscode { self.agents.vscode_runs() } else { agent == Agent::OpenCode && starts.contains(&agent) || self.agents.goes_on(agent) == Ok(true) };
        let again = again.into_iter().filter(|(agent, vscode, _)| here(*agent, *vscode)).map(|(.., session)| session).collect();
        let starts = starts.iter().filter(|agent| !matches!(agent, Agent::Claude | Agent::Codex)).map(|agent| agent.name().into()).collect();
        Live { sessions, folders, projects, agents, again, stuck, worktrees, starts, goes_on: goes_on.collect(), refuses: messaging::refuses(&store).unwrap_or_default(), chooses: true, switches: true, modes: true, takes_files: true, limits: agentmind::usage::limits(&store.conn).unwrap_or_default(), version: crate::start::VERSION.into(), ..Default::default() }
    }

    fn follow(&self, id: &str) -> Reply<watch::Receiver<agentmind::live::Live>> {
        row(&held(&self.store), id, ["session", "subagent"])?;
        Ok(crate::live::follow_here(self.agents.clone(), self.folders.clone(), self.store.clone(), id))
    }

    fn steps(&self, message: &str) -> Reply<Option<Vec<Step>>> {
        let stretch = {
            let store = held(&self.store);
            stretch(&store.conn, row(&store, message, ["message", "submessage"])?).map_err(text)?
        };
        stretch.map_or(Ok(None), |stretch| stretch.steps().map_err(text))
    }

    fn wants(&self, file: &Attached, sender: &Peer) -> Reply<bool> {
        attached::wants(&self.folders.data, &sender.id, file).map_err(text)
    }

    fn take(&self, file: &Attached, bytes: &[u8], sender: &Peer) -> Reply<()> {
        attached::take(&self.folders.data, &sender.id, file, bytes).map_err(text)
    }

    fn pictures(&self, message: &str) -> Reply<Vec<Option<Vec<u8>>>> {
        let place = {
            let store = held(&self.store);
            pictures::place(&store.conn, row(&store, message, ["message", "submessage"])?).map_err(text)?
        };
        let pictures = place.map(|place| place.read()).transpose().map_err(text)?;
        Ok(attached::sendable(pictures.unwrap_or_default()))
    }

    fn output(&self, id: &str, step: &str) -> Reply<Option<Output>> {
        let record = {
            let store = held(&self.store);
            row(&store, id, ["session", "subagent"])?;
            record(&store.conn, id).map_err(text)?
        };
        record.map_or(Ok(None), |record| record.output(step).map_err(text))
    }

    fn context(&self, session: &str) -> Reply<Option<Breakdown>> {
        let written = {
            let store = held(&self.store);
            row(&store, session, ["session", "session"])?;
            usage::written(&store.conn, session).map_err(text)?
        };
        written.map_or(Ok(None), |written| written.read().map_err(text))
    }

    fn answer(&self, session: &str, question: &str) -> Reply<String> {
        let _place = self.answering.try_acquire().map_err(|_| "Its computer already answers other questions. Ask again in a minute.")?;
        // Its own connection, because the agent can take long.
        messaging::answer(&Store::open(&self.folders.graph()).map_err(text)?, &self.folders.homes(), session, question, messaging::ANSWER_TIME)
    }

    fn work(&self, id: &str, from: &str) -> Reply<Vec<Work>> {
        let from = {
            let store = held(&self.store);
            row(&store, id, ["session", "subagent"])?;
            row(&store, from, ["message", "submessage"])?
        };
        app::note_old_work(&self.store, id).map_err(text)?;
        let store = held(&self.store);
        let page = graph::messages(&store.conn, id, graph::Place::From(from)).map_err(text)?;
        let work = |message: graph::Message| {
            Ok(Work {
                message: graph::node_id(&store.conn, message.key).map_err(text)?,
                worked: message.worked,
                thought: message.thought.map(|thought| (thought.title, thought.ms, thought.text)),
                ended: message.ended.is_some(),
                seconds: message.ended.and_then(|ended| ended.seconds),
            })
        };
        page.messages.into_iter().map(work).collect()
    }

    fn fate(&self, queued: &str, sender: &Peer) -> Fate {
        let status = queued.parse().ok().map(|id| messaging::status_for(&held(&self.store), id, &sender.id));
        match status {
            Some(Ok(Some(status))) if status == "sent" => Fate::Sent,
            Some(Ok(Some(status))) => match status.strip_prefix("failed: ") {
                Some(why) => Fate::Failed(why.into()),
                None => Fate::Waits,
            },
            // It could not be read now. The teammate asks again.
            Some(Err(_)) => Fate::Waits,
            _ => Fate::Gone,
        }
    }

    fn files(&self, folder: &str) -> Reply<Vec<String>> {
        changes::files(folder.as_ref()).map_err(text)
    }

    fn session_files(&self, session: &str) -> Reply<Vec<String>> {
        let folder = app::folder(&self.store, &own(session))?;
        if folder.is_dir() { changes::files(&folder).map_err(text) } else { Err(app::GONE.into()) }
    }

    fn find_file(&self, session: &str, from: &str, path: &str) -> Reply<Option<String>> {
        Ok(files::find_from(&app::folder(&self.store, &own(session))?, from, path))
    }

    fn open_file(&self, session: &str, path: &str, known: Option<(SystemTime, u64)>) -> Reply<Opened> {
        Ok(files::opened(&app::folder(&self.store, &own(session))?, path, known))
    }

    fn move_follow_up(&self, queued: &str, before: Option<&str>, sender: &Peer) -> Reply<()> {
        let id = |queued: &str| queued.parse().map_err(|_| "it does not know this follow-up".to_string());
        messaging::move_from(&held(&self.store), id(queued)?, before.map(id).transpose()?, &sender.id).map_err(text)
    }

    fn unanswered(&self, computer: &str) -> Vec<String> {
        messaging::unanswered(&held(&self.store), computer).unwrap_or_default()
    }

    fn ended(&self, computer: &str, request: &str, fate: Fate) {
        let status = match fate {
            Fate::Waits => return,
            Fate::Sent => "sent".into(),
            Fate::Failed(why) => format!("failed: {why}"),
            Fate::Gone => "failed: It was removed on that computer before its agent took it.".into(),
        };
        if let Err(e) = messaging::ended(&held(&self.store), computer, request, &status) {
            eprintln!("agentmind: the end of a follow-up was not saved: {e}");
        }
    }

    fn changed_files(&self, session: &str, scope: &Scope) -> Reply<Changed> {
        app::changed_files(&self.store, &own(session), scope)
    }

    fn diff(&self, changed: &Changed, file: &FileChange) -> Reply<Diff> {
        changes::diff(&changed.folder, &changed.scope, file).map_err(text)
    }
}

/// With its own connection, because the agent can take ten seconds. What it printed can stand in the error.
pub(crate) fn session_models(folders: &Folders, session: &str) -> Reply<Vec<Model>> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    messaging::session_models(&store, &folders.homes(), session).map_err(|e| clean(&app::text(e)))
}

/// The same for its modes.
pub(crate) fn session_modes(folders: &Folders, session: &str) -> Reply<Modes> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    messaging::session_modes(&store, &folders.homes(), session).map_err(|e| clean(&app::text(e)))
}

/// The same for a stop, which an agent can also take seconds to answer.
pub(crate) fn stop(folders: &Folders, session: &str, turn: &str) -> Reply<()> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    messaging::stop(&store, &folders.homes(), session, turn).map_err(|e| clean(&app::text(e)))
}

/// The same for an answer to what an agent asks.
pub(crate) fn permit(folders: &Folders, session: &str, id: &str, yes: bool) -> Reply<()> {
    let store = Store::open(&folders.graph()).map_err(app::text)?;
    messaging::permit(&store, &folders.homes(), session, id, yes).map_err(|e| clean(&app::text(e)))
}

fn known(agent: &str) -> Reply<Agent> {
    Agent::named(agent).ok_or_else(|| "that agent is not known on this computer".into())
}

/// The graph's id for one of this computer's sessions. A teammate's session is never found by it, because only this
/// computer's own have a transcript here.
fn own(session: &str) -> String {
    format!("session:{session}")
}

/// The row of something that a teammate named. What this computer got from others is never found.
fn row(store: &Store, id: &str, kinds: [&str; 2]) -> Reply<i64> {
    let found = store.conn.query_row("SELECT rowid FROM node WHERE id = ?1 AND kind IN (?2, ?3)", [id, kinds[0], kinds[1]], |r| r.get(0));
    found.ok().filter(|_| !id.contains(":@")).ok_or_else(|| "that is not on this computer".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_that_forgot_this_one_is_new_only_once() {
        let near = |link| [Near { peer: Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() }, mine: false, link, live: Live::default() }];
        let mut gone = HashSet::new();
        let new = [Link::Online, Link::Removed, Link::Removed, Link::Online, Link::Removed].map(|link| newly_gone(&near(link), &mut gone).len());
        assert_eq!(new, [0, 1, 0, 0, 1]);
    }

    #[test]
    fn a_worktree_there_is_known_also_when_that_computer_is_offline() {
        let dir = std::env::temp_dir().join(format!("agentmind-trees-{}", std::process::id()));
        let (tree, main) = (dir.join("tree"), dir.join("shop"));
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::create_dir_all(main.join(".git/worktrees/tree")).unwrap();
        std::fs::write(tree.join(".git"), "gitdir: ../shop/.git/worktrees/tree\n").unwrap();
        std::fs::write(main.join(".git/worktrees/tree/HEAD"), "ref: refs/heads/fix/cart\n").unwrap();
        let sources = [("a", tree.clone()), ("b", tree), ("c", main)].map(|(id, folder)| (own(id), (Agent::Claude, folder)));
        let live = Live { worktrees: graph::worktrees(&sources.into()), ..Live::default() };
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        note_open(&store, &Near { peer: Peer { id: "ben".into(), name: "Ben".into(), synced_at: String::new() }, mine: false, link: Link::Online, live }, &mut HashMap::new());
        assert_eq!(worktrees_on(&store, "ben"), ["a", "b"].map(|id| (id.into(), Some("fix/cart".into()))).into());
        assert!(worktrees_on(&store, "cy").is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_follow_up_that_may_have_arrived_says_so_when_this_computer_was_removed() {
        let why = |again| match outcome(Delivery::NotSent(Link::Removed), again) {
            Outcome::Failed(why) => why,
            _ => panic!("it cannot arrive any more"),
        };
        assert!(why(false).ends_with("needs a new invite."));
        assert!(why(true).contains("needs a new invite. This may have arrived"));
    }
}
