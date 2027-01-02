mod here;

use crate::agents::{Agents, Folders, PAUSE, wait};
use crate::app::{self, Reply, text};
use crate::choices::Choices;
use crate::error::Res;
use crate::graph;
use crate::marks::{Marks, last_did};
use crate::states::{Works, note_states};
use crate::wanted::Starts;
use crate::wishes::Told;
use agentmind::attached::{self};
use agentmind::models::is_id;
use agentmind::secrets::clean;
use agentmind::store::{Act, Store, held};
use agentmind_messaging::{self as messaging, Outcome};
use agentmind_sync::{self as sync, Delivery, Grid, Link, Near, Network, Reach, Shown, Team, Typed, random_id};
use here::Here;
pub(crate) use here::{come, let_go, permit, session_models, session_modes, stop};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::mpsc::unbounded_channel;
use tokio::sync::{Notify, Semaphore, watch};
use tokio::task::{JoinHandle, block_in_place};
use tokio::time::{sleep, timeout};

const WAIT: Duration = Duration::from_secs(5);
const ASKED: Duration = Duration::from_secs(1);
/// So many sessions here answer other computers at the same time. Each is an agent that starts and spends credit.
const ANSWERING: usize = 2;

const NO_ARCHIVE: &str = "AgentMind is still starting here. Nothing was put away.";

/// Gets the session as the graph here knows it. Returns a sentence for the agent that wants it.
type Archive = Box<dyn Fn(&str) -> Reply<String> + Send + Sync>;

pub struct Others {
    network: Network,
    running: Mutex<Option<(Arc<Runtime>, Arc<Team>)>>,
    started: Condvar,
    /// As team sync knew them a moment ago, so that nobody has to wait for it.
    near: Mutex<(Vec<Near>, Reach)>,
    post: Notify,
    /// `near` has news that the board does not know yet.
    news: AtomicBool,
    /// The ids of requests that may have arrived although the answer was lost. With the same id they are not done twice.
    unsure: Mutex<HashMap<[String; 3], String>>,
    choices: Arc<Choices>,
    pub(crate) wishes: Arc<Told>,
    pub(crate) marks: Arc<Marks>,
    archive: OnceLock<Archive>,
    /// The names of skills that have a `SKILL.md`, see `App::skill_files`. Here, because words for another device are
    /// checked against them.
    pub(crate) skill_files: Mutex<Arc<HashSet<String>>>,
}

impl Others {
    pub fn new(network: Network, choices: Arc<Choices>) -> Self {
        let (running, started) = Default::default();
        Self {
            network,
            running,
            started,
            near: Mutex::default(),
            post: Notify::new(),
            news: AtomicBool::default(),
            unsure: Mutex::default(),
            choices,
            wishes: Arc::default(),
            marks: Arc::default(),
            archive: OnceLock::new(),
            skill_files: Mutex::default(),
        }
    }

    pub fn on_archive(&self, archive: impl Fn(&str) -> Reply<String> + Send + Sync + 'static) {
        let _ = self.archive.set(Box::new(archive));
    }

    pub fn run(
        self: &Arc<Self>,
        folders: &Folders,
        agents: &Arc<Agents>,
        changed: &(impl Fn() + Clone + Send + 'static),
        woken: &Receiver<()>,
    ) -> Res<()> {
        let store = Arc::new(Mutex::new(Store::open(&folders.graph())?));
        // Before another device can ask.
        self.choices.load(&held(&store));
        self.marks.load(&held(&store), &folders.data);
        let here = Here {
            choices: self.choices.clone(),
            wishes: self.wishes.clone(),
            marks: self.marks.clone(),
            // It ends with `running`, so the two do not hold each other for ever.
            starts: Starts { folders: folders.clone(), agents: agents.clone(), team: self.clone() },
            folders: folders.clone(),
            store: store.clone(),
            agents: agents.clone(),
            offer: Mutex::default(),
            works: Works::default(),
            answering: Semaphore::new(ANSWERING),
            background: Mutex::default(),
        };
        let runtime = Arc::new(Runtime::new()?);
        let team = Team::open(&folders.data, store.clone(), here, self.network.clone());
        let news = team.changes();
        runtime.block_on(self.look(&team)).map_err(text)?;
        let syncing = runtime.spawn(team.clone().run());
        *held(&self.running) = Some((runtime.clone(), team.clone()));
        self.started.notify_all();
        let watching = runtime.spawn(self.clone().watch(team.clone(), news, changed.clone()));
        let sending =
            runtime.spawn(self.clone().send_all(team.clone(), store.clone(), folders.data.clone(), changed.clone()));
        let choosing = runtime.spawn(self.clone().share_choices(team.clone(), store.clone(), changed.clone()));
        let wishing = runtime.spawn(self.clone().share_wishes(team.clone(), store.clone(), folders.data.clone()));
        let marking =
            runtime.spawn(self.clone().share_marks(team.clone(), store.clone(), agents.clone(), changed.clone()));
        let acts = (folders.clone(), store.clone(), agents.clone());
        let asking = runtime.spawn(self.clone().ask_all(team.clone(), Store::open(&folders.graph())?, acts));
        let mut noted = None;
        let end = loop {
            if !wait(woken, PAUSE) {
                break Ok(());
            }
            if let Err(e) = note_states(&held(&store), agents, &self.near(), &mut noted) {
                eprintln!("agentmind: the states of the sessions were not noted: {e}");
            }
            if [&syncing, &watching, &sending, &choosing, &wishing, &marking, &asking]
                .iter()
                .any(|task| task.is_finished())
            {
                break Err("the connection to the team ended".into());
            }
        };
        *held(&self.running) = None;
        let _ = runtime.block_on(async { timeout(WAIT, team.close()).await });
        // One that is busy with the graph would go on after the runtime is gone, and panic at its next pause.
        for task in [syncing, watching, sending, choosing, wishing, marking, asking] {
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

    async fn send_all(
        self: Arc<Self>,
        team: Arc<Team>,
        store: Arc<Mutex<Store>>,
        data: PathBuf,
        changed: impl Fn() + Clone + Send + 'static,
    ) {
        let mut sending: HashMap<String, JoinHandle<()>> = HashMap::new();
        let (mut gone, mut noted) = (HashSet::new(), HashMap::new());
        loop {
            let awaited = block_in_place(|| messaging::awaited(&held(&store)).map_err(text));
            sending.retain(|_, task| !task.is_finished());
            // Also those for computers that stay away, which nothing else looks at.
            if awaited.as_ref().is_ok_and(|all| !all.is_empty())
                && block_in_place(|| messaging::fail_old(&held(&store)).is_ok_and(|n| n > 0))
            {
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
            for near in self.near().into_iter().filter(|near| {
                (near.link.online() || near.link == Link::Removed)
                    && awaited.as_ref().is_ok_and(|all| all.contains(&near.peer.id))
            }) {
                // One after the other to each computer, and none waits for another computer.
                let send = || {
                    tokio::spawn(send_to(
                        self.clone(),
                        team.clone(),
                        store.clone(),
                        data.clone(),
                        near.peer.id.clone(),
                        changed.clone(),
                    ))
                };
                sending.entry(near.peer.id.clone()).or_insert_with(send);
            }
            if let Err(e) = awaited {
                eprintln!("agentmind: the follow-ups for other computers cannot be read: {e}");
            }
            let _ = timeout(PAUSE, self.post.notified()).await;
        }
    }

    // shortcut: one after the other, so a device that hangs holds up the next, tell them apart when a person has many.
    async fn share_choices(self: Arc<Self>, team: Arc<Team>, store: Arc<Mutex<Store>>, changed: impl Fn()) {
        loop {
            if block_in_place(|| self.choices.save(&held(&store))) {
                changed();
                team.tell();
            }
            for one in self.choices.to_tell(&self.near()) {
                let said = team.choose(&one.computer, &one.session, &one.pick, one.on, one.ago()).await;
                self.choices.told(&one, said);
            }
            let _ = timeout(PAUSE, self.choices.news.notified()).await;
        }
    }

    async fn share_marks(
        self: Arc<Self>,
        team: Arc<Team>,
        store: Arc<Mutex<Store>>,
        agents: Arc<Agents>,
        changed: impl Fn(),
    ) {
        loop {
            let near = self.near();
            self.marks.hear(&near);
            let live = agents.keeper.live();
            let works = |session: &str| live.get(&format!("session:{session}")).is_some_and(|open| open.works());
            block_in_place(|| {
                let store = held(&store);
                self.marks.wake(|session| (last_did(&store, session).unwrap_or(0), works(session)));
            });
            if block_in_place(|| self.marks.save(&held(&store))) {
                changed();
                team.tell();
            }
            for one in self.marks.to_tell(&near) {
                let said = team.mark(&one.computer, one.mark.clone()).await;
                self.marks.told(&one, said);
            }
            let _ = timeout(PAUSE, self.marks.news.notified()).await;
        }
    }

    /// For `agentmind ask`, which wrote them down here.
    async fn ask_all(self: Arc<Self>, team: Arc<Team>, store: Store, acts: (Folders, Arc<Mutex<Store>>, Arc<Agents>)) {
        let store = Arc::new(Mutex::new(store));
        loop {
            let asked = block_in_place(|| messaging::questions(&held(&store)).map_err(text));
            for asked in asked.unwrap_or_else(|e| {
                eprintln!("agentmind: the questions for other computers cannot be read: {e}");
                Vec::new()
            }) {
                let (others, team, store, acts) = (self.clone(), team.clone(), store.clone(), acts.clone());
                tokio::spawn(async move {
                    let answer = match (others.apart(&asked.computer), &asked.act) {
                        (_, Some((_, Act::Archive))) => {
                            block_in_place(|| others.archive.get().ok_or(NO_ARCHIVE)?(&asked.session))
                        }
                        (_, Some((by, act))) if asked.computer.is_empty() => block_in_place(|| {
                            let (folders, store, agents) = &acts;
                            crate::lead::act(folders, store, agents, &format!("session:{by}"), &asked.session, act)
                        }),
                        (Some(why), _) => Err(why),
                        (None, Some((by, act))) => {
                            team.lead(&asked.computer, &asked.session, by, act).await.map_err(text)
                        }
                        (None, None) => {
                            team.ask_session(&asked.computer, &asked.session, &asked.text, false).await.map_err(text)
                        }
                    };
                    if let Err(e) = block_in_place(|| messaging::told(&held(&store), asked.id, answer).map_err(text)) {
                        eprintln!("agentmind: the answer of another computer was not saved: {e}");
                    }
                });
            }
            sleep(ASKED).await;
        }
    }

    pub fn post(&self) {
        self.post.notify_one();
    }

    async fn look(&self, team: &Team) -> sync::Res<()> {
        let now = (team.computers().await?, team.reach().await);
        let shown = |all: &[Near]| {
            all.iter()
                .map(|n| (n.peer.id.clone(), n.peer.name.clone(), n.link.online(), n.link.apart(), n.live.clone()))
                .collect::<Vec<_>>()
        };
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

    pub fn one(&self, computer: &str) -> Option<Near> {
        held(&self.near).0.iter().find(|near| near.peer.id == computer).cloned()
    }

    pub fn reach(&self) -> Reach {
        held(&self.near).1
    }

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

    /// If team sync does not run, they hear of it when it does.
    pub fn tell(&self) {
        if let Some((_, team)) = &*held(&self.running) {
            team.tell();
        }
    }

    /// Finding out again that it is offline takes long, or a person ended the connection.
    fn apart(&self, computer: &str) -> Option<String> {
        let near = self.one(computer).filter(|near| near.link == Link::Offline || near.link.apart())?;
        Some(near.link.problem(&near.peer.name).unwrap_or_default())
    }

    pub fn ask<T>(&self, computer: &str, ask: impl AsyncFnOnce(&Arc<Team>) -> sync::Res<T>) -> Reply<T> {
        self.apart(computer).map_or_else(|| self.with(ask), Err)
    }

    /// `id` is the one it has there. None while team sync does not run.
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

    pub(crate) fn shell(
        &self,
        (computer, session): (String, String),
        mark: &str,
        grid: Grid,
        tell: impl FnMut(Shown) + Send + 'static,
    ) -> Reply<Box<dyn Fn(Typed) + Send + Sync>> {
        let (runtime, team) = held(&self.running).clone().ok_or("Team sync is not running. Try again in a moment.")?;
        let (types, typed) = unbounded_channel();
        let mark = mark.to_string();
        runtime.spawn(async move { team.show_shell(&computer, &session, &mark, grid, typed, tell).await });
        // It is only gone once the shell has ended.
        Ok(Box::new(move |typed| drop(types.send(typed))))
    }

    /// For what must not happen twice.
    pub fn send(&self, to: [&str; 3], ask: impl AsyncFnOnce(&Team, &str) -> sync::Res<String>) -> Reply<String> {
        let key = to.map(String::from);
        let id = held(&self.unsure).get(&key).cloned().unwrap_or_else(random_id);
        self.ask(to[0], async |team| {
            let done = ask(team, &id).await;
            match &done {
                Err(sync::Error::Unsure(_)) => drop(held(&self.unsure).insert(key, id)),
                // It was not reached, so an earlier try may still have arrived.
                Err(sync::Error::Cut { .. }) => {}
                _ => drop(held(&self.unsure).remove(&key)),
            }
            done
        })
    }
}

/// Dropping it hangs up.
pub(crate) struct Theirs {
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

/// By their ids there, each with why it took no follow-ups.
type Open = BTreeMap<String, Option<String>>;

const MOST_BEGAN: usize = 5000;

/// Keeps what is open on a computer, its system, and which of its sessions are in a worktree, for when it is offline, also after a
/// restart here. `noted` saves writing the same again.
fn note_open(store: &Store, near: &Near, noted: &mut HashMap<String, String>) {
    let theirs = near.live.leads.as_deref().unwrap_or_default();
    // Without a version it has not said anything yet, and an empty list would put the tree flat for a moment.
    let said = !near.live.version.is_empty();
    if said && let Err(e) = store.hear_leads(&near.peer.id, theirs) {
        eprintln!("agentmind: the control rooms of another device were not noted: {e}");
    }
    let now = near.live.sessions.iter().map(|s| (s.session.clone(), graph::refusal(s).as_deref().map(clean)));
    let open: Option<Open> = if near.live.looks.is_empty() {
        Some(now.collect())
    } else {
        // Not all agents there have said what is open, so none that was open is taken for closed.
        last_open_on(store, &near.peer.id).map(|before| before.into_iter().chain(now).collect())
    };
    for (what, now) in [
        ("open", open.and_then(|open| serde_json::to_string(&open).ok())),
        ("worktrees", serde_json::to_string(&near.live.worktrees).ok().filter(|_| said)),
        ("began", serde_json::to_string(&heard_began(&near.live.began)).ok().filter(|_| said)),
        ("system", Some(near.live.system.clone().unwrap_or_default())),
    ] {
        let (key, Some(now)) = (format!("{what}:{}", near.peer.id), now) else { continue };
        if noted.get(&key) != Some(&now) && store.set_meta(&key, &now).is_ok() {
            noted.insert(key, now);
        }
    }
}

/// When it was last online. None when that is not known.
pub fn last_open_on(store: &Store, computer: &str) -> Option<Open> {
    serde_json::from_str(&store.meta(&format!("open:{computer}")).ok()??).ok()
}

/// When it was last online, by its own ids, each with the branch.
pub fn worktrees_on(store: &Store, computer: &str) -> BTreeMap<String, Option<String>> {
    let noted = store.meta(&format!("worktrees:{computer}")).ok().flatten();
    noted.and_then(|noted| serde_json::from_str(&noted).ok()).unwrap_or_default()
}

/// What comes from there is untrusted, so valid ids only, and no more than a device has sessions.
fn heard_began(theirs: &BTreeMap<String, sync::Began>) -> BTreeMap<&String, &sync::Began> {
    let sound = |(own, began): &(&String, &sync::Began)| {
        is_id(own) && is_id(&began.by) && began.on.as_deref().is_none_or(is_id)
    };
    theirs.iter().filter(sound).take(MOST_BEGAN).collect()
}

/// When it was last online, by its own ids, as `Live::began`.
pub fn began_on(store: &Store, computer: &str) -> BTreeMap<String, sync::Began> {
    let noted = store.meta(&format!("began:{computer}")).ok().flatten();
    noted.and_then(|noted| serde_json::from_str(&noted).ok()).unwrap_or_default()
}

/// The session here, with `session:`, that began `own` of computer `n`, as that one said, also while it is offline.
pub fn began_here(
    began: &BTreeMap<String, sync::Began>,
    n: i64,
    own: &str,
    computers: &HashMap<i64, (String, String)>,
) -> Option<String> {
    let began = began.get(own)?;
    // One that began it on this device has no number here, and this device knows those itself.
    let n = match &began.on {
        None => n,
        Some(on) => *computers.iter().find(|(_, (id, _))| id == on)?.0,
    };
    Some(format!("session:@{n}/{}", began.by))
}

/// Its operating system, as `Live::system`, when it was last online. None when it did not say it.
pub fn system_of(store: &Store, computer: &str) -> Option<String> {
    store.meta(&format!("system:{computer}")).ok().flatten().filter(|system| !system.is_empty())
}

/// The computers that have stopped knowing this one since the last time. Each comes once: what it takes after that shows
/// that it has taken this one back, also while the last known link still says otherwise.
fn newly_gone(near: &[Near], gone: &mut HashSet<String>) -> Vec<String> {
    let now: HashSet<String> =
        near.iter().filter(|near| near.link == Link::Removed).map(|near| near.peer.id.clone()).collect();
    let new = now.difference(gone).cloned().collect();
    *gone = now;
    new
}

/// A computer that no longer knows this one has follow-ups that it will never say more about.
fn never_answered(store: &Store, computer: &str) -> agentmind_messaging::Res<()> {
    let status =
        "failed: That computer no longer knows this one, so it cannot say what became of this. It may have arrived.";
    for request in messaging::unanswered(store, computer)? {
        messaging::ended(store, computer, &request, status)?;
    }
    Ok(())
}

/// `again` says that an earlier try may have arrived.
fn outcome(delivery: Delivery, again: bool) -> Outcome {
    let may_be_there =
        if again { " This may have arrived before that. Ask there before you send it again." } else { "" };
    match delivery {
        Delivery::Done => Outcome::There,
        Delivery::Refused(why) => Outcome::Failed(why),
        Delivery::NotSent(Link::Removed) => {
            Outcome::Failed(format!("That computer no longer knows this one, so it needs a new invite.{may_be_there}"))
        }
        Delivery::NotSent(_) => Outcome::NotSent,
        Delivery::Unsure => Outcome::Unsure,
    }
}

/// Gives the text that names them there.
pub(crate) async fn give(team: &Team, data: &Path, computer: &str, text: &str) -> Result<String, Delivery> {
    let (text, files) = attached::pack(data, text).map_err(|e| Delivery::Refused(app::text(e)))?;
    team.give_files(computer, &files).await.map(|()| text)
}

/// Says Send now for those that were still on their way at the click. An error means that it has to be said again. True
/// when something changed.
async fn say_now(team: &Team, store: &Mutex<Store>, computer: &str) -> Reply<bool> {
    let requests = block_in_place(|| messaging::unsaid_now(&held(store), computer).map_err(text))?;
    for request in &requests {
        let took = match team.send_now(computer, request).await {
            Ok(()) => true,
            // It waits there for the end of the turn, and its row says so.
            Err(sync::Error::Told(why)) => {
                eprintln!("agentmind: a follow-up waits on another computer: {why}");
                false
            }
            Err(e) => return Err(text(e)),
        };
        block_in_place(|| messaging::said_now(&held(store), computer, request, took).map_err(text))?;
    }
    Ok(!requests.is_empty())
}

type Lists = HashMap<String, Option<Vec<(String, String)>>>;

/// Why the words cannot go: they begin with a skill that the session there does not list. The list is asked for only then,
/// and for a short time, because it can take ten seconds. Each task of `send_all` has one device, so a slow one holds up
/// no other, and `lists` keeps its answer, also none, for the rest of the round: it is asked once for each session.
/// Without an answer, and from an older AgentMind, the words go as they are.
async fn skill_there(
    team: &Team,
    store: &Mutex<Store>,
    (computer, session): (&str, &str),
    text: &str,
    (known, lists): (&HashSet<String>, &mut Lists),
) -> Option<String> {
    let name = named_skill(text, known)?;
    if !lists.contains_key(session) {
        let listed = timeout(SKILLS, team.commands(computer, None, session)).await.ok().and_then(Result::ok);
        lists.insert(session.into(), listed);
    }
    let listed = lists.get(session)?.as_ref()?;
    let device = || block_in_place(|| held(store).computers().ok()?.into_values().find(|(id, _)| id == computer));
    missing(name, listed, &device()?.1)
}

const SKILLS: Duration = Duration::from_secs(5);

/// The skill with which the words begin, as `/tidy` or `$tidy`, also below the name of the session that wrote them. Only
/// one that this device knows as a skill (`known`), or that the note about skills names (ADR 0054): `$HOME` or `/etc` are
/// words, and a command of the agent such as `/compact` goes as it is.
fn named_skill<'a>(text: &'a str, known: &HashSet<String>) -> Option<&'a str> {
    let words = text.split_once(agentmind::team::BELOW).map_or(text, |(_, words)| words);
    let name = words.trim_start().strip_prefix(['/', '$'])?;
    let name = &name[..name.find(char::is_whitespace).unwrap_or(name.len())];
    let noted = words[agentmind::skill_note::cut(words).len()..].contains(&format!("\n- `{name}` "));
    (!name.is_empty() && (known.contains(name) || noted)).then_some(name)
}

/// An empty list says nothing: an older AgentMind sends none.
fn missing(name: &str, listed: &[(String, String)], device: &str) -> Option<String> {
    let known = listed.is_empty() || listed.iter().any(|(one, _)| one == name);
    (!known).then(|| format!("The skill {name} is not on {device}."))
}

/// Until all are handed over, or one is not taken now. That one goes first the next time.
// shortcut: a large file holds up the later messages for the same computer, send short ones past it when that is felt.
async fn send_to(
    others: Arc<Others>,
    team: Arc<Team>,
    store: Arc<Mutex<Store>>,
    data: PathBuf,
    computer: String,
    changed: impl Fn(),
) {
    let next = || block_in_place(|| messaging::next_for(&held(&store), &computer).map_err(text));
    // The lists of skills there, by session, asked once in this round.
    let mut lists = HashMap::new();
    loop {
        match say_now(&team, &store, &computer).await {
            Ok(false) => {}
            Ok(true) => changed(),
            // The next round says it again. It holds up no other one.
            Err(e) => eprintln!("agentmind: Send now has not reached another computer yet: {e}"),
        }
        let sent = match next() {
            Ok(Some(sent)) => sent,
            Ok(None) => return,
            Err(e) => return eprintln!("agentmind: a follow-up for another computer cannot be read: {e}"),
        };
        changed();
        let known = held(&others.skill_files).clone();
        let delivery =
            match skill_there(&team, &store, (&computer, &sent.session), &sent.text, (&known, &mut lists)).await {
                Some(why) => Delivery::Refused(why),
                None => match give(&team, &data, &computer, &sent.text).await {
                    Ok(text) => team.follow_up(&computer, &sent.request, &sent.session, &text, &sent.choice).await,
                    Err(not_given) => not_given,
                },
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

#[cfg(test)]
mod tests;
