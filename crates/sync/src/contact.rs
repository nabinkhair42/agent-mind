mod address;

use crate::invites::KNOCK_WAIT;
use crate::questions::{Ask, Fate, Live, MAX_ABOUT, News, question, said};
use crate::{
    ASK, CONNECT_WAIT, DISCONNECTED, Error, GONE, HELLO_WAIT, JOIN, Link, MAX_OPEN, MESSAGE_WAIT, NOT_READY,
    OTHER_VERSION, REFUSED, Res, SILENCE, SYNC, Team, log_once,
};
pub(crate) use address::{ADDRESS, HINT, address, address_at, keep_address, possible};
use agentmind::store::{Store, held};
use agentmind::team::{Apart, Peer};
use iroh::endpoint::{ConnectError, Connection, ConnectionError, Incoming, RecvStream, SendStream, VarInt};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayUrl};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};
use tokio::sync::{Notify, OwnedSemaphorePermit};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

/// A teammate calls by itself when something changes, so this only finds what was missed.
pub(crate) const LIVE: Duration = Duration::from_secs(30);
const LOOK: Duration = Duration::from_secs(5);
/// A computer that was offline calls by itself when it is back.
const AGAIN: Duration = Duration::from_secs(10);
/// The longest pause for one that nobody here ever met. It may not exist.
const SELDOM: Duration = Duration::from_secs(10 * 60);

pub(crate) struct Unclear;

impl Team {
    /// Until `close` is called. Without a team it only waits.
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
            self.let_go();
            self.end_left_shells();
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
                    let before: HashSet<String> = known
                        .replace(removed.iter().cloned().collect())
                        .unwrap_or_else(|| removed.iter().cloned().collect());
                    self.shut_out(&removed.into_iter().filter(|id| !before.contains(id)).collect::<Vec<_>>());
                }
            }
            sleep(Duration::from_secs(1)).await;
        }
    }

    async fn keep_up(self: Arc<Self>, id: String) -> Option<String> {
        tokio::join!(self.keep_in_touch(&id), self.keep_synced(&id));
        held(&self.near).remove(&id);
        Some(id)
    }

    async fn keep_in_touch(&self, id: &str) {
        let (mut wake, mut moved, called) =
            (self.wake.subscribe(), self.moved.subscribe(), self.touch(id, |t| t.called.clone()));
        let (mut resets, mut pause) = (0, AGAIN);
        while !matches!(self.peer(id).await, Ok(None)) {
            let link = self.follow(id, &called).await;
            // It hung up, and the packet that says why was lost, or is from before an invite. Asked again, it says so again.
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

    pub(crate) async fn follow(&self, id: &str, called: &Notify) -> Result<Link, Unclear> {
        let new = matches!(self.peer(id).await, Ok(Some(peer)) if peer.synced_at.is_empty());
        let joins = self.touch(id, |t| t.joins.load(Ordering::Relaxed));
        let first = async {
            let _place = if new { self.meeting.acquire().await.ok() } else { None };
            self.connect(id, ASK).await
        };
        let conn = {
            tokio::pin!(first);
            loop {
                tokio::select! {
                    conn = &mut first => break Some(conn),
                    // It is back, maybe at another address than the one being tried. What a member says about others also
                    // wakes this, and gets nobody past the places who did not call here.
                    _ = called.notified() => {
                        if !new || held(&self.open).iter().any(|(other, _)| other == id) {
                            break None;
                        }
                    }
                }
            }
        };
        // Only after the first try is dropped: it can hold the lock on the network, and nothing moves it on any more.
        let conn = match conn {
            Some(conn) => conn,
            None => self.connect(id, ASK).await,
        };
        let (conn, peer) = match conn {
            Ok(conn) => conn,
            Err(e) => return Ok(why_not(e)),
        };
        let mut failed = false;
        let mut open = Vec::new();
        loop {
            if open.is_empty() {
                let (handler, from) = (self.handler.clone(), id.to_string());
                open = tokio::task::spawn_blocking(move || handler.unanswered(&from)).await.unwrap_or_default();
            }
            let mut about: Vec<String> = open.drain(..open.len().min(MAX_ABOUT)).collect();
            let ask = Ask::Live { about: about.clone() };
            let (live, last, mut fates): News = match question(&conn, &peer, &ask).await {
                Ok(answer) => answer,
                Err(_) if matches!(conn.close_reason(), Some(ConnectionError::Reset)) => return Err(Unclear),
                Err(_) if conn.close_reason().is_some() => return self.hung_up(&conn, &peer, joins).await,
                // One slow answer says nothing about the computer.
                Err(_) if !std::mem::replace(&mut failed, true) => continue,
                Err(_) => {
                    conn.close(VarInt::from_u32(0), b"");
                    return Ok(Link::Stopped(format!(
                        "{} is online but does not answer. AgentMind keeps trying.",
                        peer.name
                    )));
                }
            };
            failed = false;
            // It decides only about what it was asked, and once.
            fates.retain(|(request, _)| {
                about.iter().position(|asked| asked == request).map(|at| about.swap_remove(at)).is_some()
            });
            if !fates.is_empty() {
                let joined = live.joined.as_deref().unwrap_or_default();
                let told = |request: &String, fate| match fate {
                    Fate::Failed(why) => Fate::Failed(said(&peer.name, &why)),
                    Fate::Waits if joined.contains(request) => Fate::Joined,
                    fate => fate,
                };
                let fates: Vec<_> = fates.into_iter().map(|(request, fate)| (told(&request, fate), request)).collect();
                let (handler, from) = (self.handler.clone(), id.to_string());
                let _ = tokio::task::spawn_blocking(move || {
                    fates.into_iter().for_each(|(fate, request)| handler.ended(&from, &request, fate))
                })
                .await;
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
            if !open.is_empty() {
                continue; // The rest did not fit into this question.
            }
            tokio::select! {
                _ = conn.closed() => return self.hung_up(&conn, &peer, joins).await,
                _ = called.notified() => {}
                _ = sleep(LIVE) => {}
            }
        }
    }

    /// `joins` is from before the call. An invite since then ended what this one says of a refusal.
    async fn hung_up(&self, conn: &Connection, peer: &Peer, joins: usize) -> Result<Link, Unclear> {
        if closed_with(conn, DISCONNECTED) || closed_with(conn, REFUSED) {
            let (id, apart) = (peer.id.clone(), closed_with(conn, DISCONNECTED));
            if let Err(e) = self.db(move |s| Ok(s.note_apart(&id, apart)?)).await {
                eprintln!("agentmind: that a teammate disconnected this device was not saved: {e}");
            }
        }
        if closed_with(conn, REFUSED) {
            let (id, now) = (peer.id.clone(), self.touch(&peer.id, |t| t.joins.clone()));
            let noted = self.db(move |s| {
                if now.load(Ordering::Relaxed) != joins {
                    return Ok(None);
                }
                s.note_unknown(&id)?;
                Ok(Some((s.former()?, s.refused_by(&id)?)))
            });
            let noted = noted.await;
            if matches!(noted, Ok(None)) {
                return Err(Unclear);
            }
            if let Ok(Some((former, removed))) = noted {
                // It can have refused only now, long after somebody new joined.
                self.hang_up(&former, REFUSED);
                return Ok(if removed { Link::Removed } else { unheard(&peer.name) });
            }
        }
        Ok(why_closed(conn, peer))
    }

    pub(crate) async fn may_call(&self, id: &str) -> Res<Peer> {
        let peer = self.peer(id).await?.ok_or(GONE)?;
        if self.is_disconnected(id).await? {
            return Err(cut(Link::Disconnected, &peer.name));
        }
        if self.is_former(id).await? {
            return Err(cut(Link::Removed, &peer.name));
        }
        Ok(peer)
    }

    pub(crate) async fn connect(&self, id: &str, protocol: &[u8]) -> Res<(Connection, Peer)> {
        let peer = self.may_call(id).await?;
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
            Ok(Err(e)) if other_version(&e) => {
                Err(cut(Link::Stopped(format!("{} {OTHER_VERSION}", peer.name)), &peer.name))
            }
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

    /// The servers that iroh asks know better, but cannot always be reached.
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

    /// None if it is not in the team. Everything but joining starts here.
    pub(crate) async fn admitted(&self, conn: &Connection) -> Res<Option<Peer>> {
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
                return Err(
                    "Nothing is shared until AgentMind has cleaned the history on this device. That happens by itself."
                        .into(),
                );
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
                Err(Error::Cut { .. }) => return, // It calls again and again.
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

/// With the current secret rules. Until then nothing is shared.
fn is_clean(store: &Store) -> bool {
    let cleaned: Result<String, _> =
        store.conn.query_row("SELECT value FROM meta WHERE key = 'secret_rules'", [], |r| r.get(0));
    cleaned.is_ok_and(|rules| rules.parse().is_ok_and(|rules: u32| rules >= agentmind::secrets::RULES))
}

pub(crate) fn closed_with(conn: &Connection, code: VarInt) -> bool {
    use iroh::endpoint::ConnectionError::ApplicationClosed;
    matches!(conn.close_reason(), Some(ApplicationClosed(close)) if close.error_code == code)
}

pub(crate) fn cut(link: Link, name: &str) -> Error {
    let why = link.problem(name).unwrap_or_default();
    Error::Cut { link, why }
}

pub(crate) fn why_not(e: Error) -> Link {
    match e {
        Error::Cut { link, .. } => link,
        e => Link::Stopped(e.to_string()),
    }
}

pub(crate) fn why_closed(conn: &Connection, Peer { name, synced_at, .. }: &Peer) -> Link {
    match () {
        // This computer heard of it from another member, who had no chance yet to tell it.
        _ if closed_with(conn, REFUSED) && synced_at.is_empty() => unheard(name),
        _ if closed_with(conn, REFUSED) => Link::Removed,
        _ if closed_with(conn, DISCONNECTED) => Link::DisconnectedThere,
        _ if closed_with(conn, NOT_READY) => {
            Link::Stopped(format!("{name} is still cleaning its history. It connects by itself when that is done."))
        }
        _ => Link::Offline,
    }
}

fn unheard(name: &str) -> Link {
    Link::Stopped(format!(
        "{name} has not heard of this device yet. It connects by itself when another device of the team is online."
    ))
}

/// The other side speaks none of the protocols, which is what an older or newer AgentMind looks like.
pub(crate) fn other_version(e: &ConnectError) -> bool {
    use iroh::endpoint::ConnectingError;
    let (ConnectError::Connection { source, .. }
    | ConnectError::Connecting { source: ConnectingError::ConnectionError { source, .. }, .. }) = e
    else {
        return false;
    };
    // TLS alert 120, no_application_protocol.
    matches!(source, ConnectionError::ConnectionClosed(close) if u64::from(close.error_code) == 0x178)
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
