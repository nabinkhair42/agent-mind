//! The other computers of the team: asks them about their sessions, and answers what they ask about this one's.

use crate::agents::{Agents, Folders, PAUSE, Res, wait};
use crate::app::{self, Reply, text};
use crate::graph;
use agentmind::store::{Store, held};
use agentmind::team::Peer;
use agentmind_changes::{self as changes, Diff, FileChange, Scope};
use agentmind_messaging::{self as messaging, Agent};
use agentmind_sync::{self as sync, Handler, Live, Network, Team, random_id};
use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::time::{sleep, timeout};

/// Between two questions to a teammate about what its sessions do.
const ASK: Duration = Duration::from_secs(10);
const WAIT: Duration = Duration::from_secs(5);

/// What a teammate answered last. None until it was asked.
type Answer = Option<Result<Live, String>>;

pub struct Others {
    network: Network,
    running: Mutex<Option<(Arc<Runtime>, Arc<Team>)>>,
    started: Condvar,
    near: Mutex<Vec<(Peer, Answer)>>,
    /// The ids of requests that may have arrived although the answer was lost. With the same id they are not done twice.
    unsure: Mutex<HashMap<[String; 3], String>>,
}

impl Others {
    pub fn new(network: Network) -> Self {
        let (running, started) = Default::default();
        Self { network, running, started, near: Mutex::default(), unsure: Mutex::default() }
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
        let here = Here { folders: folders.clone(), store: store.clone(), agents: agents.clone() };
        let runtime = Arc::new(Runtime::new()?);
        let team = Team::open(&folders.data, store.clone(), here, self.network.clone());
        let syncing = runtime.spawn(team.clone().run());
        *held(&self.running) = Some((runtime.clone(), team.clone()));
        self.started.notify_all();
        let mut asking = HashMap::new();
        let end = loop {
            let peers = match held(&store).peers() {
                Ok(peers) => peers,
                Err(e) => break Err(e.into()),
            };
            self.know(peers.clone());
            // One task for each, so a computer that is offline holds up no other.
            asking.retain(|_, task: &mut tokio::task::JoinHandle<()>| !task.is_finished());
            for Peer { id, .. } in peers {
                let ask = || runtime.spawn(self.clone().listen(team.clone(), id.clone(), changed.clone()));
                asking.entry(id.clone()).or_insert_with(ask);
            }
            if !wait(woken, PAUSE) {
                break Ok(());
            }
            if syncing.is_finished() {
                break Err("the connection to the team ended".into());
            }
        };
        *held(&self.running) = None;
        let _ = runtime.block_on(async { timeout(WAIT, team.close()).await });
        end
    }

    async fn listen(self: Arc<Self>, team: Arc<Team>, id: String, changed: impl Fn()) {
        let answer = Some(team.live(&id).await.map_err(text));
        let new = held(&self.near).iter_mut().find(|(peer, _)| peer.id == id).is_some_and(|(_, known)| {
            let new = *known != answer;
            *known = answer;
            new
        });
        if new {
            changed();
        }
        sleep(ASK).await;
    }

    /// Takes over who is in the team, and keeps what each one answered.
    pub fn know(&self, peers: Vec<Peer>) {
        let mut near = held(&self.near);
        let answers: HashMap<_, _> = near.drain(..).map(|(peer, answer)| (peer.id, answer)).collect();
        near.extend(peers.into_iter().map(|peer| {
            let answer = answers.get(&peer.id).cloned().flatten();
            (peer, answer)
        }));
    }

    pub fn near(&self) -> Vec<(Peer, Answer)> {
        held(&self.near).clone()
    }

    pub fn with<T>(&self, ask: impl AsyncFnOnce(&Team) -> sync::Res<T>) -> Reply<T> {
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

    /// Asks one computer, but not when it is known to be offline, because finding that out again takes long.
    pub fn ask<T>(&self, computer: &str, ask: impl AsyncFnOnce(&Team) -> sync::Res<T>) -> Reply<T> {
        if let Some((_, Some(Err(why)))) = self.near().iter().find(|(peer, _)| peer.id == computer) {
            return Err(why.clone());
        }
        self.with(ask)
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

/// This computer, as teammates reach it. What they name is checked against what is really here.
struct Here {
    folders: Folders,
    store: Arc<Mutex<Store>>,
    agents: Arc<Agents>,
}

impl Handler for Here {
    fn follow_up(&self, session: &str, text: &str, sender: &Peer) -> Reply<String> {
        let store = held(&self.store);
        if !graph::sources(&store.conn).map_err(app::text)?.contains_key(&own(session)) {
            return Err("that session is not on this computer".into());
        }
        let id = messaging::enqueue_from(&store, session, sender, text).map_err(app::text)?;
        self.agents.wake();
        Ok(id.to_string())
    }

    fn new_task(&self, agent: &str, folder: &str, text: &str, sender: &Peer) -> Reply<String> {
        let agent = Agent::named(agent).ok_or("that agent is not known on this computer")?;
        // Its own connection, because the agent can take half a minute.
        let store = Store::open(&self.folders.graph()).map_err(app::text)?;
        let id = messaging::start_from(&store, agent, folder, sender, text).map_err(app::text)?;
        self.agents.wake();
        Ok(id)
    }

    fn live(&self) -> Live {
        let mut sessions: Vec<_> = self.agents.live().into_values().collect();
        sessions.sort_by(|a, b| a.session.cmp(&b.session));
        let store = held(&self.store);
        let folders = graph::folders(&store.conn).unwrap_or_default().into_iter().map(|f| f.path).collect();
        // An agent that has worked here is installed here.
        let mut agents: Vec<_> = graph::sources(&store.conn).unwrap_or_default().into_values().map(|s| s.0.name().into()).collect();
        agents.sort();
        agents.dedup();
        Live { sessions, folders, agents }
    }

    fn changed_files(&self, session: &str, scope: &Scope) -> Reply<Vec<FileChange>> {
        app::changed_files(&self.store, &own(session), scope)
    }

    fn diff(&self, session: &str, scope: &Scope, file: &FileChange) -> Reply<Diff> {
        changes::diff(&app::folder(&self.store, &own(session))?, scope, file).map_err(text)
    }
}

/// The graph's id for one of this computer's sessions. A teammate's session is never found by it, because only this
/// computer's own have a transcript here.
fn own(session: &str) -> String {
    format!("session:{session}")
}
