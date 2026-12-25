//! Contact with the other computers: who is online, where they are, who may talk to this one, and how messages travel.

use crate::invites::KNOCK_WAIT;
use crate::questions::{Ask, Fate, Live, News, question, said};
use crate::{ASK, CONNECT_WAIT, DISCONNECTED, Error, HELLO_WAIT, JOIN, Link, MAX_ADDRESSES, MAX_OPEN, MESSAGE_WAIT, NOT_READY, OTHER_VERSION, GONE, REFUSED, Res, SILENCE, SYNC, Team, log_once};
use agentmind::store::{Store, held};
use agentmind::team::{Apart, Peer};
use iroh::endpoint::{ConnectError, Connection, ConnectionError, Incoming, RecvStream, SendStream, VarInt};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayUrl, TransportAddr};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::sync::{Notify, OwnedSemaphorePermit};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

/// Between two questions to a teammate about what its sessions do. It calls by itself when that changes, so this only
/// finds what was missed.
pub(crate) const LIVE: Duration = Duration::from_secs(30);
/// Between two looks at whether this computer slept or moved to another network.
const LOOK: Duration = Duration::from_secs(5);
/// Until a computer that is offline is tried again. It calls by itself when it is back.
const AGAIN: Duration = Duration::from_secs(10);
/// The longest pause for one that nobody here ever met. It may not exist.
const SELDOM: Duration = Duration::from_secs(10 * 60);

/// The connection ended without a reason.
pub(crate) struct Unclear;

/// Why another computer cannot be asked. Its text is the sentence for the user.
#[derive(Debug)]
pub(crate) struct Cut(pub(crate) Link, String);

impl std::error::Error for Cut {}

impl std::fmt::Display for Cut {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

impl Team {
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
    pub(crate) fn woke_up(&self) {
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
    pub(crate) async fn follow(&self, id: &str, called: &Notify) -> Result<Link, Unclear> {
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
                Err(_) if conn.close_reason().is_some() => return Ok(self.hung_up(&conn, &peer).await),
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
                s.note_apart(&there, false)?;
                Ok((s.note_refusal(&there, false)?, s.cursor(&there)? < last))
            });
            let (back, behind) = look.await.unwrap_or_default();
            if back {
                self.wake.send_replace(()); // It counts again, so the others should hear of it.
            }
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
                _ = conn.closed() => return Ok(self.hung_up(&conn, &peer).await),
                _ = called.notified() => {}
                _ = sleep(LIVE) => {}
            }
        }
    }

    /// Why a teammate ended the connection. Notes it when that computer does not know this one, or a person broke the connection.
    async fn hung_up(&self, conn: &Connection, peer: &Peer) -> Link {
        if closed_with(conn, DISCONNECTED) || closed_with(conn, REFUSED) {
            let (id, apart) = (peer.id.clone(), closed_with(conn, DISCONNECTED));
            if let Err(e) = self.db(move |s| Ok(s.note_apart(&id, apart)?)).await {
                eprintln!("agentmind: that a teammate disconnected this device was not saved: {e}");
            }
        }
        if closed_with(conn, REFUSED) {
            let id = peer.id.clone();
            let noted = self.db(move |s| {
                s.note_unknown(&id)?;
                Ok((s.former()?, s.refused_by(&id)?))
            });
            if let Ok((former, removed)) = noted.await {
                // It can have refused only now, long after somebody new joined.
                self.hang_up(&former, REFUSED);
                return if removed { Link::Removed } else { unheard(&peer.name) };
            }
        }
        why_closed(conn, peer)
    }

    pub(crate) async fn connect(&self, id: &str, protocol: &[u8]) -> Res<(Connection, Peer)> {
        let peer = self.peer(id).await?.ok_or(GONE)?;
        if self.is_disconnected(id).await? {
            return Err(cut(Link::Disconnected, &peer.name));
        }
        if self.is_former(id).await? {
            return Err(cut(Link::Removed, &peer.name));
        }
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
    pub(crate) async fn relays(&self) -> Res<HashSet<RelayUrl>> {
        let mine = self.endpoint().await?.addr();
        let mut relays: HashSet<_> = iroh::defaults::prod::default_relay_map().urls();
        relays.extend(mine.relay_urls().cloned());
        Ok(relays)
    }

    /// Where a computer said it was, and where others saw it. The servers that iroh asks know better, but cannot
    /// always be reached.
    pub(crate) async fn address_of(&self, id: &str) -> Res<EndpointAddr> {
        let (key, id, relays) = (id.parse::<EndpointId>()?, id.to_string(), self.relays().await?);
        self.db(move |s| {
            let known = [address_at(s, ADDRESS, &id, &relays), address_at(s, HINT, &id, &relays)];
            Ok(EndpointAddr::from_parts(key, known.into_iter().flatten().flat_map(|addr| addr.addrs)))
        })
        .await
    }

    pub(crate) async fn is_former(&self, id: &str) -> Res<bool> {
        Ok(self.db(|s| Ok(s.former()?)).await?.iter().any(|former| former == id))
    }

    pub(crate) async fn is_disconnected(&self, id: &str) -> Res<bool> {
        let id = id.to_string();
        Ok(self.db(move |s| Ok(s.apart(&id)?)).await? == Some(Apart::Here))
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
        let known = async || Ok::<_, Error>(if self.is_former(&id).await? { None } else { self.peer(&id).await? });
        let mut peer = known().await?;
        if peer.is_none() {
            // This one may be joining that one right now, and has not stored it yet. After a refusal that one would not count
            // this one as its team until the next call, and could let in a computer of another team.
            let _ = timeout(KNOCK_WAIT, self.admitting.lock()).await;
            peer = known().await?;
        }
        if let Some(peer) = &peer {
            if self.is_disconnected(&id).await? {
                conn.close(DISCONNECTED, b"");
                return Err(cut(Link::Disconnected, &peer.name));
            }
            if !self.db(|s| Ok(is_clean(s))).await? {
                conn.close(NOT_READY, b"");
                return Err("Nothing is shared until AgentMind has cleaned the history on this device. That happens by itself.".into());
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
                Err(e) if e.is::<Cut>() => return, // It calls again and again.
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
}

/// Whether the graph was cleaned with the current secret rules. Until then nothing is shared.
fn is_clean(store: &Store) -> bool {
    let cleaned: Result<String, _> = store.conn.query_row("SELECT value FROM meta WHERE key = 'secret_rules'", [], |r| r.get(0));
    cleaned.is_ok_and(|rules| rules.parse().is_ok_and(|rules: u32| rules >= agentmind::secrets::RULES))
}

pub(crate) fn closed_with(conn: &Connection, code: VarInt) -> bool {
    use iroh::endpoint::ConnectionError::ApplicationClosed;
    matches!(conn.close_reason(), Some(ApplicationClosed(close)) if close.error_code == code)
}

pub(crate) fn cut(link: Link, name: &str) -> Error {
    let why = link.problem(name).unwrap_or_default();
    Box::new(Cut(link, why))
}

/// Why a teammate was not reached.
pub(crate) fn why_not(e: Error) -> Link {
    e.downcast::<Cut>().map_or_else(|e| Link::Stopped(e.to_string()), |cut| cut.0)
}

/// Why a connection to a teammate ended.
pub(crate) fn why_closed(conn: &Connection, Peer { name, synced_at, .. }: &Peer) -> Link {
    match () {
        // This computer heard of it from another member, who had no chance yet to tell it.
        _ if closed_with(conn, REFUSED) && synced_at.is_empty() => unheard(name),
        _ if closed_with(conn, REFUSED) => Link::Removed,
        _ if closed_with(conn, DISCONNECTED) => Link::DisconnectedThere,
        _ if closed_with(conn, NOT_READY) => Link::Stopped(format!("{name} is still cleaning its history. It connects by itself when that is done.")),
        _ => Link::Offline,
    }
}

fn unheard(name: &str) -> Link {
    Link::Stopped(format!("{name} has not heard of this device yet. It connects by itself when another device of the team is online."))
}

/// The other side speaks none of the protocols, which is what an older or newer AgentMind looks like.
pub(crate) fn other_version(e: &ConnectError) -> bool {
    use iroh::endpoint::ConnectingError;
    let (ConnectError::Connection { source, .. } | ConnectError::Connecting { source: ConnectingError::ConnectionError { source, .. }, .. }) = e else {
        return false;
    };
    // TLS alert 120, no_application_protocol.
    matches!(source, ConnectionError::ConnectionClosed(close) if u64::from(close.error_code) == 0x178)
}

/// Where this computer can be reached now.
pub(crate) fn address(endpoint: &Endpoint) -> EndpointAddr {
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
pub(crate) fn possible(addr: EndpointAddr, relays: &HashSet<RelayUrl>, most: usize) -> EndpointAddr {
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

/// Where a computer said it was, and where another one saw it.
pub(crate) const ADDRESS: &str = "address";
pub(crate) const HINT: &str = "hint";

pub(crate) fn address_at(store: &Store, kind: &str, id: &str, relays: &HashSet<RelayUrl>) -> Option<EndpointAddr> {
    let saved = store.meta(&format!("{kind}:{id}")).ok()??;
    // Checked again, because an older AgentMind kept whatever it was told.
    Some(possible(serde_json::from_str(&saved).ok()?, relays, MAX_ADDRESSES))
}

/// Only helps to find the computer again, so a failure here stops nothing.
pub(crate) fn keep_address(store: &Store, id: &str, addr: &EndpointAddr) {
    if let Ok(addr) = serde_json::to_string(addr)
        && let Err(e) = store.set_meta(&format!("{ADDRESS}:{id}"), &addr)
    {
        eprintln!("agentmind: the address of a teammate was not saved: {e}");
    }
}

pub(crate) async fn send(tx: &mut SendStream, message: &impl Serialize) -> Res<()> {
    let bytes = serde_json::to_vec(message)?;
    timeout(MESSAGE_WAIT, async {
        tx.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
        tx.write_all(&bytes).await
    })
    .await??;
    Ok(())
}

pub(crate) async fn receive<T: DeserializeOwned>(rx: &mut RecvStream, max: usize, wait: Duration) -> Res<T> {
    let bytes = timeout(wait, async {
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
