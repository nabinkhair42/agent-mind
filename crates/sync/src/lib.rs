//! Encrypted peer-to-peer sync of the knowledge graph between teammates.
//!
//! Computers connect directly with iroh and prove who they are with their key. Everything except joining is
//! refused unless the other computer is in the team. Each one sends only its own rows, so the connection
//! also proves whose rows they are.

use agentmind::store::{Store, held};
use agentmind::team::{Batch, Peer};
use agentmind_changes::{Diff, FileChange, Scope};
use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use iroh::endpoint::{Builder, Connection, Incoming, QuicTransportConfig, RecvStream, SendStream, VarInt, WeakConnectionHandle, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Res<T> = Result<T, Error>;

const JOIN: &[u8] = b"agentmind/join/1";
const SYNC: &[u8] = b"agentmind/sync/1";
const ASK: &[u8] = b"agentmind/ask/1";

const INVITE_PREFIX: &str = "agentmind-";
/// How long an invite works.
pub const INVITE_LIFE: Duration = Duration::from_secs(10 * 60);
const INTERVAL: Duration = Duration::from_secs(30);
const CONNECT_WAIT: Duration = Duration::from_secs(10);
/// For someone we do not know yet.
const HELLO_WAIT: Duration = Duration::from_secs(10);
const MESSAGE_WAIT: Duration = Duration::from_secs(60);

/// Room for a full batch of changes even if every character has to be escaped.
const MAX_BATCH: usize = 8 * 1024 * 1024;
const MAX_SHORT: usize = 4 * 1024;
/// Room for the ids of every computer a team can have had.
const MAX_HELLO: usize = 128 * 1024;
const MAX_ASK: usize = 512 * 1024;
const MAX_ANSWER: usize = 16 * 1024 * 1024;
const MAX_DIFF: usize = 1024 * 1024;
/// The same limit as `MAX_BYTES` in agentmind-messaging.
const MAX_TEXT: usize = 30_000;
/// The most characters a computer's name keeps.
pub const MAX_NAME: usize = 60;
/// Ends the error of a request that may have arrived.
pub const RETRY: &str = "It is safe to try again.";
/// Ends the error of a computer that did not answer.
pub const OFFLINE: &str = "is offline. Try again when AgentMind is open there.";
const NOT_ACCEPTED: &str = "this computer does not accept requests";
/// Connections that have not shown yet that they belong to the team, and connections of one teammate.
const MAX_STRANGERS: usize = 32;
const MAX_OPEN: usize = 16;
/// Follow-ups and tasks from one teammate in a week.
const MAX_REQUESTS: i64 = 1000;
const REFUSED: VarInt = VarInt::from_u32(1);
const REMOVED: VarInt = VarInt::from_u32(2);

/// What one computer can do right now.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Live {
    /// Running sessions only.
    pub sessions: Vec<LiveSession>,
    /// Project folders a new task may start in.
    pub folders: Vec<String>,
    /// Agents installed on the computer.
    pub agents: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveSession {
    pub agent: String,
    /// The graph's node id without its `session:` prefix, as everywhere in this crate.
    pub session: String,
    /// None when the agent does not say.
    pub busy: Option<bool>,
    /// What the session waits for the user to do.
    pub needs_you: Option<String>,
    pub can_send: bool,
    /// Why `can_send` is false, as a sentence for the user.
    pub blocked: Option<String>,
}

/// What the app does with requests from teammates. An `Err` must mean nothing was started.
/// Called on a thread that may block. The defaults refuse everything.
pub trait Handler: Send + Sync + 'static {
    /// Queues a follow-up and returns its queue id. Keep the sender's id with it, so that it ends with a removal.
    fn follow_up(&self, _session: &str, _text: &str, _sender: &Peer) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Starts a task and returns the new session id. `folder` and `agent` are ones `live` listed.
    fn new_task(&self, _agent: &str, _folder: &str, _text: &str, _sender: &Peer) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    fn live(&self) -> Live {
        Live::default()
    }
    /// The app finds the folder of one of its own sessions; a teammate never names a folder.
    fn changed_files(&self, _session: &str, _scope: &Scope) -> Result<Vec<FileChange>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// `file` is one that `changed_files` returned for the same session and scope.
    fn diff(&self, _session: &str, _scope: &Scope, _file: &FileChange) -> Result<Diff, String> {
        Err(NOT_ACCEPTED.into())
    }
}

impl Handler for () {}

#[derive(Serialize, Deserialize)]
enum Ask {
    Live,
    ChangedFiles { session: String, scope: Scope },
    Diff { session: String, scope: Scope, path: String },
    FollowUp { request: String, session: String, text: String },
    NewTask { request: String, agent: String, folder: String, text: String },
}

/// What each side says first on a sync connection.
#[derive(Serialize, Deserialize)]
struct Hello {
    /// How far it has read the other side's changes.
    cursor: i64,
    name: String,
    members: Vec<String>,
    removed: Vec<String>,
}

/// What became of an invite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Invited {
    Waiting,
    Used,
    /// Its time ran out, or a computer was removed.
    Ended,
}

/// How this computer stands with another one of the team.
#[derive(Debug, Default, Clone, PartialEq)]
pub enum Link {
    /// It was not reached yet since AgentMind started here.
    #[default]
    Connecting,
    /// Everything it has is on its way here for the first time, and this many percent have arrived.
    FirstSync(u8),
    Online,
    /// AgentMind is closed there, or one of the two computers has no network.
    Offline,
    /// It no longer knows this computer, because somebody removed it from the team.
    Removed,
    /// It can be reached, but the two cannot work together. A sentence for the user.
    Stopped(String),
}

impl Link {
    pub fn online(&self) -> bool {
        matches!(self, Self::FirstSync(_) | Self::Online)
    }

    /// Why the computer with this name cannot be used, as a sentence.
    pub fn problem(&self, name: &str) -> Option<String> {
        match self {
            Self::Offline => Some(format!("{name} {OFFLINE}")),
            Self::Removed => Some(format!("{name} no longer knows this computer. Ask for a new invite.")),
            Self::Stopped(why) => Some(why.clone()),
            Self::Connecting | Self::FirstSync(_) | Self::Online => None,
        }
    }
}

/// Makes the way to the other computers.
pub type Network = Arc<dyn Fn() -> Builder + Send + Sync>;

/// Straight to the other computer where that works, otherwise through iroh's public relays.
pub fn internet() -> Network {
    Arc::new(|| Endpoint::builder(presets::N0))
}

/// This computer's place in the team.
pub struct Team {
    data: PathBuf,
    network: Network,
    /// Nothing is open until there is a team, or an invite to make or accept one. The file holds the key and
    /// the lock that stops a second copy from using it.
    net: tokio::sync::Mutex<Option<(Endpoint, File)>>,
    store: Arc<Mutex<Store>>,
    handler: Arc<dyn Handler>,
    /// When each was made, and how many computers had been removed by then. Kept in memory only, so an invite also
    /// ends when the app closes.
    invites: Mutex<HashMap<String, (SystemTime, usize)>>,
    /// The secrets of invites that let a computer in.
    used: Mutex<HashSet<String>>,
    /// Connections to peers, so that they can be counted, and closed when a peer is removed.
    open: Mutex<Vec<(String, WeakConnectionHandle)>>,
    /// Reading a peer twice at once would fetch the same data twice.
    pulls: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Requests run one at a time, so a retry waits for the first try to finish.
    requests: tokio::sync::Mutex<()>,
    /// One for each connection that has not shown yet that it belongs to the team.
    strangers: Arc<Semaphore>,
    wake: watch::Sender<()>,
    closed: watch::Sender<bool>,
}

impl Team {
    /// Uses the computer's key in an existing data folder, and makes one when it is first needed.
    pub fn open(data: &Path, store: Arc<Mutex<Store>>, handler: impl Handler, network: Network) -> Arc<Self> {
        Arc::new(Self {
            data: data.into(),
            network,
            net: tokio::sync::Mutex::default(),
            store,
            handler: Arc::new(handler),
            invites: Mutex::default(),
            used: Mutex::default(),
            open: Mutex::default(),
            pulls: Mutex::default(),
            requests: tokio::sync::Mutex::default(),
            strangers: Arc::new(Semaphore::new(MAX_STRANGERS)),
            wake: watch::Sender::new(()),
            closed: watch::Sender::new(false),
        })
    }

    async fn endpoint(&self) -> Res<Endpoint> {
        let mut net = self.net.lock().await;
        if *self.closed.borrow() {
            return Err("Team sync was stopped.".into());
        }
        if let Some((endpoint, _)) = &*net {
            return Ok(endpoint.clone());
        }
        let (key, file) = machine_key(&self.data.join("machine.key"))?;
        // One stream is all we ever need from the other side. The window grows once we know who it is.
        let limits = QuicTransportConfig::builder()
            .max_concurrent_bidi_streams(VarInt::from_u32(1))
            .max_concurrent_uni_streams(VarInt::from_u32(0))
            .datagram_receive_buffer_size(None)
            .receive_window(VarInt::from_u32(64 * 1024))
            .build();
        let alpns = [JOIN, SYNC, ASK].map(<[u8]>::to_vec).to_vec();
        let endpoint = (self.network)().secret_key(key).alpns(alpns).transport_config(limits).bind().await?;
        *net = Some((endpoint.clone(), file));
        self.wake.send_replace(());
        Ok(endpoint)
    }

    /// Syncs with everyone now, for example because this computer has a new name.
    pub fn tell(&self) {
        self.wake.send_replace(());
    }

    pub async fn name(&self) -> Res<String> {
        self.db(|s| name(s)).await
    }

    pub async fn peers(&self) -> Res<Vec<Peer>> {
        self.db(|s| Ok(s.peers()?)).await
    }

    /// Removes a computer from the whole team for good, for example a stolen one. Computers that are offline
    /// follow when they next sync. It can only come back with a new invite, as a new computer.
    /// The copy of the graph it already has cannot be taken back or erased.
    pub async fn remove(&self, computer: &str) -> Res<()> {
        if self.peer(computer).await?.is_none() {
            return Err("That computer is not in the team.".into());
        }
        let id = [computer.to_string()];
        self.shut_out(&self.db(move |s| Ok(s.update_team(&[], &id)?)).await?);
        Ok(())
    }

    fn shut_out(&self, removed: &[String]) {
        if removed.is_empty() {
            return;
        }
        // The removed computer may have seen an invite that nobody used yet.
        held(&self.invites).clear();
        held(&self.open).retain(|(id, conn)| {
            let Some(conn) = conn.upgrade() else { return false };
            if removed.contains(id) {
                conn.close(REFUSED, b"");
            }
            !removed.contains(id)
        });
        // Tell the others now instead of at the next interval.
        self.wake.send_replace(());
    }

    /// A secret that lets one computer join within ten minutes, while `run` is running here.
    pub async fn invite(&self) -> Res<String> {
        let endpoint = self.endpoint().await?;
        // Without internet the invite still works on the same network.
        let _ = timeout(Duration::from_secs(5), endpoint.online()).await;
        let secret = random_id();
        let invite = serde_json::to_vec(&(endpoint.addr(), &secret))?;
        let removed = self.db(|s| Ok(s.removed()?.len())).await?;
        held(&self.invites).insert(secret, (SystemTime::now(), removed));
        Ok(format!("{INVITE_PREFIX}{}", BASE64URL_NOPAD.encode(&invite)))
    }

    /// What became of an invite made here. A removal ends every invite, because the removed computer may have seen it.
    pub async fn invited(&self, invite: &str) -> Res<Invited> {
        let (_, secret) = read_invite(invite).ok_or("That is not an invite.")?;
        let removed = self.db(|s| Ok(s.removed()?.len())).await?;
        if held(&self.invites).get(&secret).is_some_and(|invite| still_works(invite, removed)) {
            return Ok(Invited::Waiting);
        }
        Ok(if held(&self.used).contains(&secret) { Invited::Used } else { Invited::Ended })
    }

    /// Ends an invite made here that nobody used yet.
    pub fn cancel(&self, invite: &str) {
        if let Some((_, secret)) = read_invite(invite) {
            held(&self.invites).remove(&secret);
        }
    }

    /// Joins the computer that made the invite, and with it its team. Returns its name.
    pub async fn join(&self, invite: &str) -> Res<String> {
        let (addr, secret) = read_invite(invite).ok_or("This is not a complete AgentMind invite. Copy the whole invite and try again.")?;
        let id = addr.id.to_string();
        if self.db(|s| Ok(s.removed()?)).await?.contains(&id) {
            return Err("The computer that made this invite was removed from the team. Make the invite on this computer instead.".into());
        }
        for last_try in [false, true] {
            let endpoint = self.endpoint().await?;
            if addr.id == endpoint.id() {
                return Err("This invite was made on this computer. Paste it on the other one.".into());
            }
            let conn = match timeout(CONNECT_WAIT, endpoint.connect(addr.clone(), JOIN)).await {
                Ok(Ok(conn)) => conn,
                _ => return Err("Could not reach the computer that made this invite. Check that AgentMind is open there.".into()),
            };
            let me = self.name().await?;
            let reply: Res<String> = async {
                let (mut tx, mut rx) = conn.open_bi().await?;
                send(&mut tx, &(&secret, me)).await?;
                receive(&mut rx, MAX_SHORT).await
            }
            .await;
            let name = match reply {
                Ok(name) => clean_name(&name),
                // This computer was removed once, and its old key stays shut out for good.
                Err(_) if closed_with(&conn, REMOVED) && !last_try => {
                    self.renew_key().await?;
                    continue;
                }
                Err(_) if closed_with(&conn, REFUSED) => return Err("This invite was already used or has expired. Ask for a new one.".into()),
                Err(_) => return Err("The connection dropped while joining. Ask for a new invite and try again.".into()),
            };
            self.add_peer(id, name.clone()).await?;
            conn.close(VarInt::from_u32(0), b"");
            return Ok(name);
        }
        Err("This invite does not work on this computer. Ask for a new one.".into())
    }

    async fn renew_key(&self) -> Res<()> {
        if let Some((endpoint, mut file)) = self.net.lock().await.take() {
            endpoint.close().await;
            write_key(&mut file, &SecretKey::generate())?;
        }
        Ok(())
    }

    /// Asks one computer which sessions are running and where a new task could start.
    pub async fn live(&self, computer: &str) -> Res<Live> {
        self.ask(computer, &Ask::Live).await
    }

    /// Queues a follow-up on the computer that owns the session and returns its queue id. `computer` and
    /// `session` come from `Store::owner`, `request` from `random_id`; reuse it when retrying the same
    /// follow-up so it is queued once.
    pub async fn follow_up(&self, computer: &str, request: &str, session: &str, text: &str) -> Res<String> {
        let (request, session, text) = (request.into(), session.into(), text.into());
        self.ask(computer, &Ask::FollowUp { request, session, text }).await
    }

    /// Starts a task on one computer and returns the new session id. `request` works as in `follow_up`.
    pub async fn new_task(&self, computer: &str, request: &str, agent: &str, folder: &str, text: &str) -> Res<String> {
        let (request, agent, folder, text) = (request.into(), agent.into(), folder.into(), text.into());
        self.ask(computer, &Ask::NewTask { request, agent, folder, text }).await
    }

    /// The files a session changed, read on the computer that owns the session.
    pub async fn changed_files(&self, computer: &str, session: &str, scope: Scope) -> Res<Vec<FileChange>> {
        self.ask(computer, &Ask::ChangedFiles { session: session.into(), scope }).await
    }

    /// The changes in one of the files `changed_files` listed, by its `path`.
    pub async fn diff(&self, computer: &str, session: &str, scope: Scope, path: &str) -> Res<Diff> {
        self.ask(computer, &Ask::Diff { session: session.into(), scope, path: path.into() }).await
    }

    /// Accepts teammates and keeps every known peer in sync until `close` is called.
    /// Without a team it only waits. Problems are logged and tried again.
    pub async fn run(self: Arc<Self>) {
        let (mut tasks, mut known) = (JoinSet::new(), HashSet::new());
        let (mut wake, mut closed) = (self.wake.subscribe(), self.closed.subscribe());
        let (mut seen, mut last_error) = (SystemTime::now(), String::new());
        while !*closed.borrow_and_update() {
            let ready: Res<Option<Endpoint>> = async {
                let peers = self.peers().await?;
                let teamless = peers.is_empty();
                for peer in peers {
                    if known.insert(peer.id.clone()) {
                        tasks.spawn(self.clone().keep_synced(peer.id));
                    }
                }
                let open = self.net.lock().await.as_ref().map(|(endpoint, _)| endpoint.clone());
                if open.is_some() || teamless { Ok(open) } else { self.endpoint().await.map(Some) }
            }
            .await;
            let endpoint = ready.unwrap_or_else(|e| {
                log_once(&mut last_error, format!("team sync cannot start: {e}"));
                None
            });
            // Timers stop while a laptop sleeps but the clock does not, so a jump means we just woke up.
            if seen.elapsed().is_ok_and(|gap| gap > INTERVAL * 2) {
                if let Some(endpoint) = &endpoint {
                    endpoint.network_change().await;
                }
                self.wake.send_replace(());
            }
            seen = SystemTime::now();
            let accept = async {
                match &endpoint {
                    Some(endpoint) => endpoint.accept().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                // None means that it was closed, to end or to change the key.
                Some(incoming) = accept => match self.strangers.clone().try_acquire_owned() {
                    Ok(place) => { let team = self.clone(); tasks.spawn(async { team.answer(incoming, place).await; None }); }
                    Err(_) => incoming.refuse(),
                },
                Some(done) = tasks.join_next() => {
                    if let Ok(Some(id)) = done { known.remove(&id); }
                }
                _ = wake.changed() => {}
                _ = closed.changed() => {}
                _ = sleep(INTERVAL) => {}
            }
        }
    }

    /// Ends `run` and all connections politely. After this, `open` can be called again.
    pub async fn close(&self) {
        self.closed.send_replace(true);
        if let Some((endpoint, _file)) = self.net.lock().await.take() {
            endpoint.close().await;
        }
    }

    /// Ends, returning the id, when the computer is no longer in the team.
    async fn keep_synced(self: Arc<Self>, id: String) -> Option<String> {
        let (mut wake, mut now, mut last_error) = (self.wake.subscribe(), true, String::new());
        loop {
            if let Ok(None) = self.peer(&id).await {
                return Some(id);
            }
            // One connection carries both directions, so on the timer only one side needs to call.
            let calls = self.endpoint().await.is_ok_and(|endpoint| endpoint.id().to_string() < id);
            if now || calls {
                match self.sync_with(&id).await {
                    Ok(()) => last_error.clear(),
                    Err(e) => log_once(&mut last_error, e.to_string()),
                }
            }
            now = tokio::select! {
                _ = wake.changed() => true,
                _ = sleep(INTERVAL) => false,
            };
        }
    }

    async fn sync_with(&self, id: &str) -> Res<()> {
        let (conn, peer) = self.connect(id, SYNC).await?;
        let done = self.exchange(&conn, id).await;
        if done.is_err() && closed_with(&conn, REFUSED) {
            return Err(not_joined(&peer.name));
        }
        conn.close(VarInt::from_u32(0), b"");
        done.map_err(|e| format!("sync with {} stopped and will resume: {e}", peer.name).into())
    }

    async fn connect(&self, id: &str, protocol: &[u8]) -> Res<(Connection, Peer)> {
        let peer = self.peer(id).await?.ok_or("This computer has not joined that computer. Ask its user for an invite.")?;
        let endpoint = self.endpoint().await?;
        match timeout(CONNECT_WAIT, endpoint.connect(id.parse::<EndpointId>()?, protocol)).await {
            Ok(Ok(conn)) => match self.admitted(&conn).await? {
                Some(peer) => Ok((conn, peer)),
                None => Err(format!("{} was removed from the team.", peer.name).into()),
            },
            _ => Err(format!("{} {OFFLINE}", peer.name).into()),
        }
    }

    /// Who is on the other end, or None if it is not in the team. Everything but joining starts here.
    async fn admitted(&self, conn: &Connection) -> Res<Option<Peer>> {
        let id = conn.remote_id().to_string();
        {
            // Listed before the check, so a removal at this very moment is either seen below or closes it.
            let mut open = held(&self.open);
            open.retain(|(_, conn)| conn.upgrade().is_some_and(|conn| conn.close_reason().is_none()));
            if open.iter().filter(|(other, _)| *other == id).count() >= MAX_OPEN {
                return Err("a teammate has too many connections open at once".into());
            }
            open.push((id.clone(), conn.weak_handle()));
        }
        let peer = self.peer(&id).await?;
        if peer.is_some() {
            if !self.db(|s| Ok(is_clean(s))).await? {
                return Err("nothing is shared until the secret filter has cleaned the knowledge graph".into());
            }
            conn.set_receive_window(VarInt::from_u32(8 * 1024 * 1024));
        }
        Ok(peer)
    }

    async fn answer(self: Arc<Self>, incoming: Incoming, place: OwnedSemaphorePermit) {
        let Ok(Ok(conn)) = timeout(HELLO_WAIT, incoming).await else { return };
        if conn.alpn() == JOIN {
            if let Err(code) = self.admit(&conn).await {
                return conn.close(code, b"");
            }
            drop(place);
        } else {
            let id = conn.remote_id().to_string();
            let peer = match self.admitted(&conn).await {
                Ok(Some(peer)) => peer,
                Ok(None) => return conn.close(REFUSED, b""),
                Err(e) => return eprintln!("agentmind: {e}"),
            };
            drop(place);
            let done = if conn.alpn() == SYNC { self.exchange(&conn, &id).await } else { self.reply(&conn, peer).await };
            if let Err(e) = done {
                return eprintln!("agentmind: a teammate's connection stopped: {e}");
            }
        }
        // The caller closes once it has everything; closing here could cut off the last bytes.
        let _ = timeout(MESSAGE_WAIT, conn.closed()).await;
    }

    /// Lets a computer join that has an invite. The error is the reason to close with.
    async fn admit(&self, conn: &Connection) -> Result<(), VarInt> {
        // Another process can remove a computer too, and that one may have seen the invite.
        let removed = self.db(|s| Ok(s.removed()?)).await.map_err(|_| REFUSED)?;
        held(&self.invites).retain(|_, invite| still_works(invite, removed.len()));
        if held(&self.invites).is_empty() {
            return Err(REFUSED);
        }
        let id = conn.remote_id().to_string();
        let join = async {
            let (mut tx, mut rx) = conn.accept_bi().await?;
            let (secret, name): (String, String) = receive(&mut rx, MAX_SHORT).await?;
            // Checked first, because the computer tries again with a new key and the same invite.
            if held(&self.invites).contains_key(&secret) && removed.contains(&id) {
                return Ok(Err(REMOVED));
            }
            {
                let mut invites = held(&self.invites);
                if invites.remove(&secret).is_none() {
                    return Ok(Err(REFUSED));
                }
                held(&self.used).insert(secret);
            }
            self.add_peer(id, clean_name(&name)).await?;
            send(&mut tx, &self.name().await?).await?;
            Ok::<_, Error>(Ok(()))
        };
        timeout(HELLO_WAIT, join).await.map_err(|_| REFUSED)?.map_err(|_| REFUSED)?
    }

    async fn add_peer(&self, id: String, name: String) -> Res<()> {
        self.db(move |s| {
            s.update_team(std::slice::from_ref(&id), &[])?;
            Ok(s.name_peer(&id, &name)?)
        })
        .await?;
        self.wake.send_replace(());
        Ok(())
    }

    /// Both sides send what the other is missing at the same time.
    async fn exchange(&self, conn: &Connection, id: &str) -> Res<()> {
        tokio::try_join!(self.give(conn, id), self.take(conn, id))?;
        Ok(())
    }

    async fn give(&self, conn: &Connection, id: &str) -> Res<()> {
        let (mut tx, mut rx) = conn.accept_bi().await?;
        let hello: Hello = receive(&mut rx, MAX_HELLO).await?;
        let mut after = hello.cursor;
        self.learn(id, hello).await?;
        loop {
            let peer = id.to_string();
            let batch = self.db(move |s| {
                s.cursor(&peer)?; // Fails once the computer is removed, also by another process.
                Ok(s.changes(after)?)
            });
            let batch = batch.await?;
            send(&mut tx, &(&batch.rows, batch.cursor, batch.more)).await?;
            if !batch.more {
                break;
            }
            after = batch.cursor;
        }
        // They finish their side once everything is stored. Closing sooner could cut off the last batch.
        let _ = rx.read_to_end(0).await;
        Ok(())
    }

    /// Takes over what a teammate knows about who is in the team.
    async fn learn(&self, id: &str, hello: Hello) -> Res<()> {
        let me = self.endpoint().await?.id().to_string();
        let others = |mut ids: Vec<String>| {
            // One key can be written in more than one way.
            ids.retain(|id| *id != me && id.parse::<EndpointId>().is_ok_and(|key| key.to_string() == *id));
            ids
        };
        let (id, name, members, removed) = (id.to_string(), clean_name(&hello.name), others(hello.members), others(hello.removed));
        let (dropped, grew) = self
            .db(move |s| {
                s.name_peer(&id, &name)?;
                let before = s.peers()?.len();
                let dropped = s.update_team(&members, &removed)?;
                Ok((dropped, s.peers()?.len() > before))
            })
            .await?;
        self.shut_out(&dropped);
        if grew {
            self.wake.send_replace(());
        }
        Ok(())
    }

    async fn take(&self, conn: &Connection, id: &str) -> Res<()> {
        let lock = held(&self.pulls).entry(id.to_string()).or_default().clone();
        let _one_at_a_time = lock.lock().await;
        let peer = id.to_string();
        let hello = self.db(move |s| {
            let members = s.peers()?.into_iter().map(|p| p.id).collect();
            Ok(Hello { cursor: s.cursor(&peer)?, name: name(s)?, members, removed: s.removed()? })
        });
        let (mut tx, mut rx) = conn.open_bi().await?;
        send(&mut tx, &hello.await?).await?;
        loop {
            let (rows, cursor, more) = receive(&mut rx, MAX_BATCH).await?;
            let (peer, batch) = (id.to_string(), Batch { rows, cursor, more });
            self.db(move |s| s.apply(&peer, &batch)).await?;
            if !more {
                return Ok(());
            }
        }
    }

    async fn ask<T: DeserializeOwned>(&self, computer: &str, ask: &Ask) -> Res<T> {
        check(ask)?;
        let (conn, peer) = self.connect(computer, ASK).await?;
        let reply: Res<Result<T, String>> = async {
            let (mut tx, mut rx) = conn.open_bi().await?;
            send(&mut tx, &clean(ask)?).await?;
            receive(&mut rx, MAX_ANSWER).await
        }
        .await;
        let reply = match reply {
            Ok(reply) => reply.map_err(|e| format!("{}: {e}", peer.name).into()),
            Err(_) if closed_with(&conn, REFUSED) => Err(not_joined(&peer.name)),
            Err(_) => Err(format!("The connection to {} dropped before it answered. {RETRY}", peer.name).into()),
        };
        conn.close(VarInt::from_u32(0), b"");
        reply
    }

    async fn reply(&self, conn: &Connection, peer: Peer) -> Res<()> {
        let (mut tx, mut rx) = conn.accept_bi().await?;
        let ask: Ask = receive(&mut rx, MAX_ASK).await?;
        let answer = match check(&ask) {
            Err(e) => Err(e.to_string()),
            Ok(()) if matches!(ask, Ask::FollowUp { .. } | Ask::NewTask { .. }) => self.carry_out(ask, peer).await?.map(Value::from),
            Ok(()) => {
                let handler = self.handler.clone();
                tokio::task::spawn_blocking(move || look_up(&*handler, ask)).await?
            }
        };
        send(&mut tx, &clean(&answer)?).await
    }

    /// The request is written down before the handler runs, so a crash can lose it but never repeat it.
    async fn carry_out(&self, ask: Ask, peer: Peer) -> Res<Result<String, String>> {
        let (Ask::FollowUp { request, .. } | Ask::NewTask { request, .. }) = &ask else { return Err("not a message".into()) };
        let (id, request) = (peer.id.clone(), request.clone());
        let _one_at_a_time = self.requests.lock().await;
        let (i, r) = (id.clone(), request.clone());
        let earlier = self.db(move |s| {
            s.cursor(&i)?; // Fails if the computer was removed while this waited.
            let earlier = s.begin_request(&i, &r)?;
            if earlier.is_none() && s.requests(&i)? > MAX_REQUESTS {
                s.end_request(&i, &r, None)?;
                return Ok(Err("it has received too many requests from this computer this week".to_string()));
            }
            Ok(Ok(earlier))
        });
        let earlier = match earlier.await? {
            Ok(earlier) => earlier,
            Err(e) => return Ok(Err(e)),
        };
        match earlier {
            Some(reply) if reply.is_empty() => {
                return Ok(Err("this was received earlier but may not have finished. Check there before sending it again".into()));
            }
            Some(reply) => return Ok(Ok(reply)),
            None => {}
        }
        let handler = self.handler.clone();
        let done = tokio::task::spawn_blocking(move || match &ask {
            Ask::NewTask { agent, folder, text, .. } => {
                let live = handler.live();
                if !live.agents.contains(agent) || !live.folders.contains(folder) {
                    return Err("that agent or project folder is not available there".to_string());
                }
                handler.new_task(agent, folder, text, &peer)
            }
            Ask::FollowUp { session, text, .. } => handler.follow_up(session, text, &peer),
            _ => Err(NOT_ACCEPTED.into()),
        })
        .await?;
        let reply = done.clone().ok();
        self.db(move |s| Ok(s.end_request(&id, &request, reply.as_deref())?)).await?;
        Ok(done)
    }

    async fn peer(&self, id: &str) -> Res<Option<Peer>> {
        Ok(self.peers().await?.into_iter().find(|p| p.id == id))
    }

    async fn db<T: Send + 'static>(&self, f: impl FnOnce(&mut Store) -> Res<T> + Send + 'static) -> Res<T> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || f(&mut held(&store))).await?
    }
}

/// Answers what only reads. Nothing here needs to be remembered for a retry.
fn look_up(handler: &dyn Handler, ask: Ask) -> Result<Value, String> {
    let answer = match ask {
        Ask::Live => serde_json::to_value(handler.live()),
        Ask::ChangedFiles { session, scope } => serde_json::to_value(handler.changed_files(&session, &scope)?),
        Ask::Diff { session, scope, path } => {
            let files = handler.changed_files(&session, &scope)?;
            let file = files.iter().find(|f| f.path == path).ok_or("that file has no changes in this session")?;
            serde_json::to_value(shorten(handler.diff(&session, &scope, file)?))
        }
        _ => return Err(NOT_ACCEPTED.into()),
    };
    let answer = answer.map_err(|e| e.to_string())?;
    // Half, because marking removed secrets can make the text longer.
    if answer.to_string().len() > MAX_ANSWER / 2 {
        return Err("there are too many changes to send".into());
    }
    Ok(answer)
}

/// Cuts a diff to a size that can be sent, and hides private keys: they span lines, but lines are cleaned one by one.
fn shorten(mut diff: Diff) -> Diff {
    let mut room = MAX_DIFF;
    for hunk in &mut diff.hunks {
        let has_key = hunk.lines.iter().any(|l| l.text.contains("PRIVATE KEY-----"));
        // After the numbers, git repeats a line from above. That can be part of a key, which has no spaces.
        let above = hunk.heading.splitn(3, "@@").nth(2).unwrap_or("").len();
        let start = hunk.heading.len() - above;
        if has_key || !hunk.heading[start..].trim().contains(' ') {
            hunk.heading.truncate(start);
        }
        hunk.lines.retain_mut(|line| {
            if has_key {
                line.text = "[secret removed: private key]".into();
            }
            // Each line also carries about 50 bytes of numbers and names.
            let size = line.text.len() + 50;
            let fits = size <= room;
            room = if fits { room - size } else { 0 };
            diff.cut |= !fits;
            fits
        });
    }
    // A changed file mode is a sentence without lines.
    diff.hunks.retain(|h| !h.lines.is_empty() || !h.heading.starts_with("@@"));
    diff
}

/// Every request and answer passes through here on its way out, because it does not pass through the graph.
fn clean(message: &impl Serialize) -> Res<Value> {
    fn walk(value: &mut Value) {
        match value {
            Value::String(text) => *text = agentmind::secrets::clean(text),
            Value::Array(items) => items.iter_mut().for_each(walk),
            Value::Object(fields) => fields.values_mut().for_each(walk),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(message)?;
    walk(&mut value);
    Ok(value)
}

/// Whether the graph was cleaned with the current secret rules. Until then nothing is shared.
fn is_clean(store: &Store) -> bool {
    let cleaned: Result<String, _> = store.conn.query_row("SELECT value FROM meta WHERE key = 'secret_rules'", [], |r| r.get(0));
    cleaned.is_ok_and(|rules| rules.parse().is_ok_and(|rules: u32| rules >= agentmind::secrets::RULES))
}

fn read_invite(invite: &str) -> Option<(EndpointAddr, String)> {
    let code = invite.trim().strip_prefix(INVITE_PREFIX)?;
    serde_json::from_slice(&BASE64URL_NOPAD.decode(code.as_bytes()).ok()?).ok()
}

fn still_works((made, then): &(SystemTime, usize), removed: usize) -> bool {
    *then == removed && made.elapsed().is_ok_and(|age| age < INVITE_LIFE)
}

/// The name teammates see for this computer.
pub fn name(store: &Store) -> Res<String> {
    static FIRST: OnceLock<String> = OnceLock::new();
    Ok(clean_name(&store.my_name()?.unwrap_or_else(|| FIRST.get_or_init(first_name).clone())))
}

pub fn set_name(store: &Store, name: &str) -> Res<()> {
    Ok(store.set_my_name(&clean_name(name))?)
}

/// Until the person picks one. The account alone would name all computers of one person the same.
fn first_name() -> String {
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    let computer = if cfg!(target_os = "macos") {
        let said = std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output();
        // Already names the person, as in "Ana's MacBook Pro".
        match said.map(|said| String::from_utf8_lossy(&said.stdout).trim().to_string()) {
            Ok(name) if !name.is_empty() => return name,
            _ => String::new(),
        }
    } else {
        std::env::var("COMPUTERNAME").or_else(|_| std::fs::read_to_string("/proc/sys/kernel/hostname")).unwrap_or_default()
    };
    [user.trim(), computer.trim()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" on ")
}

fn log_once(last: &mut String, error: String) {
    if *last != error {
        eprintln!("agentmind: {error}");
        *last = error;
    }
}

/// 256 random bits, for invites and request ids.
pub fn random_id() -> String {
    // iroh already brings the system's secure random source.
    HEXLOWER.encode(&SecretKey::generate().to_bytes())
}

fn check(ask: &Ask) -> Res<()> {
    let (request, text, names) = match ask {
        Ask::Live => return Ok(()),
        Ask::ChangedFiles { scope, .. } | Ask::Diff { scope, .. } => {
            // The hash ends up on a git command line.
            return match scope {
                Scope::Commit(hash) if !(4..=64).contains(&hash.len()) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    Err("That is not a commit.".into())
                }
                _ => Ok(()),
            };
        }
        Ask::FollowUp { request, session, text } => (request, text, session.len()),
        Ask::NewTask { request, agent, folder, text } => (request, text, agent.len() + folder.len()),
    };
    if text.trim().is_empty() {
        return Err("The message is empty.".into());
    }
    if text.len() > MAX_TEXT {
        return Err(format!("The message is too long. The limit is {MAX_TEXT} bytes.").into());
    }
    if request.is_empty() || request.len() > 100 || names > 8 * 1024 {
        return Err("The request is not valid.".into());
    }
    Ok(())
}

fn closed_with(conn: &Connection, code: VarInt) -> bool {
    use iroh::endpoint::ConnectionError::ApplicationClosed;
    matches!(conn.close_reason(), Some(ApplicationClosed(close)) if close.error_code == code)
}

fn not_joined(name: &str) -> Error {
    format!("{name} no longer knows this computer. Ask for a new invite.").into()
}

fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    match name.trim() {
        "" => "Unnamed computer".into(),
        name => name.into(),
    }
}

async fn send(tx: &mut SendStream, message: &impl Serialize) -> Res<()> {
    let bytes = serde_json::to_vec(message)?;
    timeout(MESSAGE_WAIT, async {
        tx.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
        tx.write_all(&bytes).await
    })
    .await??;
    Ok(())
}

async fn receive<T: DeserializeOwned>(rx: &mut RecvStream, max: usize) -> Res<T> {
    let bytes = timeout(MESSAGE_WAIT, async {
        let mut len = [0; 4];
        rx.read_exact(&mut len).await?;
        let len = u32::from_be_bytes(len) as usize;
        if len > max {
            return Err("the message is too large".into());
        }
        let mut bytes = vec![0; len];
        rx.read_exact(&mut bytes).await?;
        Ok::<_, Error>(bytes)
    })
    .await??;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Reads this computer's key, or makes one the first time.
fn machine_key(path: &Path) -> Res<(SecretKey, File)> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    // On Windows the user's profile folder already keeps other users out.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    // Some network drives have no file locks; sync still works there.
    if let Err(TryLockError::WouldBlock) = file.try_lock() {
        return Err("AgentMind is already running on this computer.".into());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    if bytes.is_empty() {
        let key = SecretKey::generate();
        write_key(&mut file, &key)?;
        return Ok((key, file));
    }
    let bytes: [u8; 32] = bytes.try_into().map_err(|_| "The file machine.key is damaged. Delete it and join your team again.")?;
    Ok((SecretKey::from_bytes(&bytes), file))
}

fn write_key(file: &mut File, key: &SecretKey) -> std::io::Result<()> {
    file.rewind()?;
    file.write_all(&key.to_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests;
