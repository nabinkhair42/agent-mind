//! Finds computers on the same network, and connects two of them: one shows a code, and a person types it on the other.

use crate::contact::{address, closed_with, other_version, possible, receive, send};
use crate::hello::{self, Greeter, Log};
use crate::invites::Whole;
use crate::{CONNECT_WAIT, Error, HELLO_WAIT, Invited, MAX_ADDRESSES, MAX_SHORT, MESSAGE_WAIT, Res, Team, clean_name, limits};
use agentmind::store::held;
use agentmind::team::MAX_COMPUTERS;
use data_encoding::BASE32_NOPAD;
use iroh::endpoint::{Builder, Connection, ConnectionError, Incoming, PortmapperConfig, RecvStream, SendStream, VarInt, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey, TransportAddr, Watcher};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::collections::HashSet;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use swarm_discovery::{Discoverer, Peer};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::error::Elapsed;
use tokio::time::{Instant, sleep, sleep_until, timeout};

pub(crate) const NEARBY: &[u8] = b"agentmind/nearby/2";
/// What this computer is found under. Every program that uses iroh would find the usual name.
const SERVICE: &str = "agentmind";
/// The key of the text in an announcement that holds the name for people.
const NAME: &str = "name";
pub(crate) const MAX_ROWS: usize = 20;
/// A stranger can make up computers. With more names than this on the network, looking starts again. One message can carry
/// 40 KB of addresses once it is read, and up to 256 can be on their way, so the names take about
/// 50 MB at the very most.
pub(crate) const MAX_SEEN: usize = 500;
/// Connections that have not said their name yet.
pub(crate) const MAX_CALLS: usize = 8;
/// Each wrong code can be a guess of a stranger, with a chance of one in a million.
pub(crate) const MAX_TRIES: usize = 3;
pub(crate) const WRONG: VarInt = VarInt::from_u32(1);
pub(crate) const BUSY: VarInt = VarInt::from_u32(2);
pub(crate) const TOO_LONG: VarInt = VarInt::from_u32(3);
pub(crate) const NOT_JOINED: VarInt = VarInt::from_u32(4);

/// How long things may take. Tests take shorter ones.
#[derive(Clone, Copy)]
pub(crate) struct Times {
    pub(crate) visible: Duration,
    /// For a person who has to type the code, each time.
    pub(crate) person: Duration,
    /// For the other computer to join. It tries three times, with 20 seconds each.
    pub(crate) join: Duration,
}

const TIMES: Times = Times { visible: Duration::from_secs(10 * 60), person: Duration::from_secs(2 * 60), join: Duration::from_secs(90) };

/// What a person sees while looking for computers on the same network.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Nearby {
    pub step: Step,
    /// In the order in which they were found.
    pub found: Vec<Found>,
    /// There are more computers than `found` shows.
    pub full: bool,
    /// The system is known to keep messages from AgentMind. It may still find others and be found.
    pub blocked: bool,
    /// Set once this computer looks no longer, and why. `step` still shows how the last attempt ends.
    pub over: Option<Over>,
}

/// A computer that looks too.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// Names it for `connect`. It changes each time that computer looks.
    pub id: String,
    /// What it calls itself, with its digits hidden. Nothing has proved that the name is true.
    pub name: String,
    /// The team already has a computer with this name.
    pub same_name: bool,
}

/// How far connecting to one of them is. Only one is connected at a time.
#[derive(Debug, Default, Clone, PartialEq)]
pub enum Step {
    /// Nobody is being connected.
    #[default]
    Looking,
    /// Waits for the computer with this id to show a code.
    Calling(String),
    /// That computer shows a code, and `code` takes it here.
    Typing {
        /// How many computers the team of this one has, with this one. 1 is no team.
        here: usize,
        there: usize,
        /// How many computers this one ever removed. They will be out of the other team too.
        removed: usize,
        /// How many wrong codes were typed in this attempt.
        wrong: usize,
    },
    /// Another computer called, and the person there types the code that this one shows. The name of that computer is not
    /// told: it could hold another code, written in words.
    Showing {
        code: String,
        here: usize,
        there: usize,
        removed: usize,
    },
    /// The code was right. From here on it finishes by itself, also when the page is closed.
    Connecting,
    /// Both are in one team now.
    Connected {
        /// The names of computers that dropped out of the team, because the other side had removed them.
        dropped: Vec<String>,
    },
    /// Stays until the next attempt or `cancel`, as `Connected` does.
    Failed(Why),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// The code was wrong too often.
    WrongCode,
    NoAnswer,
    /// It is connecting with somebody already.
    Busy,
    /// The other computer cancelled or left before the code was right.
    Stopped,
    /// Nobody typed the code for two minutes.
    TooLong,
    OtherVersion,
    /// The other computer was to join this team and did not. Its screen says why.
    NotJoinedThere,
    /// This computer was to join. The whole text for the person.
    NotJoined(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Over {
    /// Ten minutes have passed.
    Time,
    /// Three codes were wrong.
    Attempts,
    /// This computer cannot look for others. The reason, as a sentence.
    Broken(String),
}

/// Looks for computers, and is seen by them, for ten minutes or until this is dropped. An attempt with the right code
/// goes on after that. Nothing here waits, so the window can call all of it.
pub struct Looking {
    team: Arc<Team>,
    shown: Arc<Shown>,
    presses: mpsc::UnboundedSender<Press>,
}

enum Press {
    Connect(String),
    Code(String),
    Cancel,
}

impl Looking {
    pub fn now(&self) -> Nearby {
        let mut now = held(&self.shown.now).clone();
        if let Step::Connected { dropped } = &mut now.step {
            // The two tell each other about removals just after they connected.
            dropped.clone_from(&held(&self.team.dropped));
        }
        if self.presses.is_closed() {
            // Team sync ended here, and its tasks with it.
            now.over = Some(Over::Broken("The connection to the team was started again. Look once more.".into()));
            if !matches!(now.step, Step::Looking | Step::Connected { .. } | Step::Failed(_)) {
                now.step = Step::Failed(Why::NotJoined("AgentMind was interrupted. Try again if the other computer is not in the list of your team.".into()));
            }
        }
        now
    }

    /// Calls a computer from the list.
    pub fn connect(&self, id: &str) {
        self.press(Press::Connect(id.into()));
    }

    /// The digits that the other computer shows. A space between them does not matter.
    pub fn code(&self, code: &str) {
        self.press(Press::Code(code.chars().filter(char::is_ascii_digit).collect()));
    }

    /// Ends an attempt before the code was right, or puts away how the last one ended.
    pub fn cancel(&self) {
        self.press(Press::Cancel);
    }

    fn press(&self, press: Press) {
        // It fails only when looking is over, and `now` says that.
        let _ = self.presses.send(press);
    }
}

impl Team {
    /// Shows this computer to everyone on the same network, and finds those that look too.
    pub async fn look_nearby(self: &Arc<Self>) -> Res<Looking> {
        let endpoint = way()?.bind().await?;
        let name = shown_name(&self.name().await?);
        let path = self.data.join("finding.log");
        let log = tokio::task::spawn_blocking(move || Log::new(&path)).await?;
        let finder = find(endpoint.clone(), name, log);
        Ok(self.look(endpoint, finder, TIMES))
    }

    pub(crate) fn look(self: &Arc<Self>, endpoint: Endpoint, finder: Finder, times: Times) -> Looking {
        let (presses, pressed) = mpsc::unbounded_channel();
        let shown = Arc::new(Shown::default());
        let look = Look { team: self.clone(), endpoint, shown: shown.clone(), times, rows: Vec::new(), joined: Vec::new(), crossed: None, declined: false, crowded: false, blocked: false, log: finder.log.clone(), team_names: Vec::new() };
        tokio::spawn(look.run(finder, pressed));
        Looking { team: self.clone(), shown, presses }
    }
}

/// How others see the name of this computer while it looks. Somebody could put the digits that a person expects into a
/// name, so a name with four or more shows none. The page puts names in quotation marks, so they have none either.
pub fn shown_name(name: &str) -> String {
    let quotes = |c| matches!(c, '"' | '“' | '”' | '„' | '‟' | '«' | '»' | '″' | '〝' | '〞' | '〟' | '＂');
    let name = clean_name(&agentmind::secrets::clean(&name.replace(quotes, "")));
    if name.chars().filter(|c| c.is_numeric()).count() < 4 { name } else { name.replace(char::is_numeric, "#") }
}

/// A second endpoint with a key that is never saved, so that strangers learn nothing about the one that the team knows. It
/// asks no server.
pub(crate) fn way() -> Res<Builder> {
    let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).portmapper_config(PortmapperConfig::Disabled);
    Ok(builder.alpns(vec![NEARBY.to_vec()]).transport_config(limits()?))
}

/// What a finder tells about the computers on this network.
pub(crate) enum Seen {
    There(EndpointAddr, String),
    Gone(EndpointId),
    /// The same two, from the other way to find computers.
    Heard(EndpointAddr, String),
    Silent(EndpointId),
    Blocked(bool),
    /// It starts again, so everybody has to be found once more. `crowded` when it knew too many.
    Nobody { crowded: bool },
    Broken(String),
}

pub(crate) struct Finder {
    pub(crate) seen: mpsc::Receiver<Seen>,
    /// The computer that is called now. It hears that, and opens its firewall.
    pub(crate) calling: watch::Sender<Option<EndpointId>>,
    pub(crate) log: Log,
    /// Ends with this.
    pub(crate) _task: JoinSet<()>,
}

/// Announces this computer and finds others in two ways at once, because many networks and firewalls let only one through.
fn find(endpoint: Endpoint, name: String, log: Log) -> Finder {
    let ((tell, seen), mut _task) = (mpsc::channel(64), JoinSet::new());
    let (calling, called) = watch::channel(None);
    let (at, says, said, notes) = (endpoint.clone(), name.clone(), tell.clone(), log.clone());
    _task.spawn(async move {
        match hello::socket(&notes).await {
            Ok(socket) => drop(Greeter { endpoint: at, name: says, socket, port: hello::PORT, calling: called, tell: said, log: notes }.run(hello::networks).await),
            Err(e) => drop(said.send(Seen::Broken(format!("The system does not let it: {e}."))).await),
        }
    });
    _task.spawn(announce(endpoint, name, tell, log.clone()));
    Finder { seen, calling, log, _task }
}

/// With small messages to everyone on the network (mDNS).
async fn announce(endpoint: Endpoint, name: String, tell: mpsc::Sender<Seen>, log: Log) {
    let mut addrs = endpoint.watch_addr();
    loop {
        let here = addrs.get();
        let (notice, mut noticed) = mpsc::channel(64);
        let (running, mut names) = (Arc::new(Mutex::new(None)), Names::new(notice));
        let stop = Arc::downgrade(&running);
        let hear = move |id: &str, peer: &Peer| {
            // Stopped from in here, because a task that has to wake up first would leave a flood its time.
            if !names.hear(id, peer.addrs(), peer.txt_attribute(NAME).flatten().unwrap_or_default()) && let Some(running) = stop.upgrade() {
                held(&running).take();
            }
        };
        let nets = hello::networks(log.clone()).await.iter().map(|net| net.at.addr()).collect();
        // A key as it is usually written is too long for a name on the network.
        let me = BASE32_NOPAD.encode(endpoint.id().as_bytes()).to_ascii_lowercase();
        let start = || {
            let mut finder = Discoverer::new_interactive(SERVICE.into(), me).with_callback(hear).with_txt_attributes([(NAME.into(), Some(name.clone()))])?;
            // Otherwise the system chooses one network, which can be the one of a virtual machine.
            finder = finder.with_multicast_interfaces_v4(nets);
            for at in here.ip_addrs() {
                finder = finder.with_addrs(at.port(), [at.ip()]);
            }
            Ok::<_, Error>(finder.spawn(&Handle::current())?)
        };
        match start() {
            Ok(guard) => {
                *held(&running) = Some(guard);
                log.say("mDNS: started".into());
            }
            Err(e) => {
                // The other way goes on.
                log.say(format!("mDNS does not work here: {e}"));
                sleep(Duration::from_secs(30)).await;
                continue;
            }
        }
        let ended = loop {
            let seen = tokio::select! {
                seen = noticed.recv() => match seen {
                    Some(seen) => seen,
                    None => break true,
                },
                // Started again, it also joins a network that is new.
                Ok(now) = addrs.updated() => if now == here { continue } else { break false },
            };
            if tell.send(seen).await.is_err() {
                return;
            }
        };
        let crowded = held(&running).take().is_none();
        if tell.send(Seen::Nobody { crowded }).await.is_err() {
            return;
        }
        if ended {
            sleep(Duration::from_secs(1)).await; // What the old one kept is gone by then, also when the flood goes on.
        }
    }
}

/// Every name that the finder keeps, also those that are no key. It has no limit of its own, and forgets them only slowly.
pub(crate) struct Names {
    known: HashSet<String>,
    /// None once there were too many.
    notice: Option<mpsc::Sender<Seen>>,
}

impl Names {
    pub(crate) fn new(notice: mpsc::Sender<Seen>) -> Self {
        Self { known: HashSet::new(), notice: Some(notice) }
    }

    /// Hears that a computer is at these addresses, or gone when there are none. Returns whether the finder may go on.
    pub(crate) fn hear(&mut self, name: &str, at: &[(IpAddr, u16)], shown: &str) -> bool {
        let Some(notice) = &self.notice else { return false };
        let id = name.parse::<EndpointId>().ok();
        let goes_on = if at.is_empty() {
            self.known.remove(name);
            // This is said only once.
            id.is_none_or(|id| notice.try_send(Seen::Gone(id)).is_ok())
        } else {
            if !self.known.contains(name) {
                self.known.insert(name.into());
            }
            if let Some(id) = id {
                let addrs = at.iter().map(|at| TransportAddr::Ip((*at).into()));
                // It is said again within seconds, so it does not matter when there is no room.
                let _ = notice.try_send(Seen::There(EndpointAddr::from_parts(id, addrs), shown.into()));
            }
            self.known.len() <= MAX_SEEN
        };
        if !goes_on {
            self.notice = None;
        }
        goes_on
    }
}

/// What the person sees, and what the attempts have already given away.
#[derive(Default)]
struct Shown {
    now: Mutex<Nearby>,
    /// How often another computer could check a guess of the code. One that was right does not count.
    guesses: AtomicUsize,
}

impl Shown {
    fn step(&self, step: Step) {
        held(&self.now).step = step;
    }

    fn connecting(&self) -> bool {
        held(&self.now).step == Step::Connecting
    }

    /// No further guess is allowed.
    fn used_up(&self) -> bool {
        self.guesses.load(Ordering::SeqCst) >= MAX_TRIES
    }
}

/// A connection to another computer that looks. It ends with this.
struct Line {
    conn: Connection,
    tx: SendStream,
    rx: RecvStream,
}

impl Drop for Line {
    fn drop(&mut self) {
        self.conn.close(VarInt::from_u32(0), b"");
    }
}

impl Line {
    async fn say(&mut self, message: &impl Serialize) -> Result<(), Why> {
        send(&mut self.tx, message).await.map_err(|e| why(&self.conn, e))
    }

    async fn hear<T: DeserializeOwned>(&mut self, wait: Duration) -> Result<T, Why> {
        receive(&mut self.rx, MAX_SHORT, wait).await.map_err(|e| why(&self.conn, e))
    }
}

/// Why the other computer said nothing more. It sends a number and never a text, because a stranger could write one.
fn why(conn: &Connection, e: Error) -> Why {
    if e.is::<Elapsed>() {
        conn.close(TOO_LONG, b"");
        return Why::TooLong;
    }
    match () {
        _ if closed_with(conn, WRONG) => Why::WrongCode,
        _ if closed_with(conn, BUSY) => Why::Busy,
        _ if closed_with(conn, TOO_LONG) => Why::TooLong,
        _ if closed_with(conn, NOT_JOINED) => Why::NotJoinedThere,
        _ => Why::Stopped,
    }
}

/// What the computer that shows the code says, until the code was right.
#[derive(Serialize, Deserialize)]
pub(crate) enum Turn {
    /// Its half of the key exchange. A second one means that the code was wrong.
    Type(Vec<u8>),
    /// With its own proof that it knows the code.
    Right([u8; 32]),
}

/// Waits for a computer that calls to say how many its team has.
async fn greet(incoming: Incoming) -> Option<(Line, usize)> {
    let greeting = async {
        let conn = incoming.await?;
        let (tx, mut rx) = conn.accept_bi().await?;
        let size = receive(&mut rx, MAX_SHORT, HELLO_WAIT).await?;
        Ok::<_, Error>((Line { conn, tx, rx }, size))
    };
    timeout(HELLO_WAIT, greeting).await.ok()?.ok()
}

struct Row {
    id: EndpointId,
    name: String,
    addr: Option<EndpointAddr>,
    /// Where the other way to find computers saw it.
    heard: Option<EndpointAddr>,
}

struct Attempt {
    with: EndpointId,
    codes: mpsc::UnboundedSender<String>,
    work: Pin<Box<dyn Future<Output = Step> + Send>>,
}

struct Look {
    team: Arc<Team>,
    endpoint: Endpoint,
    shown: Arc<Shown>,
    times: Times,
    rows: Vec<Row>,
    /// Those that this looking already connected. They are not offered again.
    joined: Vec<EndpointId>,
    /// The computer that this one calls, which called at the same moment.
    crossed: Option<(Line, usize)>,
    /// The person cancelled a call. A stranger could go on calling, so nobody else can call until the next looking.
    declined: bool,
    crowded: bool,
    blocked: bool,
    log: Log,
    team_names: Vec<String>,
}

impl Look {
    async fn run(mut self, finder: Finder, mut pressed: mpsc::UnboundedReceiver<Press>) {
        let (mut finder, mut attempt, mut over) = (Some(finder), None::<Attempt>, None);
        let mut greeting = JoinSet::new();
        let (mut left, mut closed, end) = (false, false, Instant::now() + self.times.visible);
        let mut changes = self.team.changes();
        self.read_names().await;
        while !left || attempt.is_some() {
            tokio::select! {
                press = pressed.recv(), if !left => match press {
                    Some(Press::Connect(id)) if attempt.is_none() => attempt = self.start(&id),
                    Some(Press::Connect(_)) => {}
                    Some(Press::Code(code)) => drop(attempt.as_ref().map(|attempt| attempt.codes.send(code))),
                    _ if self.shown.connecting() => {}
                    Some(Press::Cancel) => {
                        self.declined |= matches!(held(&self.shown.now).step, Step::Showing { .. });
                        attempt = None;
                        self.ended(Step::Looking);
                    }
                    None => attempt = None,
                },
                Some(seen) = async { finder.as_mut()?.seen.recv().await }, if finder.is_some() => match seen {
                    Seen::There(addr, name) => {
                        if addr.id != self.endpoint.id() {
                            self.log.say("mDNS: heard a computer".into());
                        }
                        self.found(addr, &name, false);
                    }
                    Seen::Heard(addr, name) => self.found(addr, &name, true),
                    Seen::Silent(id) => self.rows.iter_mut().filter(|row| row.id == id).for_each(|row| row.heard = None),
                    Seen::Blocked(blocked) => self.blocked = blocked,
                    Seen::Gone(id) => self.rows.iter_mut().filter(|row| row.id == id).for_each(|row| row.addr = None),
                    Seen::Nobody { crowded } => {
                        self.crowded |= crowded;
                        self.rows.iter_mut().for_each(|row| row.addr = None);
                    }
                    Seen::Broken(why) => over = Some(Over::Broken(why)),
                },
                Some(incoming) = self.endpoint.accept(), if over.is_none() => {
                    if greeting.len() < MAX_CALLS { drop(greeting.spawn(greet(incoming))) } else { incoming.refuse() }
                }
                Some(called) = greeting.join_next(), if !greeting.is_empty() => {
                    if let Ok(Some((line, size))) = called && let Some((line, size)) = self.called(line, size, &attempt) {
                        // If both pressed Connect, this one's own call ends.
                        attempt = Some(self.answer(line, size));
                    }
                }
                step = async { attempt.as_mut().expect("asked only with one").work.as_mut().await }, if attempt.is_some() => {
                    let with = attempt.take().map(|attempt| attempt.with);
                    // When both pressed Connect, perhaps only the call of the other one gets through.
                    let called = self.crossed.take().filter(|(line, _)| step == Step::Failed(Why::NoAnswer) && line.conn.close_reason().is_none());
                    if let Some(id) = with.filter(|_| matches!(step, Step::Connected { .. })) {
                        self.joined.push(id);
                        self.rows.iter_mut().filter(|row| row.id == id).for_each(|row| (row.addr, row.heard) = (None, None));
                    }
                    match called {
                        Some((line, size)) => attempt = Some(self.answer(line, size)),
                        None => self.ended(step),
                    }
                }
                _ = sleep_until(end), if over.is_none() => over = Some(Over::Time),
                Ok(()) = changes.changed() => self.read_names().await,
            }
            left = left || pressed.is_closed() && pressed.is_empty();
            if left && !self.shown.connecting() {
                attempt = None;
            }
            if attempt.is_none() && self.shown.used_up() {
                over = over.or(Some(Over::Attempts));
            }
            if over.is_some() || left {
                finder = None;
                greeting.abort_all();
                self.rows.clear();
                if attempt.is_none() && !closed {
                    closed = true;
                    let endpoint = self.endpoint.clone();
                    tokio::spawn(async move { endpoint.close().await });
                }
            }
            let with = attempt.as_ref().map(|attempt| attempt.with);
            if let Some(finder) = &finder {
                let calling = with.filter(|_| matches!(held(&self.shown.now).step, Step::Calling(_)));
                finder.calling.send_if_modified(|now| std::mem::replace(now, calling) != calling);
            }
            self.rows.retain(|row| row.addr.is_some() || row.heard.is_some() || with == Some(row.id));
            self.show(&over);
        }
    }

    fn show(&self, over: &Option<Over>) {
        let mut now = held(&self.shown.now);
        let found = |row: &Row| Found {
            id: row.id.to_string(),
            name: row.name.clone(),
            same_name: self.team_names.contains(&row.name),
        };
        now.found = self.rows.iter().take(MAX_ROWS).map(found).collect();
        now.full = self.crowded || self.rows.len() > MAX_ROWS;
        now.blocked = self.blocked;
        now.over.clone_from(over);
    }

    async fn read_names(&mut self) {
        let names = self.team.db(|s| s.peers()?.into_iter().map(|p| Ok(shown_name(&s.given_name(&p.id)?.unwrap_or(p.name)))).collect());
        self.team_names = names.await.unwrap_or_default();
    }

    fn found(&mut self, addr: EndpointAddr, name: &str, heard: bool) {
        if addr.id == self.endpoint.id() || self.joined.contains(&addr.id) {
            return;
        }
        // Anybody can announce an address, so not every one is called. No relay is needed here.
        let addr = possible(addr, &HashSet::new(), MAX_ADDRESSES);
        // The name stays, or a row could turn into somebody else.
        let ix = self.rows.iter().position(|row| row.id == addr.id).unwrap_or_else(|| {
            self.rows.push(Row { id: addr.id, name: shown_name(name), addr: None, heard: None });
            self.rows.len() - 1
        });
        let row = &mut self.rows[ix];
        *if heard { &mut row.heard } else { &mut row.addr } = Some(addr);
    }

    /// A computer calls. Returns it if it gets a code now. When this one calls that one too, the call of the smaller key
    /// counts, so that both choose the same.
    fn called(&mut self, line: Line, size: usize, attempt: &Option<Attempt>) -> Option<(Line, usize)> {
        if attempt.is_none() && !self.declined {
            return Some((line, size));
        }
        let id = line.conn.remote_id();
        let crossing = attempt.as_ref().is_some_and(|attempt| attempt.with == id) && matches!(held(&self.shown.now).step, Step::Calling(_));
        if crossing && id < self.endpoint.id() {
            return Some((line, size));
        }
        if crossing && self.crossed.is_none() {
            self.crossed = Some((line, size));
        } else {
            line.conn.close(BUSY, b"");
        }
        None
    }

    fn start(&self, id: &str) -> Option<Attempt> {
        let id = id.parse().ok()?;
        let row = self.rows.iter().find(|row| row.id == id).filter(|row| row.addr.is_some() || row.heard.is_some())?;
        let addr = EndpointAddr::from_parts(id, [&row.heard, &row.addr].into_iter().flatten().flat_map(|addr| addr.addrs.clone()));
        self.shown.step(Step::Calling(id.to_string()));
        Some(self.attempt(id, |talk| Box::pin(talk.call(addr))))
    }

    fn answer(&mut self, line: Line, there: usize) -> Attempt {
        self.crossed = None;
        self.shown.step(Step::Looking);
        self.attempt(line.conn.remote_id(), |talk| Box::pin(talk.answer(line, there)))
    }

    fn attempt(&self, with: EndpointId, work: impl FnOnce(Talk) -> Pin<Box<dyn Future<Output = Step> + Send>>) -> Attempt {
        let (codes, typed) = mpsc::unbounded_channel();
        let talk = Talk { team: self.team.clone(), endpoint: self.endpoint.clone(), shown: self.shown.clone(), times: self.times, typed };
        Attempt { with, codes, work: work(talk) }
    }

    fn ended(&mut self, step: Step) {
        self.crossed = None;
        match &step {
            Step::Connected { .. } => self.log.say("Connecting: done".into()),
            // Its text can have names.
            Step::Failed(Why::NotJoined(_)) => self.log.say("Connecting: the code was right, but it did not join".into()),
            Step::Failed(why) => self.log.say(format!("Connecting: {why:?}")),
            _ => {}
        }
        self.shown.step(step);
    }
}

/// One attempt to connect with one computer.
struct Talk {
    team: Arc<Team>,
    endpoint: Endpoint,
    shown: Arc<Shown>,
    times: Times,
    /// The codes that the person typed.
    typed: mpsc::UnboundedReceiver<String>,
}

impl Talk {
    async fn call(mut self, to: EndpointAddr) -> Step {
        let done = async {
            let conn = match timeout(CONNECT_WAIT, self.endpoint.connect(to, NEARBY)).await {
                Ok(Ok(conn)) => conn,
                Ok(Err(e)) if other_version(&e) => return Err(Why::OtherVersion),
                _ => return Err(Why::NoAnswer),
            };
            let (tx, rx) = conn.open_bi().await.map_err(|e| why(&conn, e.into()))?;
            let mut line = Line { conn, tx, rx };
            let (here, removed) = self.sizes().await?;
            line.say(&here).await?;
            // It may be calling this one too, and answers only once its own call failed.
            let there = real(line.hear(CONNECT_WAIT + HELLO_WAIT).await?)?;
            self.type_code(&mut line, here, there, removed).await?;
            let invite: String = line.hear(MESSAGE_WAIT).await?;
            // It opens its firewall for these. An older one does not listen.
            if let Ok(endpoint) = self.team.endpoint().await {
                let _ = line.say(&address(&endpoint)).await;
            }
            let joined = self.team.join_as(&invite, true).await;
            joined.map(drop).map_err(|e| {
                line.conn.close(NOT_JOINED, b"");
                not_joined(e)
            })
        };
        done.await.map_or_else(Step::Failed, |()| Step::Connected { dropped: Vec::new() })
    }

    async fn answer(self, mut line: Line, there: usize) -> Step {
        let done = async {
            let (there, (here, removed)) = (real(there)?, self.sizes().await?);
            line.say(&here).await?;
            let code = new_code();
            self.shown.step(Step::Showing { code: code.clone(), here, there, removed });
            self.show_code(&mut line, &code).await?;
            let invite = self.team.invite().await.map_err(|e| {
                line.conn.close(NOT_JOINED, b"");
                not_joined(e)
            })?;
            if line.say(&invite).await.is_ok() {
                tokio::select! {
                    _ = timeout(self.times.join, self.used(&line.conn, &invite)) => {}
                    () = self.let_in(&mut line.rx) => {}
                }
            }
            // The last word: it can have joined at this very moment. What the other computer says counts for nothing.
            match self.team.cancel(&invite).await {
                Ok(Invited::Used | Invited::Member) => Ok(()),
                _ => Err(Why::NotJoinedThere),
            }
        };
        done.await.map_or_else(Step::Failed, |()| Step::Connected { dropped: Vec::new() })
    }

    /// Lets the other computer through the firewall of this one while it joins. It knew the code.
    async fn let_in(&self, rx: &mut RecvStream) {
        if let (Ok(addr), Ok(endpoint)) = (receive(rx, MAX_SHORT, MESSAGE_WAIT).await, self.team.endpoint().await) {
            let addr = possible(addr, &HashSet::new(), MAX_ADDRESSES);
            loop {
                hello::open(endpoint.clone(), addr.clone()).await;
                sleep(Duration::from_secs(1)).await;
            }
        }
        std::future::pending().await
    }

    /// Waits until the invite is used, or the other computer gave up. When only the line broke, it may still join.
    async fn used(&self, conn: &Connection, invite: &str) {
        let (mut changes, mut broken) = (self.team.changes(), false);
        while matches!(self.team.invited(invite).await, Ok(Invited::Waiting)) {
            tokio::select! {
                _ = changes.changed() => {}
                why = conn.closed(), if !broken => match why {
                    ConnectionError::ApplicationClosed(_) => return,
                    _ => broken = true,
                }
            }
        }
    }

    /// How many computers this one's team has, with itself, and how many were ever removed from it.
    async fn sizes(&self) -> Result<(usize, usize), Why> {
        let sizes = self.team.db(|s| Ok(((s.teammates("")? + 1).min(MAX_COMPUTERS as usize), s.removed()?.len())));
        sizes.await.map_err(not_joined)
    }

    /// Lets the person type the code that the other computer shows, until it is right.
    async fn type_code(&mut self, line: &mut Line, here: usize, there: usize, removed: usize) -> Result<(), Why> {
        let (shows, types) = (line.conn.remote_id(), self.endpoint.id());
        // The other computer makes the code by itself, and checks one at once.
        let (mut turn, mut wrong) = (line.hear(HELLO_WAIT).await?, 0);
        loop {
            let Turn::Type(theirs) = turn else { return Err(Why::Stopped) };
            // Typed before there was a field for it.
            while self.typed.try_recv().is_ok() {}
            self.shown.step(Step::Typing { here, there, removed, wrong });
            let code = tokio::select! {
                code = self.typed.recv() => code.ok_or(Why::Stopped)?,
                e = line.conn.closed() => return Err(why(&line.conn, e.into())),
                () = sleep(self.times.person) => {
                    line.conn.close(TOO_LONG, b"");
                    return Err(Why::TooLong);
                }
            };
            let (half, mine) = Half::typed(&code, &shows, &types);
            let (proof, expected) = half.proofs(&theirs).ok_or(Why::Stopped)?;
            // With the proof, whoever is there can check one guess.
            self.shown.guesses.fetch_add(1, Ordering::SeqCst);
            line.say(&(mine, proof)).await?;
            turn = match line.hear(HELLO_WAIT).await? {
                Turn::Right(proof) if proof == expected => break,
                // It only says that the code was right.
                Turn::Right(_) => return Err(Why::Stopped),
                Turn::Type(_) if self.shown.used_up() => {
                    line.conn.close(WRONG, b"");
                    return Err(Why::WrongCode);
                }
                again => again,
            };
            wrong += 1;
        }
        self.agreed();
        Ok(())
    }

    /// Waits until the code was typed on the other computer.
    async fn show_code(&self, line: &mut Line, code: &str) -> Result<(), Why> {
        let (shows, types) = (self.endpoint.id(), line.conn.remote_id());
        loop {
            let (half, mine) = Half::shown(code, &shows, &types);
            line.say(&Turn::Type(mine)).await?;
            let (theirs, proof): (Vec<u8>, [u8; 32]) = line.hear(self.times.person).await?;
            self.shown.guesses.fetch_add(1, Ordering::SeqCst);
            match half.proofs(&theirs) {
                Some((expected, mine)) if proof == expected => {
                    line.say(&Turn::Right(mine)).await?;
                    self.agreed();
                    return Ok(());
                }
                _ if self.shown.used_up() => {
                    line.conn.close(WRONG, b"");
                    return Err(Why::WrongCode);
                }
                _ => {}
            }
        }
    }

    fn agreed(&self) {
        self.shown.guesses.fetch_sub(1, Ordering::SeqCst);
        held(&self.team.dropped).clear();
        self.shown.step(Step::Connecting);
    }
}

/// One side of a key exchange that works only if both sides have the same code (SPAKE2). Somebody who listens learns nothing
/// about the code, and somebody in the middle can try one code each time. It holds for the keys of these two computers only.
pub(crate) struct Half(Spake2<Ed25519Group>);

impl Half {
    pub(crate) fn shown(code: &str, shows: &EndpointId, types: &EndpointId) -> (Self, Vec<u8>) {
        let (half, message) = Spake2::start_a(&Password::new(code), &Identity::new(shows.as_bytes()), &Identity::new(types.as_bytes()));
        (Self(half), message)
    }

    pub(crate) fn typed(code: &str, shows: &EndpointId, types: &EndpointId) -> (Self, Vec<u8>) {
        let (half, message) = Spake2::start_b(&Password::new(code), &Identity::new(shows.as_bytes()), &Identity::new(types.as_bytes()));
        (Self(half), message)
    }

    /// How the computer where the code was typed proves that it has the same key, and how the one that shows it does.
    pub(crate) fn proofs(self, theirs: &[u8]) -> Option<([u8; 32], [u8; 32])> {
        let key = self.0.finish(theirs).ok()?;
        let proof = |who: &[u8]| Sha256::new().chain_update(b"agentmind/nearby/2 ").chain_update(who).chain_update(&key).finalize().into();
        Some((proof(b"typed"), proof(b"shown")))
    }
}

fn not_joined(e: Error) -> Why {
    Why::NotJoined(if e.is::<Whole>() { e.to_string() } else { format!("The computers did not connect. {e}") })
}

/// The size of a team that can be true. A larger one could be a message to the person.
fn real(size: usize) -> Result<usize, Why> {
    if (1..=MAX_COMPUTERS as usize).contains(&size) { Ok(size) } else { Err(Why::Stopped) }
}

/// Six random digits.
fn new_code() -> String {
    let random = SecretKey::generate().to_bytes();
    let start = random.first_chunk().map_or(0, |start| u64::from_be_bytes(*start));
    format!("{:06}", start % 1_000_000)
}
