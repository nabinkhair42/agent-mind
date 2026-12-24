//! Encrypted peer-to-peer sync of the knowledge graph between teammates.
//!
//! Computers connect directly with iroh and prove who they are with their key. Everything except joining is
//! refused unless the other computer is in the team. Each one sends only its own rows, so the connection
//! also proves whose rows they are.

use agentmind::store::{Store, held};
use agentmind::team::{Batch, Peer};
use agentmind_changes::{Diff, FileChange, Scope};
use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use iroh::endpoint::{Builder, ConnectError, Connection, ConnectionError, Incoming, QuicTransportConfig, RecvStream, SendStream, VarInt, WeakConnectionHandle, default_relay_mode, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl, SecretKey, TransportAddr, Watcher};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Res<T> = Result<T, Error>;

// A higher number whenever the messages change, so that an older AgentMind is recognized instead of misread.
const JOIN: &[u8] = b"agentmind/join/5";
const SYNC: &[u8] = b"agentmind/sync/5";
const ASK: &[u8] = b"agentmind/ask/5";

const INVITE_PREFIX: &str = "agentmind-";
/// How long an invite works.
pub const INVITE_LIFE: Duration = Duration::from_secs(10 * 60);
/// Between two syncs with a teammate that nothing was heard from. News makes it sooner.
const INTERVAL: Duration = Duration::from_secs(5 * 60);
/// Between two questions to a teammate about what its sessions do. It calls by itself when that changes, so this only
/// finds what was missed.
const LIVE: Duration = Duration::from_secs(30);
/// Between two looks at whether this computer slept or moved to another network.
const LOOK: Duration = Duration::from_secs(5);
/// Until a computer that is offline is tried again. It calls by itself when it is back.
const AGAIN: Duration = Duration::from_secs(10);
/// The longest pause for one that nobody here ever met. It may not exist.
const SELDOM: Duration = Duration::from_secs(10 * 60);
/// News that comes within this time travels together.
const TOGETHER: Duration = Duration::from_millis(200);
const CONNECT_WAIT: Duration = Duration::from_secs(10);
/// How long a computer can be silent before it counts as offline. A change of network usually takes less.
const SILENCE: Duration = Duration::from_secs(15);
/// Between two signs of life on a connection that is not used. Fewer wake a laptop less often.
const ALIVE: Duration = Duration::from_secs(7);
/// For the first contact with a relay, without which an invite works on the same network only. iroh alone looks for one for
/// 3 seconds, and connects after that.
const RELAY_WAIT: Duration = Duration::from_secs(10);
/// For the first words of a computer that wants to join. It sends them at once, and tries again when they are lost.
const KNOCK_WAIT: Duration = Duration::from_secs(3);
/// For someone we do not know yet.
const HELLO_WAIT: Duration = Duration::from_secs(10);
const MESSAGE_WAIT: Duration = Duration::from_secs(60);

/// Room for a full batch of changes even if every character has to be escaped.
const MAX_BATCH: usize = 8 * 1024 * 1024;
const MAX_SHORT: usize = 4 * 1024;
/// Room for every computer a team can have had, each with a name and a few addresses.
const MAX_HELLO: usize = 1024 * 1024;
const MAX_ASK: usize = 512 * 1024;
const MAX_ANSWER: usize = 16 * 1024 * 1024;
const MAX_DIFF: usize = 1024 * 1024;
/// The same limit as `MAX_BYTES` in agentmind-messaging.
const MAX_TEXT: usize = 30_000;
/// The most characters that are kept of a reason from another computer.
const MAX_WHY: usize = 300;
/// The most characters a computer's name keeps.
pub const MAX_NAME: usize = 60;
/// Ends the error of a request that may have arrived.
pub const RETRY: &str = "It is safe to try again.";
const OTHER_VERSION: &str = "has another version of AgentMind. Update AgentMind on both computers.";
const NOT_ACCEPTED: &str = "this computer does not accept requests";
/// Connections that have not shown yet that they belong to the team, those of them that want to join, and connections
/// of one teammate.
const MAX_STRANGERS: usize = 32;
const MAX_JOINING: usize = 8;
/// Computers that were only heard of and are being called now. A member can make up computers and give them the
/// address of somebody else, so this and `MAX_HINTS` keep what is sent there small.
const MAX_MEETING: usize = 8;
const MAX_HINTS: usize = 4;
/// Addresses that a computer gives for itself: each network it is in, and the relay.
const MAX_ADDRESSES: usize = 16;
const MAX_OPEN: usize = 16;
/// Follow-ups and tasks from one teammate in a week.
const MAX_REQUESTS: i64 = 1000;
const REFUSED: VarInt = VarInt::from_u32(1);
const REMOVED: VarInt = VarInt::from_u32(2);
const USED: VarInt = VarInt::from_u32(3);
const RAN_OUT: VarInt = VarInt::from_u32(4);
/// The secret filter has not cleaned the graph yet.
const NOT_READY: VarInt = VarInt::from_u32(5);

/// What one computer can do right now.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Live {
    /// Running sessions only.
    pub sessions: Vec<LiveSession>,
    /// Project folders a new task may start in.
    pub folders: Vec<String>,
    /// The name of the project in each of the folders. A computer with an older AgentMind names none.
    #[serde(default)]
    pub projects: Vec<String>,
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
    /// When this run of the session began, in seconds since 1970. None when the agent or an older AgentMind does not say.
    pub started_at: Option<i64>,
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
    /// What became of a follow-up from this teammate, by the id that `follow_up` returned.
    fn fate(&self, _queued: &str, _sender: &Peer) -> Fate {
        Fate::Waits
    }
    /// The requests that a teammate took and whose end the app wants to know, 100 at most.
    fn unanswered(&self, _computer: &str) -> Vec<String> {
        Vec::new()
    }
    fn ended(&self, _computer: &str, _request: &str, _fate: Fate) {}
}

impl Handler for () {}

/// What became of a follow-up on the computer that has the session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Fate {
    Waits,
    /// The agent has it.
    Sent,
    /// A sentence says why the agent does not.
    Failed(String),
    /// It is not in the queue there any more.
    Gone,
}

/// A computer's answer to `Ask::Live`: its sessions, the number of its last change, so that the teammate knows when to
/// sync, and what it knows about the requests that were asked about.
type News = (Live, i64, Vec<(String, Fate)>);

#[derive(Serialize, Deserialize)]
enum Ask {
    /// Also asks what became of these requests.
    Live { about: Vec<String> },
    ChangedFiles { session: String, scope: Scope },
    Diff { session: String, scope: Scope, path: String },
    FollowUp { request: String, session: String, text: String },
    NewTask { request: String, agent: String, folder: String, text: String },
}

/// What a computer that wants to join says.
#[derive(Serialize, Deserialize)]
struct Knock {
    secret: String,
    name: String,
    addr: EndpointAddr,
}

/// What one computer says about another. Only its id counts. The rest helps until the two have met, because a member
/// could say anything, and the key alone proves who answers.
#[derive(PartialEq, Serialize, Deserialize)]
struct Member {
    id: String,
    name: Option<String>,
    addr: Option<EndpointAddr>,
}

/// What each side says first on a sync connection.
#[derive(PartialEq, Serialize, Deserialize)]
struct Hello {
    /// How far it has read the other side's changes.
    cursor: i64,
    /// Where it is, for when no server can be asked.
    addr: EndpointAddr,
    members: Vec<Member>,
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
            Self::Offline => Some(format!("{name} is offline. Try again when AgentMind is open there.")),
            Self::Removed => Some(format!("{name} no longer knows this computer. Ask for a new invite.")),
            Self::Stopped(why) => Some(why.clone()),
            Self::Connecting | Self::FirstSync(_) | Self::Online => None,
        }
    }
}

/// Whether other computers can find this one.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Reach {
    /// It is not connected, because it has no team and made no invite.
    #[default]
    Off,
    /// Only computers on the same network, because the internet cannot be reached.
    Nearby,
    Everywhere,
}

/// Another computer of the team, and what is known about it now.
#[derive(Debug, Clone, PartialEq)]
pub struct Near {
    pub peer: Peer,
    pub link: Link,
    /// Empty while it is not online.
    pub live: Live,
}

/// All that a sync brings to a teammate. While it is the same as last time, another sync brings it nothing.
#[derive(PartialEq)]
struct Told {
    /// This computer's last change.
    last: i64,
    name: String,
    /// Without the cursor, and without what it says about the teammate itself.
    hello: Hello,
}

/// Contact with one computer.
#[derive(Default)]
struct Touch {
    link: Link,
    live: Live,
    /// How much of its first sync has arrived.
    percent: u8,
    /// Why its changes cannot be stored here.
    stuck: Option<String>,
    /// It called this computer, so it can be reached.
    called: Arc<Notify>,
    /// A sync could be worth it.
    news: Arc<Notify>,
    /// It is worth it, whatever `told` says.
    due: bool,
    /// What it had after the last complete sync. Kept in memory only, so each start begins with a sync.
    told: Option<Told>,
}

impl Touch {
    fn sync_now(&mut self) {
        self.due = true;
        self.news.notify_one();
    }
}

/// The connection ended without a reason.
struct Unclear;

/// Why another computer cannot be asked. Its text is the sentence for the user.
#[derive(Debug)]
struct Cut(Link, String);

impl std::error::Error for Cut {}

impl std::fmt::Display for Cut {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

struct Made {
    at: SystemTime,
    /// A clock that nobody sets, but it can stand still while the computer sleeps.
    begun: Instant,
    /// How many computers had been removed by then. A removed one may have seen the invite.
    removed: usize,
    used: bool,
}

impl Made {
    fn age(&self) -> Duration {
        self.begun.elapsed().max(self.at.elapsed().unwrap_or_default())
    }

    /// The reason to turn a computer away that brings this invite.
    fn check(&self, removed: usize) -> Result<(), VarInt> {
        match self {
            Self { used: true, .. } => Err(USED),
            _ if self.removed != removed => Err(REFUSED),
            _ if self.age() < INVITE_LIFE => Ok(()),
            _ => Err(RAN_OUT),
        }
    }
}

/// What became of a follow-up for another computer.
#[derive(Debug, Clone, PartialEq)]
pub enum Delivery {
    /// It is in the queue there.
    Done,
    /// That computer does not take it. A sentence says why.
    Refused(String),
    /// It never left.
    NotSent(Link),
    /// It may have arrived. Trying again with the same request is safe for a week.
    Unsure,
}

/// Makes the way to the other computers, if possible at the port that they know from last time. 0 is any port. The relays
/// are named apart, because iroh does not say later whether it has any.
pub type Network = Arc<dyn Fn(u16) -> (Builder, RelayMode) + Send + Sync>;

/// Straight to the other computer where that works, otherwise through iroh's public relays.
pub fn internet() -> Network {
    Arc::new(|port| {
        let builder = Endpoint::builder(presets::N0);
        // The other family gets any port, as both could not always have the same one.
        (builder.bind_addr((std::net::Ipv4Addr::UNSPECIFIED, port)).expect("a valid address"), default_relay_mode())
    })
}

/// Whoever holds it goes first.
type Turn = Arc<tokio::sync::Mutex<()>>;

/// This computer's place in the team.
pub struct Team {
    data: PathBuf,
    network: Network,
    /// Nothing is open until there is a team, or an invite to make or accept one. The file holds the key and
    /// the lock that stops a second copy from using it.
    net: tokio::sync::Mutex<Option<(Endpoint, File)>>,
    store: Arc<Mutex<Store>>,
    handler: Arc<dyn Handler>,
    /// By their secret. Kept in memory only, so an invite also ends when the app closes.
    invites: Mutex<HashMap<String, Made>>,
    near: Mutex<HashMap<String, Touch>>,
    /// Connections to peers, so that they can be counted, and closed when a peer is removed.
    open: Mutex<Vec<(String, WeakConnectionHandle)>>,
    /// Reading a peer twice at once would fetch the same data twice.
    pulls: Mutex<HashMap<String, Turn>>,
    /// The tasks of one computer run one at a time, and so do its follow-ups. So a retry waits for the first try to
    /// finish, and a slow agent holds up nobody else.
    requests: Mutex<HashMap<(String, bool), Turn>>,
    /// One for each connection that has not shown yet that it belongs to the team.
    strangers: Arc<Semaphore>,
    joining: Semaphore,
    meeting: Semaphore,
    /// Everyone should be called now.
    wake: watch::Sender<()>,
    /// This computer has another address or just woke up, so also those are worth a call that were never met.
    moved: watch::Sender<()>,
    /// `computers` has something new to say.
    changed: watch::Sender<()>,
    /// Something new of a teammate is in the graph.
    stored: watch::Sender<()>,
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
            near: Mutex::default(),
            open: Mutex::default(),
            pulls: Mutex::default(),
            requests: Mutex::default(),
            strangers: Arc::new(Semaphore::new(MAX_STRANGERS)),
            joining: Semaphore::new(MAX_JOINING),
            meeting: Semaphore::new(MAX_MEETING),
            wake: watch::Sender::new(()),
            moved: watch::Sender::new(()),
            changed: watch::Sender::new(()),
            stored: watch::Sender::new(()),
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
        let path = self.data.join("machine.key");
        let (key, file) = tokio::task::spawn_blocking(move || machine_key(&path)).await??;
        // Kept from now on, because the graph compares it with the names of teammates.
        let me = self.name().await?;
        self.db(move |s| if s.my_name()?.is_none() { Ok(s.set_my_name(&me)?) } else { Ok(()) }).await?;
        // One stream is all we ever need from the other side. The window grows once we know who it is.
        let limits = QuicTransportConfig::builder()
            .max_concurrent_bidi_streams(VarInt::from_u32(1))
            .max_concurrent_uni_streams(VarInt::from_u32(0))
            .datagram_receive_buffer_size(None)
            .max_idle_timeout(Some(SILENCE.try_into()?))
            .keep_alive_interval(ALIVE)
            .default_path_keep_alive_interval(ALIVE)
            .receive_window(VarInt::from_u32(64 * 1024))
            .build();
        let alpns = [JOIN, SYNC, ASK].map(<[u8]>::to_vec).to_vec();
        let last = self.db(|s| Ok(s.meta("port")?.and_then(|port| port.parse().ok()).unwrap_or(0))).await?;
        let bind = |port| {
            let (builder, relays) = (self.network)(port);
            builder.relay_mode(relays).secret_key(key.clone()).alpns(alpns.clone()).transport_config(limits.clone()).bind()
        };
        let endpoint = match bind(last).await {
            Err(_) if last != 0 => bind(0).await?, // Another program has it now.
            bound => bound?,
        };
        let port = endpoint.bound_sockets().iter().find(|at| at.is_ipv4()).map(|at| at.port());
        self.db(move |s| Ok(port.map(|port| s.set_meta("port", &port.to_string())).transpose()?)).await?;
        *net = Some((endpoint.clone(), file));
        self.wake.send_replace(());
        Ok(endpoint)
    }

    /// Syncs now with everyone who can be reached, because this computer has something new: a message, a name, or
    /// another state of a session. They ask for the state themselves once they were called.
    pub fn tell(&self) {
        held(&self.near).values_mut().for_each(Touch::sync_now);
    }

    pub async fn name(&self) -> Res<String> {
        let first = tokio::task::spawn_blocking(first_name).await?;
        self.db(move |s| name(s, first)).await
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
        // Open invites end by themselves, because `Made` counts the removals: the removed computer may have seen them.
        held(&self.open).retain(|(id, conn)| {
            let Some(conn) = conn.upgrade() else { return false };
            if removed.contains(id) {
                conn.close(REFUSED, b"");
            }
            !removed.contains(id)
        });
        // Tell the others now instead of at the next interval.
        self.wake.send_replace(());
        self.changed.send_replace(());
    }

    /// Tells when `computers` has something new to say.
    pub fn changes(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// Tells when everything new that a teammate had is in the graph.
    pub fn stored(&self) -> watch::Receiver<()> {
        self.stored.subscribe()
    }

    /// The other computers of the team, as this one knows them now.
    pub async fn computers(&self) -> Res<Vec<Near>> {
        let peers = self.peers().await?;
        let near = held(&self.near);
        Ok(peers
            .into_iter()
            .map(|peer| {
                let Some(touch) = near.get(&peer.id) else { return Near { peer, link: Link::Connecting, live: Live::default() } };
                let link = match (&touch.link, &touch.stuck) {
                    (Link::Online, Some(why)) => Link::Stopped(why.clone()),
                    (Link::Online, None) if peer.synced_at.is_empty() => Link::FirstSync(touch.percent),
                    (link, _) => link.clone(),
                };
                Near { peer, link, live: touch.live.clone() }
            })
            .collect())
    }

    pub async fn reach(&self) -> Reach {
        match &*self.net.lock().await {
            None => Reach::Off,
            Some((endpoint, _)) if endpoint.home_relay_status().get().iter().any(|relay| relay.is_connected()) => Reach::Everywhere,
            Some(_) => Reach::Nearby,
        }
    }

    fn touch<T>(&self, id: &str, change: impl FnOnce(&mut Touch) -> T) -> T {
        change(held(&self.near).entry(id.into()).or_default())
    }

    /// A secret that lets one computer join within ten minutes, while `run` is running here.
    pub async fn invite(&self) -> Res<String> {
        let endpoint = self.endpoint().await?;
        let ready = async {
            if !matches!((self.network)(0).1, RelayMode::Disabled) {
                return endpoint.online().await;
            }
            // No relay will ever come, only the first address.
            let mut addr = endpoint.watch_addr();
            while addr.get().is_empty() && addr.updated().await.is_ok() {}
        };
        // Without internet the invite still works on the same network, and `only_nearby` says so.
        let _ = timeout(RELAY_WAIT, ready).await;
        let addr = address(&endpoint);
        if addr.is_empty() {
            return Err("This computer is not connected to a network. Connect it and try again.".into());
        }
        let secret = random_id();
        let removed = self.db(|s| Ok(s.removed()?.len())).await?;
        let invite = write_invite(&addr, &secret)?;
        held(&self.invites).insert(secret, Made { at: SystemTime::now(), begun: Instant::now(), removed, used: false });
        Ok(invite)
    }

    /// What became of an invite made here. A removal ends every invite, because the removed computer may have seen it.
    pub async fn invited(&self, invite: &str) -> Res<Invited> {
        let (_, secret) = read_invite(invite)?;
        let removed = self.db(|s| Ok(s.removed()?.len())).await?;
        Ok(match held(&self.invites).get(&secret).map(|made| made.check(removed)) {
            Some(Ok(())) => Invited::Waiting,
            Some(Err(USED)) => Invited::Used,
            _ => Invited::Ended,
        })
    }

    /// Ends an invite made here, and tells what became of it: a computer can have joined with it a moment ago.
    pub async fn cancel(&self, invite: &str) -> Res<Invited> {
        let (_, secret) = read_invite(invite)?;
        held(&self.invites).retain(|made, invite| *made != secret || invite.used);
        self.invited(invite).await
    }

    /// Joins the computer that made the invite, and with it its team. Returns its name.
    /// `invite` is what a person pasted, so other words can stand around it. The same computer can try again with it, and
    /// two that already are in one team but lost each other find each other again.
    pub async fn join(&self, invite: &str) -> Res<String> {
        let (addr, secret) = read_invite(invite)?;
        let id = addr.id.to_string();
        if self.db(|s| Ok(s.removed()?)).await?.contains(&id) {
            return Err("The computer that made this invite was removed from the team. Make the invite on this computer instead.".into());
        }
        let together = self.touch(&id, |t| t.link.online());
        let mut renewed = false;
        for tries_left in (0..3).rev() {
            let endpoint = self.endpoint().await?;
            if addr.id == endpoint.id() {
                return Err("This invite was made on this computer. Paste it on the other one.".into());
            }
            let conn = match timeout(CONNECT_WAIT, endpoint.connect(addr.clone(), JOIN)).await {
                Ok(Ok(conn)) => conn,
                Ok(Err(e)) if other_version(&e) => return Err(format!("The computer that made this invite {OTHER_VERSION}").into()),
                _ => return Err("The computer that made this invite did not answer. Check that AgentMind is open there and that both computers are online, then try again.".into()),
            };
            let knock = Knock { secret: secret.clone(), name: self.name().await?, addr: address(&endpoint) };
            let reply = timeout(HELLO_WAIT, async {
                let (mut tx, mut rx) = conn.open_bi().await?;
                send(&mut tx, &knock).await?;
                receive::<(String, bool)>(&mut rx, MAX_SHORT).await
            });
            let (name, known) = match reply.await {
                Ok(Ok((name, known))) => (clean_name(&name), known),
                // This computer was removed once, and its old key stays shut out for good.
                _ if closed_with(&conn, REMOVED) && !renewed => {
                    self.renew_key().await?;
                    renewed = true;
                    continue;
                }
                _ if closed_with(&conn, USED) => return Err("This invite was already used. Each invite lets in one computer. Make a new one on the other computer.".into()),
                _ if closed_with(&conn, RAN_OUT) => return Err("This invite ran out after 10 minutes. Make a new one on the other computer.".into()),
                _ if closed_with(&conn, REFUSED) => {
                    return Err("This invite no longer works. It was cancelled, or AgentMind was closed there. Make a new one on the other computer.".into());
                }
                // The invite lets in the same computer again, so nothing can go wrong twice.
                _ if tries_left > 0 => {
                    sleep(Duration::from_secs(1)).await; // Perhaps many ask at the same moment.
                    continue;
                }
                _ => return Err("The connection dropped while joining. Try again with the same invite.".into()),
            };
            self.add_peer(id, name.clone(), addr).await?;
            conn.close(VarInt::from_u32(0), b"");
            // Two that lost each other, because both moved while they were closed, find each other again this way.
            if together && known {
                return Err(format!("{name} is already in your team. The invite can still be used for another computer.").into());
            }
            return Ok(name);
        }
        Err("This invite does not work on this computer. Ask for a new one.".into())
    }

    async fn renew_key(&self) -> Res<()> {
        if let Some((endpoint, mut file)) = self.net.lock().await.take() {
            endpoint.close().await;
            write_key(&mut file, &SecretKey::generate())?;
            held(&self.invites).clear(); // They name the old key.
        }
        Ok(())
    }

    /// Asks one computer which sessions are running and where a new task could start.
    pub async fn live(&self, computer: &str) -> Res<Live> {
        self.ask(computer, &Ask::Live { about: Vec::new() }).await.map(|(live, ..): News| live)
    }

    /// Queues a follow-up on the computer that owns the session. With the same `request` it is queued only once.
    pub async fn follow_up(&self, computer: &str, request: &str, session: &str, text: &str) -> Delivery {
        let ask = Ask::FollowUp { request: request.into(), session: session.into(), text: text.into() };
        if let Err(e) = check(&ask) {
            return Delivery::Refused(e.to_string());
        }
        let (conn, peer) = match self.connect(computer, ASK).await {
            Ok(connected) => connected,
            Err(e) => return Delivery::NotSent(why_not(e)),
        };
        let answer = question::<String>(&conn, &peer, &ask).await;
        conn.close(VarInt::from_u32(0), b"");
        match answer {
            Ok(_) => Delivery::Done,
            // It hung up before it read this.
            Err(e) if e.is::<Cut>() => Delivery::NotSent(why_not(e)),
            Err(e) if e.to_string().ends_with(RETRY) => Delivery::Unsure,
            Err(e) => Delivery::Refused(e.to_string()),
        }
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
        let (mut addr, mut last_error) = (None, String::new());
        let team = self.clone();
        tasks.spawn(async move {
            team.watch_removals().await;
            None
        });
        while !*closed.borrow_and_update() {
            let ready: Res<Option<Endpoint>> = async {
                let peers = self.peers().await?;
                let teamless = peers.is_empty();
                for peer in peers {
                    if known.insert(peer.id.clone()) {
                        tasks.spawn(self.clone().keep_up(peer.id));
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
            let now = endpoint.as_ref().map(address);
            if now != addr {
                addr = now;
                self.moved.send_replace(());
                self.wake.send_replace(());
            }
            let accept = async {
                match &endpoint {
                    Some(endpoint) => endpoint.accept().await,
                    None => std::future::pending().await,
                }
            };
            let seen = SystemTime::now();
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
                _ = sleep(LOOK) => {}
            }
            // Timers stop while a laptop sleeps but the clock does not, so a jump means we just woke up.
            if seen.elapsed().is_ok_and(|gap| gap > SILENCE) {
                if let Some(endpoint) = &endpoint {
                    endpoint.network_change().await;
                }
                self.woke_up();
            }
        }
    }

    /// The others gave up the connections while this computer slept, and here nothing noticed.
    fn woke_up(&self) {
        for (_, conn) in held(&self.open).drain(..) {
            conn.upgrade().inspect(|conn| conn.close(VarInt::from_u32(0), b""));
        }
        self.moved.send_replace(());
        self.wake.send_replace(());
    }

    /// `agentmind remove` works beside this program. A stolen computer must not go on receiving until somebody looks.
    async fn watch_removals(&self) {
        let (mut seen, mut known) = (None, None);
        loop {
            let last = seen;
            let look = self.db(move |s| {
                // Moves on when another connection writes, so an idle computer reads nothing else.
                let version: i64 = s.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?;
                Ok((version, if last == Some(version) { None } else { Some(s.removed()?) }))
            });
            if let Ok((version, removed)) = look.await {
                seen = Some(version);
                if let Some(removed) = removed {
                    let before: HashSet<String> = known.replace(removed.iter().cloned().collect()).unwrap_or_else(|| removed.iter().cloned().collect());
                    self.shut_out(&removed.into_iter().filter(|id| !before.contains(id)).collect::<Vec<_>>());
                }
            }
            sleep(Duration::from_secs(1)).await;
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
    async fn keep_up(self: Arc<Self>, id: String) -> Option<String> {
        tokio::join!(self.keep_in_touch(&id), self.keep_synced(&id));
        held(&self.near).remove(&id);
        Some(id)
    }

    /// Knows at any time whether a computer can be reached and what its sessions do.
    async fn keep_in_touch(&self, id: &str) {
        let (mut wake, mut moved, called) = (self.wake.subscribe(), self.moved.subscribe(), self.touch(id, |t| t.called.clone()));
        let (mut resets, mut pause) = (0, AGAIN);
        while !matches!(self.peer(id).await, Ok(None)) {
            let link = self.follow(id, &called).await;
            // It hung up, and the packet that says why was lost. Asked again, it says so again.
            resets = if matches!(link, Err(Unclear)) { resets + 1 } else { 0 };
            let link = match link {
                Ok(link) => link,
                Err(Unclear) if resets < 3 => continue,
                Err(Unclear) => Link::Offline,
            };
            if link == Link::Removed {
                let there = id.to_string();
                let _ = self.db(move |s| Ok(s.note_refusal(&there, true)?)).await;
            }
            let was_online = self.touch(id, |t| {
                t.live = Live::default();
                std::mem::replace(&mut t.link, link).online()
            });
            self.changed.send_replace(());
            // Perhaps only the way to it changed.
            if was_online {
                continue;
            }
            let new = matches!(self.peer(id).await, Ok(Some(peer)) if peer.synced_at.is_empty());
            pause = if new { (pause * 2).min(SELDOM) } else { AGAIN };
            tokio::select! {
                _ = wake.changed(), if !new => {}
                _ = moved.changed() => pause = AGAIN,
                _ = called.notified() => pause = AGAIN,
                _ = sleep(pause) => {}
            }
        }
    }

    /// Asks a computer again and again what its sessions do, until the connection ends. Returns why it did.
    async fn follow(&self, id: &str, called: &Notify) -> Result<Link, Unclear> {
        let new = matches!(self.peer(id).await, Ok(Some(peer)) if peer.synced_at.is_empty());
        let conn = tokio::select! {
            conn = async {
                let _place = if new { self.meeting.acquire().await.ok() } else { None };
                self.connect(id, ASK).await
            } => conn,
            // It is back, maybe at another address than the one being tried.
            _ = called.notified() => self.connect(id, ASK).await,
        };
        let (conn, peer) = match conn {
            Ok(conn) => conn,
            Err(e) => return Ok(why_not(e)),
        };
        let mut failed = false;
        loop {
            let (handler, from) = (self.handler.clone(), id.to_string());
            let mut about = tokio::task::spawn_blocking(move || handler.unanswered(&from)).await.unwrap_or_default();
            let ask = Ask::Live { about: about.clone() };
            let (live, last, mut fates): News = match question(&conn, &peer, &ask).await {
                Ok(answer) => answer,
                Err(_) if matches!(conn.close_reason(), Some(ConnectionError::Reset)) => return Err(Unclear),
                Err(_) if conn.close_reason().is_some() => return Ok(why_closed(&conn, &peer)),
                // One slow answer says nothing about the computer.
                Err(_) if !std::mem::replace(&mut failed, true) => continue,
                Err(_) => {
                    conn.close(VarInt::from_u32(0), b"");
                    return Ok(Link::Stopped(format!("{} is online but does not answer. AgentMind keeps trying.", peer.name)));
                }
            };
            failed = false;
            // It decides only about what it was asked, and once.
            fates.retain(|(request, _)| about.iter().position(|asked| asked == request).map(|at| about.swap_remove(at)).is_some());
            if !fates.is_empty() {
                let told = |fate| if let Fate::Failed(why) = fate { Fate::Failed(said(&peer.name, &why)) } else { fate };
                let fates: Vec<_> = fates.into_iter().map(|(request, fate)| (request, told(fate))).collect();
                let (handler, from) = (self.handler.clone(), id.to_string());
                let _ = tokio::task::spawn_blocking(move || fates.into_iter().for_each(|(request, fate)| handler.ended(&from, &request, fate))).await;
            }
            let there = id.to_string();
            let look = self.db(move |s| {
                s.note_refusal(&there, false)?;
                Ok(s.cursor(&there)? < last)
            });
            let behind = look.await.unwrap_or(false);
            let new = self.touch(id, |t| {
                let new = t.link != Link::Online || t.live != live;
                // What could not be stored would only fail again. That waits for the interval.
                if behind && t.stuck.is_none() {
                    t.sync_now();
                } else if t.link != Link::Online {
                    t.news.notify_one();
                }
                (t.link, t.live) = (Link::Online, live);
                new
            });
            if new {
                self.changed.send_replace(());
            }
            tokio::select! {
                _ = conn.closed() => return Ok(why_closed(&conn, &peer)),
                _ = called.notified() => {}
                _ = sleep(LIVE) => {}
            }
        }
    }

    /// Syncs with a computer whenever it can be reached and one of the two has something new.
    async fn keep_synced(&self, id: &str) {
        let (mut wake, news, mut last_error) = (self.wake.subscribe(), self.touch(id, |t| t.news.clone()), String::new());
        while !matches!(self.peer(id).await, Ok(None)) {
            let now = tokio::select! {
                _ = wake.changed() => true,
                _ = news.notified() => true,
                _ = sleep(INTERVAL) => false,
            };
            let mut worth = false;
            if now {
                // When many join, their news comes in one go instead of one by one.
                sleep(TOGETHER).await;
                wake.borrow_and_update();
                // After a sleep or a lost connection there is often nothing new. The other side decides that for itself.
                worth = self.touch(id, |t| std::mem::take(&mut t.due)) || !self.knows_all(id).await;
            }
            // One connection carries both directions, so on the timer only one side needs to call.
            let calls = worth || !now && self.endpoint().await.is_ok_and(|endpoint| *endpoint.id().to_string() < *id);
            if calls && self.touch(id, |t| t.link.online()) {
                match self.sync_with(id).await {
                    Ok(()) => last_error.clear(),
                    // It was removed meanwhile, so there is nothing to resume.
                    Err(_) if matches!(self.peer(id).await, Ok(None)) => return,
                    Err(e) => log_once(&mut last_error, e.to_string()),
                }
            }
        }
    }

    /// Whether a sync would bring a teammate nothing new.
    async fn knows_all(&self, id: &str) -> bool {
        self.to_tell(id).await.is_ok_and(|now| self.touch(id, |t| t.told.as_ref() == Some(&now)))
    }

    async fn to_tell(&self, id: &str) -> Res<Told> {
        let mut hello = self.hello().await?;
        hello.members.retain(|member| member.id != id);
        Ok(Told { last: self.db(|s| last_change(s)).await?, name: self.name().await?, hello })
    }

    async fn sync_with(&self, id: &str) -> Res<()> {
        let (conn, peer) = self.connect(id, SYNC).await?;
        let done = self.exchange(&conn, id).await;
        if done.is_err() && closed_with(&conn, REFUSED) {
            return Err(cut(why_closed(&conn, &peer), &peer.name));
        }
        conn.close(VarInt::from_u32(0), b"");
        done.map_err(|e| format!("sync with {} stopped and will resume: {e}", peer.name).into())
    }

    async fn connect(&self, id: &str, protocol: &[u8]) -> Res<(Connection, Peer)> {
        let peer = self.peer(id).await?.ok_or("This computer has not joined that computer. Ask its user for an invite.")?;
        let endpoint = self.endpoint().await?;
        let to = self.address_of(id).await?;
        let mut tried = timeout(CONNECT_WAIT, endpoint.connect(to.clone(), protocol)).await;
        // It answers on another connection, so this was only a bad moment.
        if !matches!(tried, Ok(Ok(_))) && self.touch(id, |t| t.link.online()) {
            tried = timeout(CONNECT_WAIT, endpoint.connect(to, protocol)).await;
        }
        match tried {
            Ok(Ok(conn)) => match self.admitted(&conn).await? {
                Some(peer) => Ok((conn, peer)),
                None => Err(format!("{} was removed from the team.", peer.name).into()),
            },
            Ok(Err(e)) if other_version(&e) => Err(cut(Link::Stopped(format!("{} {OTHER_VERSION}", peer.name)), &peer.name)),
            _ => Err(cut(Link::Offline, &peer.name)),
        }
    }

    /// The relays that this computer would use itself. No other one is called, whoever names it: that would let a
    /// teammate choose which servers this computer opens connections to.
    async fn relays(&self) -> Res<HashSet<RelayUrl>> {
        let mine = self.endpoint().await?.addr();
        let mut relays: HashSet<_> = iroh::defaults::prod::default_relay_map().urls();
        relays.extend(mine.relay_urls().cloned());
        Ok(relays)
    }

    /// Where a computer said it was, and where others saw it. The servers that iroh asks know better, but cannot
    /// always be reached.
    async fn address_of(&self, id: &str) -> Res<EndpointAddr> {
        let (key, id, relays) = (id.parse::<EndpointId>()?, id.to_string(), self.relays().await?);
        self.db(move |s| {
            let known = [address_at(s, ADDRESS, &id, &relays), address_at(s, HINT, &id, &relays)];
            Ok(EndpointAddr::from_parts(key, known.into_iter().flatten().flat_map(|addr| addr.addrs)))
        })
        .await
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
                conn.close(NOT_READY, b"");
                return Err("Nothing is shared until AgentMind has cleaned the history on this computer. That happens by itself.".into());
            }
            conn.set_receive_window(VarInt::from_u32(8 * 1024 * 1024));
        }
        Ok(peer)
    }

    async fn answer(self: Arc<Self>, incoming: Incoming, place: OwnedSemaphorePermit) {
        let Ok(Ok(conn)) = timeout(HELLO_WAIT, incoming).await else { return };
        if conn.alpn() == JOIN {
            // They wait on their own, so that teammates still get in when many of them say nothing.
            drop(place);
            let Ok(_place) = self.joining.try_acquire() else { return };
            if let Err(code) = self.admit(&conn).await {
                return conn.close(code, b"");
            }
        } else {
            let id = conn.remote_id().to_string();
            let peer = match self.admitted(&conn).await {
                Ok(Some(peer)) => peer,
                Ok(None) => return conn.close(REFUSED, b""),
                Err(e) => return eprintln!("agentmind: {e}"),
            };
            drop(place);
            let syncs = conn.alpn() == SYNC;
            let (called, online) = self.touch(&id, |t| (t.called.clone(), t.link.online()));
            // Asking what it does during a sync would find that this computer is behind, and sync again.
            if !syncs || !online {
                called.notify_one();
            }
            let done = if syncs { self.exchange(&conn, &id).await } else { self.reply(&conn, peer).await };
            if syncs {
                called.notify_one();
            }
            if let Err(e) = done {
                if !matches!(self.peer(&id).await, Ok(None)) {
                    eprintln!("agentmind: a teammate's connection stopped: {e}");
                }
                return;
            }
        }
        // The caller closes once it has everything; closing here could cut off the last bytes.
        let _ = timeout(MESSAGE_WAIT, conn.closed()).await;
    }

    /// Lets a computer join that has an invite. The error is the reason to close with.
    async fn admit(&self, conn: &Connection) -> Result<(), VarInt> {
        // Another process can remove a computer too, and that one may have seen the invite.
        let removed = self.db(|s| Ok(s.removed()?)).await.map_err(|_| REFUSED)?;
        // Old ones are kept for a day, only to say why they do not work.
        held(&self.invites).retain(|_, made| made.age() < 24 * 6 * INVITE_LIFE);
        if held(&self.invites).is_empty() {
            return Err(REFUSED);
        }
        let id = conn.remote_id().to_string();
        let join = async {
            let knock = async {
                let (tx, mut rx) = conn.accept_bi().await?;
                Ok::<(_, Knock), Error>((tx, receive(&mut rx, MAX_SHORT).await?))
            };
            let (mut tx, knock) = timeout(KNOCK_WAIT, knock).await??;
            // A member that comes again may not have heard that it was let in. That takes no invite.
            let known = self.peer(&id).await?.is_some();
            if !known {
                let mut invites = held(&self.invites);
                let Some(made) = invites.get_mut(&knock.secret) else { return Ok(Err(REFUSED)) };
                if let Err(why) = made.check(removed.len()) {
                    return Ok(Err(why));
                }
                // The computer tries again with a new key and the same invite.
                if removed.contains(&id) {
                    return Ok(Err(REMOVED));
                }
                made.used = true;
            }
            self.add_peer(id, clean_name(&knock.name), knock.addr).await?;
            send(&mut tx, &(self.name().await?, known)).await?;
            Ok::<_, Error>(Ok(()))
        };
        // Too slow, or cut off. That says nothing about the invite, so the computer can try again.
        let unclear = VarInt::from_u32(0);
        timeout(HELLO_WAIT, join).await.map_err(|_| unclear)?.map_err(|_| unclear)?
    }

    async fn add_peer(&self, id: String, name: String, addr: EndpointAddr) -> Res<()> {
        let addr = possible(addr, &self.relays().await?, MAX_ADDRESSES);
        self.db(move |s| {
            s.admit(&id)?;
            keep_address(s, &id, &addr);
            Ok(s.name_peer(&id, &name)?)
        })
        .await?;
        self.wake.send_replace(());
        self.changed.send_replace(());
        Ok(())
    }

    /// Both sides send what the other is missing at the same time.
    async fn exchange(&self, conn: &Connection, id: &str) -> Res<()> {
        // Looked up first, so what changes meanwhile counts as not told.
        let told = self.to_tell(id).await?;
        let done = tokio::try_join!(self.give(conn, id), self.take(conn, id));
        // Whoever answers cannot tell whether its last rows were stored. If not, the other side finds that it is behind.
        if done.is_ok() {
            self.touch(id, |t| t.told = Some(told));
        }
        self.changed.send_replace(());
        done.map(drop)
    }

    async fn give(&self, conn: &Connection, id: &str) -> Res<()> {
        let (mut tx, mut rx) = conn.accept_bi().await?;
        let hello: Hello = receive(&mut rx, MAX_HELLO).await?;
        let mut after = hello.cursor;
        self.learn(id, hello).await?;
        // First, so that no session is ever shown without the name of its computer.
        send(&mut tx, &self.name().await?).await?;
        loop {
            let peer = id.to_string();
            let batch = self.db(move |s| {
                s.cursor(&peer)?; // Fails once the computer is removed, also by another process.
                let batch = s.changes(after)?;
                let left: i64 = match batch.more {
                    true => s.conn.query_row("SELECT count(*) FROM change WHERE seq > ?1", [batch.cursor], |r| r.get(0))?,
                    false => 0,
                };
                Ok((batch, left))
            });
            let (batch, left) = batch.await?;
            send(&mut tx, &(&batch.rows, batch.cursor, left)).await?;
            if left == 0 {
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
        let relays = self.relays().await?;
        let addr = possible(hello.addr, &relays, MAX_ADDRESSES);
        // One key can be written in more than one way.
        let other = |id: &String| *id != me && id.parse::<EndpointId>().is_ok_and(|key| key.to_string() == *id);
        let (mut members, mut removed) = (hello.members, hello.removed);
        members.retain(|member| other(&member.id));
        removed.retain(other);
        let id = id.to_string();
        let (dropped, grew, found) = self
            .db(move |s| {
                s.cursor(&id)?; // Fails once the computer is removed.
                keep_address(s, &id, &addr);
                let before = s.peers()?.len();
                let ids: Vec<String> = members.iter().map(|member| member.id.clone()).collect();
                let dropped = s.update_team(&ids, &removed)?;
                let found = take_hints(s, members, &relays)?;
                Ok((dropped, s.peers()?.len() > before, found))
            })
            .await?;
        self.shut_out(&dropped);
        for id in found {
            self.touch(&id, |t| if !t.link.online() { t.called.notify_one() });
        }
        if grew {
            self.wake.send_replace(());
            self.changed.send_replace(());
        }
        Ok(())
    }

    /// Its cursor is still missing.
    async fn hello(&self) -> Res<Hello> {
        let (addr, relays) = (address(&self.endpoint().await?), self.relays().await?);
        self.db(move |s| {
            let addr_of = |id: &str| address_at(s, ADDRESS, id, &relays).map(|addr| possible(addr, &relays, MAX_HINTS));
            let members = s.peers()?.into_iter().map(|p| Ok(Member { name: s.given_name(&p.id)?, addr: addr_of(&p.id), id: p.id }));
            Ok(Hello { cursor: 0, addr, members: members.collect::<Res<_>>()?, removed: s.removed()? })
        })
        .await
    }

    async fn take(&self, conn: &Connection, id: &str) -> Res<()> {
        let lock = held(&self.pulls).entry(id.to_string()).or_default().clone();
        let _one_at_a_time = lock.lock().await;
        let peer = id.to_string();
        let mut hello = self.hello().await?;
        hello.cursor = self.db(move |s| Ok(s.resume(&peer)?)).await?;
        let (mut tx, mut rx) = conn.open_bi().await?;
        send(&mut tx, &fitting(hello)?).await?;
        let (peer, name) = (id.to_string(), clean_name(&receive::<String>(&mut rx, MAX_SHORT).await?));
        self.db(move |s| Ok(s.name_peer(&peer, &name)?)).await?;
        self.changed.send_replace(()); // The name can be new. The rest may take a while to arrive.
        let mut got = 0;
        loop {
            let (rows, cursor, left): (Vec<_>, i64, u32) = receive(&mut rx, MAX_BATCH).await?;
            got += rows.len() as u64;
            let (peer, batch) = (id.to_string(), Batch { rows, cursor, more: left > 0 });
            let stored = self.db(move |s| s.apply(&peer, &batch)).await;
            let percent = (got * 100 / (got + u64::from(left)).max(1)) as u8;
            let before = self.touch(id, |t| {
                t.stuck = stored.as_ref().err().map(|e| format!("Its sessions cannot be stored here: {e}."));
                std::mem::replace(&mut t.percent, percent)
            });
            if percent != before {
                self.changed.send_replace(());
            }
            stored?;
            if left == 0 {
                if got > 0 {
                    self.stored.send_replace(());
                }
                return Ok(());
            }
        }
    }

    async fn ask<T: DeserializeOwned>(&self, computer: &str, ask: &Ask) -> Res<T> {
        check(ask)?;
        let (conn, peer) = self.connect(computer, ASK).await?;
        let reply = question(&conn, &peer, ask).await;
        conn.close(VarInt::from_u32(0), b"");
        reply
    }

    /// Answers one question after the other, until the teammate hangs up.
    async fn reply(&self, conn: &Connection, peer: Peer) -> Res<()> {
        while let Ok((mut tx, mut rx)) = conn.accept_bi().await {
            // Another process can remove a computer too, and its name can be another one than when it called.
            let Some(peer) = self.peer(&peer.id).await? else {
                conn.close(REFUSED, b"");
                break;
            };
            let ask: Ask = receive(&mut rx, MAX_ASK).await?;
            let answer = match check(&ask) {
                Err(e) => Err(e.to_string()),
                Ok(()) if matches!(ask, Ask::FollowUp { .. } | Ask::NewTask { .. }) => self.carry_out(ask, peer).await?.map(Value::from),
                Ok(()) => {
                    let (handler, store) = (self.handler.clone(), self.store.clone());
                    let looked_up = tokio::task::spawn_blocking(move || look_up(&*handler, &store, &peer, ask)).await;
                    looked_up.unwrap_or_else(|_| Err("there was an unexpected problem in AgentMind there".into()))
                }
            };
            send(&mut tx, &clean(&answer)?).await?;
        }
        Ok(())
    }

    /// The request is written down before the handler runs, so a crash can lose it but never repeat it.
    async fn carry_out(&self, ask: Ask, peer: Peer) -> Res<Result<String, String>> {
        let (Ask::FollowUp { request, .. } | Ask::NewTask { request, .. }) = &ask else { return Err("not a message".into()) };
        let (id, request) = (peer.id.clone(), request.clone());
        let kind = (id.clone(), matches!(ask, Ask::NewTask { .. }));
        let lock = held(&self.requests).entry(kind).or_default().clone();
        let _one_at_a_time = lock.lock().await;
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

fn last_change(store: &Store) -> Res<i64> {
    Ok(store.conn.query_row("SELECT coalesce(max(seq), 0) FROM change", [], |r| r.get(0))?)
}

/// Answers what only reads. Nothing here needs to be remembered for a retry.
fn look_up(handler: &dyn Handler, store: &Mutex<Store>, peer: &Peer, ask: Ask) -> Result<Value, String> {
    let answer = match ask {
        Ask::Live { about } => {
            let last = last_change(&held(store));
            let fates = about.into_iter().take(100).map(|request| {
                // Only this teammate's own requests are found.
                let queued = held(store).reply(&peer.id, &request).ok().flatten();
                let fate = queued.map_or(Fate::Gone, |queued| handler.fate(&queued, peer));
                (request, fate)
            });
            let news: News = (handler.live(), last.map_err(|e| e.to_string())?, fates.collect());
            serde_json::to_value(news)
        }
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

fn write_invite(addr: &EndpointAddr, secret: &str) -> Res<String> {
    let invite = serde_json::to_vec(&(addr, secret, checksum(addr, secret)?))?;
    Ok(format!("{INVITE_PREFIX}{}", BASE64URL_NOPAD.encode(&invite)))
}

/// A sentence for the user when an invite does not work from everywhere.
pub fn only_nearby(invite: &str) -> Option<&'static str> {
    let (addr, _) = read_invite(invite).ok()?;
    let limit = "The internet could not be reached, so this invite only works for a computer on the same network.";
    addr.relay_urls().next().is_none().then_some(limit)
}

/// Finds an invite in pasted text. Mail and chat programs break it into lines, and put words and marks around it.
fn read_invite(text: &str) -> Res<(EndpointAddr, String)> {
    if !text.contains(INVITE_PREFIX) {
        return Err(format!("There is no invite in this text. An invite starts with {INVITE_PREFIX} and is one long word.").into());
    }
    let read = |(at, _): (usize, &str)| {
        let code = text[at + INVITE_PREFIX.len()..].chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        let mut code: String = code.take(MAX_SHORT).collect();
        // Words that follow become a tail behind the invite, which reading one value leaves out.
        while !code.len().is_multiple_of(4) {
            code.push('A');
        }
        let bytes = BASE64URL_NOPAD.decode(code.as_bytes()).ok()?;
        let (addr, secret, sum) = serde_json::Deserializer::from_slice(&bytes).into_iter::<(EndpointAddr, String, u32)>().next()?.ok()?;
        (checksum(&addr, &secret).ok()? == sum).then_some((addr, secret))
    };
    let found = text.match_indices(INVITE_PREFIX).take(10).find_map(read);
    found.ok_or("This invite is not complete, or it comes from another version of AgentMind. Copy the whole invite, and check that both computers have the newest version.".into())
}

/// Finds a wrong character. It protects against nothing else.
fn checksum(addr: &EndpointAddr, secret: &str) -> Res<u32> {
    let bytes = serde_json::to_vec(&(addr, secret))?;
    Ok(bytes.iter().fold(7, |sum: u32, byte| sum.wrapping_mul(31).wrapping_add(u32::from(*byte))))
}

/// The name teammates see for this computer. `first` is `first_name()`, asked before the graph is held.
pub fn name(store: &Store, first: &str) -> Res<String> {
    Ok(clean_name(&store.my_name()?.unwrap_or_else(|| first.into())))
}

pub fn set_name(store: &Store, name: &str) -> Res<()> {
    let name = visible(name);
    if name.is_empty() {
        return Err("Write a name that can be seen, so that your team can tell the computers apart.".into());
    }
    Ok(store.set_my_name(&name)?)
}

/// The name until the person picks one. The first call asks a program, for two seconds at most.
pub fn first_name() -> &'static str {
    static FIRST: OnceLock<String> = OnceLock::new();
    FIRST.get_or_init(find_name)
}

/// The account alone would name all computers of one person the same.
fn find_name() -> String {
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    let computer = if cfg!(target_os = "macos") {
        let said = agentmind::ingest::output(std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]), Duration::from_secs(2));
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
        Ask::Live { .. } => return Ok(()),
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

fn cut(link: Link, name: &str) -> Error {
    let why = link.problem(name).unwrap_or_default();
    Box::new(Cut(link, why))
}

/// Why a teammate was not reached.
fn why_not(e: Error) -> Link {
    e.downcast::<Cut>().map_or_else(|e| Link::Stopped(e.to_string()), |cut| cut.0)
}

/// Why a connection to a teammate ended.
fn why_closed(conn: &Connection, Peer { name, synced_at, .. }: &Peer) -> Link {
    match () {
        // This computer heard of it from another member, who had no chance yet to tell it.
        _ if closed_with(conn, REFUSED) && synced_at.is_empty() => {
            Link::Stopped(format!("{name} has not heard of this computer yet. It connects by itself when another computer of the team is online."))
        }
        _ if closed_with(conn, REFUSED) => Link::Removed,
        _ if closed_with(conn, NOT_READY) => Link::Stopped(format!("{name} is still cleaning its history. It connects by itself when that is done.")),
        _ => Link::Offline,
    }
}

/// The other side speaks none of the protocols, which is what an older or newer AgentMind looks like.
fn other_version(e: &ConnectError) -> bool {
    use iroh::endpoint::ConnectingError;
    let (ConnectError::Connection { source, .. } | ConnectError::Connecting { source: ConnectingError::ConnectionError { source, .. }, .. }) = e else {
        return false;
    };
    // TLS alert 120, no_application_protocol.
    matches!(source, ConnectionError::ConnectionClosed(close) if u64::from(close.error_code) == 0x178)
}

/// Why another computer says that something did not work. A person or an agent there may have written it, so it must not
/// pass for a sentence of this AgentMind.
fn said(name: &str, why: &str) -> String {
    // Shortened once more after the filter, so that no half of a secret is left that the filter does not know.
    let why = agentmind::secrets::clean(&why.chars().take(MAX_WHY * 30).collect::<String>());
    format!("{name}: {}", agentmind_changes::visible(&why).chars().take(MAX_WHY).collect::<String>())
}

async fn question<T: DeserializeOwned>(conn: &Connection, peer: &Peer, ask: &Ask) -> Res<T> {
    let reply: Res<Result<T, String>> = async {
        let (mut tx, mut rx) = timeout(MESSAGE_WAIT, conn.open_bi()).await??;
        send(&mut tx, &clean(ask)?).await?;
        receive(&mut rx, MAX_ANSWER).await
    }
    .await;
    let name = &peer.name;
    match (reply, why_closed(conn, peer)) {
        (Ok(reply), _) => reply.map_err(|e| said(name, &e).into()),
        (Err(_), Link::Offline) => Err(format!("The connection to {name} dropped before it answered. {RETRY}").into()),
        (Err(_), link) => Err(cut(link, name)),
    }
}

/// Where this computer can be reached now.
fn address(endpoint: &Endpoint) -> EndpointAddr {
    let addr = endpoint.addr();
    EndpointAddr::from_parts(addr.id, best_first(addr).take(MAX_ADDRESSES))
}

/// The relay, then the address that the internet sees, then those in the networks of the computer itself.
fn best_first(addr: EndpointAddr) -> impl Iterator<Item = TransportAddr> {
    let mut all: Vec<_> = addr.addrs.into_iter().collect();
    all.sort_by_key(|addr| match addr {
        TransportAddr::Ip(std::net::SocketAddr::V4(at)) if at.ip().is_private() || at.ip().is_loopback() || at.ip().is_link_local() => 2,
        TransportAddr::Ip(std::net::SocketAddr::V4(_)) => 1,
        TransportAddr::Ip(_) => 3,
        _ => 0,
    });
    all.into_iter()
}

/// What may be called of an address that comes from another computer, whether it is its own or somebody else's.
fn possible(addr: EndpointAddr, relays: &HashSet<RelayUrl>, most: usize) -> EndpointAddr {
    let id = addr.id;
    let allowed = |addr: &TransportAddr| match addr {
        TransportAddr::Relay(url) => relays.contains(url),
        TransportAddr::Ip(at) => {
            let ip = at.ip();
            let one = !ip.is_multicast() && !ip.is_unspecified() && ip != std::net::Ipv4Addr::BROADCAST;
            one && at.port() >= 1024 // Below are the well-known services, which could be made to answer.
        }
        _ => false,
    };
    EndpointAddr::from_parts(id, best_first(addr).filter(allowed).take(most))
}

/// A hello that is too large would be refused by everyone, and cut this computer off. The hints can go.
fn fitting(mut hello: Hello) -> Res<Hello> {
    if serde_json::to_vec(&hello)?.len() > MAX_HELLO {
        hello.members.iter_mut().for_each(|member| (member.name, member.addr) = (None, None));
    }
    Ok(hello)
}

/// Where a computer said it was, and where another one saw it.
const ADDRESS: &str = "address";
const HINT: &str = "hint";

fn address_at(store: &Store, kind: &str, id: &str, relays: &HashSet<RelayUrl>) -> Option<EndpointAddr> {
    let saved = store.meta(&format!("{kind}:{id}")).ok()??;
    // Checked again, because an older AgentMind kept whatever it was told.
    Some(possible(serde_json::from_str(&saved).ok()?, relays, MAX_ADDRESSES))
}

/// Only helps to find the computer again, so a failure here stops nothing.
fn keep_address(store: &Store, id: &str, addr: &EndpointAddr) {
    if let Ok(addr) = serde_json::to_string(addr)
        && let Err(e) = store.set_meta(&format!("{ADDRESS}:{id}"), &addr)
    {
        eprintln!("agentmind: the address of a teammate was not saved: {e}");
    }
}

/// Keeps what a teammate says about others. Returns those with a new address.
fn take_hints(store: &Store, members: Vec<Member>, relays: &HashSet<RelayUrl>) -> Res<Vec<String>> {
    let mut found = Vec::new();
    for Member { id, name, addr } in members {
        if store.cursor(&id).is_err() {
            continue; // Removed, or one too many.
        }
        if let Some(name) = name {
            store.hint_name(&id, &agentmind::secrets::clean(&clean_name(&name)))?;
        }
        if let Some(addr) = addr.map(|addr| possible(addr, relays, MAX_HINTS)).filter(|addr| addr.id.to_string() == id && !addr.is_empty())
            && store.set_meta(&format!("{HINT}:{id}"), &serde_json::to_string(&addr)?)?
        {
            found.push(id);
        }
    }
    Ok(found)
}

fn clean_name(name: &str) -> String {
    Some(visible(name)).filter(|name| !name.is_empty()).unwrap_or("Unnamed computer".into())
}

/// A name without what nobody can see, and nothing when that is all there is.
fn visible(name: &str) -> String {
    let hidden = |c: char| {
        matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'
            | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
    };
    let name: String = name.chars().filter(|c| !c.is_control() && !hidden(*c)).take(MAX_NAME).collect();
    // These two join letters in some languages, and are nothing alone.
    let joiner = |c: char| c.is_whitespace() || matches!(c, '\u{200c}' | '\u{200d}');
    name.trim_matches(joiner).into()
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

/// Locks a file that only one AgentMind can have. A program that is just being started holds a copy of every open file
/// for a moment, so the lock can outlast the AgentMind that had it.
pub fn lock(file: &File) -> Result<(), TryLockError> {
    let begun = Instant::now();
    loop {
        match file.try_lock() {
            Err(TryLockError::WouldBlock) if begun.elapsed() < Duration::from_secs(2) => std::thread::sleep(Duration::from_millis(20)),
            done => return done,
        }
    }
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
    if let Err(TryLockError::WouldBlock) = lock(&file) {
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
