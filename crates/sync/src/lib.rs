//! Encrypted peer-to-peer sync of the knowledge graph between teammates.
//!
//! Computers connect directly with iroh and prove who they are with their key. Everything except joining is
//! refused unless the other computer is in the team. Each one sends only its own rows, so the connection
//! also proves whose rows they are.

mod contact;
mod exchange;
mod files;
mod hello;
mod invites;
mod nearby;
mod questions;

pub use files::{NEEDS_NEW, Opened, What};
pub use invites::{INVITE_LIFE, Invited, only_nearby};
pub use nearby::{Found, Looking, Nearby, Over, Step, Why, shown_name};
pub use questions::{Changed, Delivery, Fate, Handler, Live, LiveSession, ONLY_MINE, Paused, RETRY, Work};

use agentmind::store::{Store, held};
use agentmind::team::{Apart, Peer};
use data_encoding::HEXLOWER;
use exchange::Told;
use invites::Made;
use iroh::endpoint::{Builder, QuicTransportConfig, VarInt, WeakConnectionHandle, default_relay_mode, presets};
use iroh::{Endpoint, RelayMode, SecretKey, Watcher};
use std::collections::HashMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, Semaphore, watch};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Res<T> = Result<T, Error>;

// A higher number whenever the messages change, so that an older AgentMind is recognized instead of misread.
const JOIN: &[u8] = b"agentmind/join/6";
const SYNC: &[u8] = b"agentmind/sync/5";
const ASK: &[u8] = b"agentmind/ask/5";

const CONNECT_WAIT: Duration = Duration::from_secs(10);
/// How long a computer can be silent before it counts as offline. A change of network usually takes less.
const SILENCE: Duration = Duration::from_secs(15);
/// Between two signs of life on a connection that is not used. Fewer wake a laptop less often.
const ALIVE: Duration = Duration::from_secs(7);
/// For someone we do not know yet.
const HELLO_WAIT: Duration = Duration::from_secs(10);
const MESSAGE_WAIT: Duration = Duration::from_secs(60);
/// For the answer of a session. The other computer gives up after 100 seconds, see `ANSWER_TIME` in agentmind-messaging.
const ANSWER_WAIT: Duration = Duration::from_secs(105);

const MAX_SHORT: usize = 4 * 1024;
/// The most characters a computer's name keeps.
pub const MAX_NAME: usize = 60;
const OTHER_VERSION: &str = "has another version of AgentMind. Update AgentMind on both devices.";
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
const REFUSED: VarInt = VarInt::from_u32(1);
const REMOVED: VarInt = VarInt::from_u32(2);
const USED: VarInt = VarInt::from_u32(3);
const RAN_OUT: VarInt = VarInt::from_u32(4);
/// The secret filter has not cleaned the graph yet.
const NOT_READY: VarInt = VarInt::from_u32(5);
const TWO_TEAMS: VarInt = VarInt::from_u32(6);
/// The person here broke the connection, and can connect again. An older AgentMind shows this computer as offline.
const DISCONNECTED: VarInt = VarInt::from_u32(7);

const GONE: &str = "That device is not in the team.";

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
    /// The person here broke the connection. `Team::reconnect` ends that.
    Disconnected,
    /// The person there did.
    DisconnectedThere,
    /// It no longer knows this computer, because somebody removed it from the team.
    Removed,
    /// It can be reached, but the two cannot work together. A sentence for the user.
    Stopped(String),
}

impl Link {
    pub fn online(&self) -> bool {
        matches!(self, Self::FirstSync(_) | Self::Online)
    }

    /// Nothing travels between the two before a person does something, so its sessions leave the lists.
    pub fn apart(&self) -> bool {
        matches!(self, Self::Disconnected | Self::DisconnectedThere | Self::Removed)
    }

    /// Why the computer with this name cannot be used, as a sentence.
    pub fn problem(&self, name: &str) -> Option<String> {
        match self {
            Self::Offline => Some(format!("{name} is offline. Try again when AgentMind is open there.")),
            Self::Disconnected => Some(format!("{name} is not connected.")),
            Self::DisconnectedThere => Some(format!("{name} is not connected. Press Reconnect there.")),
            Self::Removed => Some(format!("{name} no longer knows this device. Ask for a new invite.")),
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
    /// The person here said that it is theirs too.
    pub mine: bool,
    pub link: Link,
    /// Empty while it is not online.
    pub live: Live,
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

/// One stream is all we ever need from the other side. The window grows once we know who it is.
fn limits() -> Res<QuicTransportConfig> {
    Ok(QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(VarInt::from_u32(1))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        .datagram_receive_buffer_size(None)
        .max_idle_timeout(Some(SILENCE.try_into()?))
        .keep_alive_interval(ALIVE)
        .default_path_keep_alive_interval(ALIVE)
        .receive_window(VarInt::from_u32(64 * 1024))
        .build())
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
    /// The same for the files that one computer sends, which is true, and for the pictures that it looks at. So it can fill
    /// only so much memory.
    carrying: Mutex<HashMap<(String, bool), Turn>>,
    /// One for each connection that has not shown yet that it belongs to the team.
    strangers: Arc<Semaphore>,
    joining: Semaphore,
    /// Held while a computer is let in, and while this one joins another. Never while waiting for one that wants to join.
    admitting: tokio::sync::Mutex<()>,
    /// The names of computers that dropped out because another computer had removed them, since the last nearby attempt.
    dropped: Mutex<Vec<String>>,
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
            carrying: Mutex::default(),
            strangers: Arc::new(Semaphore::new(MAX_STRANGERS)),
            joining: Semaphore::new(MAX_JOINING),
            admitting: tokio::sync::Mutex::default(),
            dropped: Mutex::default(),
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
        let limits = limits()?;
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
    /// follow when they next sync. It can only come back with a new invite, as a new computer. When it removed this one
    /// too, this one also gets a new key, with the next invite made here.
    /// The copy of the graph it already has cannot be taken back or erased.
    pub async fn remove(&self, computer: &str) -> Res<()> {
        if self.peer(computer).await?.is_none() {
            return Err(GONE.into());
        }
        let id = [computer.to_string()];
        self.shut_out(&self.db(move |s| Ok(s.update_team(&[], &id)?)).await?);
        Ok(())
    }

    /// Breaks the connection to a computer. Nothing is sent to it or taken from it until `reconnect`, also after a restart.
    pub async fn disconnect(&self, computer: &str) -> Res<()> {
        let id = computer.to_string();
        self.peer(computer).await?.ok_or(GONE)?;
        // First, so that no connection can begin after the others are closed.
        self.db(move |s| Ok(s.disconnect(&id)?)).await?;
        self.hang_up(&[computer.into()], DISCONNECTED);
        self.changed.send_replace(());
        Ok(())
    }

    /// Says whether another computer belongs to the person here. It is told that it can go on with more sessions now.
    pub async fn set_mine(&self, computer: &str, mine: bool) -> Res<()> {
        let id = computer.to_string();
        self.peer(computer).await?.ok_or(GONE)?;
        self.db(move |s| Ok(s.set_mine(&id, mine)?)).await
    }

    /// Connects again to a computer that `disconnect` was called for.
    pub async fn reconnect(&self, computer: &str) -> Res<()> {
        let id = computer.to_string();
        self.peer(computer).await?.ok_or(GONE)?;
        self.db(move |s| Ok(s.reconnect(&id)?)).await?;
        self.touch(computer, |t| {
            t.link = Link::Connecting;
            t.called.notify_one();
        });
        self.changed.send_replace(());
        Ok(())
    }

    fn shut_out(&self, removed: &[String]) {
        if removed.is_empty() {
            return;
        }
        // Open invites end by themselves, because `Made` counts the removals: the removed computer may have seen them.
        self.hang_up(removed, REFUSED);
        // Tell the others now instead of at the next interval.
        self.wake.send_replace(());
        self.changed.send_replace(());
    }

    fn hang_up(&self, on: &[String], why: VarInt) {
        held(&self.open).retain(|(id, conn)| {
            let Some(conn) = conn.upgrade() else { return false };
            if on.contains(id) {
                conn.close(why, b"");
            }
            !on.contains(id)
        });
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
        let peers: Vec<_> = self.db(|s| s.peers()?.into_iter().map(|peer| Ok((s.apart(&peer.id)?, s.is_mine(&peer.id)?, peer))).collect()).await?;
        let near = held(&self.near);
        Ok(peers
            .into_iter()
            .map(|(apart, mine, peer)| {
                if let Some(who) = apart {
                    let link = if who == Apart::Here { Link::Disconnected } else { Link::DisconnectedThere };
                    return Near { peer, mine, link, live: Live::default() };
                }
                let Some(touch) = near.get(&peer.id) else { return Near { peer, mine, link: Link::Connecting, live: Live::default() } };
                let link = match (&touch.link, &touch.stuck) {
                    (Link::Online, Some(why)) => Link::Stopped(why.clone()),
                    (Link::Online, None) if peer.synced_at.is_empty() => Link::FirstSync(touch.percent),
                    (link, _) => link.clone(),
                };
                Near { peer, mine, link, live: touch.live.clone() }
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

    /// Ends `run` and all connections politely. After this, `open` can be called again.
    pub async fn close(&self) {
        self.closed.send_replace(true);
        if let Some((endpoint, _file)) = self.net.lock().await.take() {
            endpoint.close().await;
        }
    }

    async fn peer(&self, id: &str) -> Res<Option<Peer>> {
        Ok(self.peers().await?.into_iter().find(|p| p.id == id))
    }

    async fn db<T: Send + 'static>(&self, f: impl FnOnce(&mut Store) -> Res<T> + Send + 'static) -> Res<T> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || f(&mut held(&store))).await?
    }
}

/// The name teammates see for this computer. `first` is `first_name()`, asked before the graph is held.
pub fn name(store: &Store, first: &str) -> Res<String> {
    Ok(clean_name(&store.my_name()?.unwrap_or_else(|| first.into())))
}

pub fn set_name(store: &Store, name: &str) -> Res<()> {
    let name = visible(name);
    if name.is_empty() {
        return Err("Write a name that can be seen, so that your team can tell the devices apart.".into());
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
        return Err("AgentMind is already running on this device.".into());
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
