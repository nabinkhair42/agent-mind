//! Invites, and how a computer joins the team with one.

use crate::contact::{address, closed_with, keep_address, other_version, possible, receive, send};
use crate::key::write_key;
use crate::questions::{Ask, News, question};
use crate::{
    ASK, CONNECT_WAIT, DISCONNECTED, Error, HELLO_WAIT, JOIN, MAX_ADDRESSES, MAX_SHORT, MESSAGE_WAIT, OTHER_VERSION,
    RAN_OUT, REFUSED, REMOVED, Res, TWO_TEAMS, Team, USED, clean_name, random_id,
};
use agentmind::store::held;
use agentmind::team::Peer;
use data_encoding::BASE64URL_NOPAD;
use iroh::endpoint::{ConnectError, Connection, VarInt};
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey, Watcher};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant, SystemTime};
use tokio::time::error::Elapsed;
use tokio::time::{sleep, timeout};

pub(crate) const INVITE_PREFIX: &str = "agentmind-";
/// How long an invite works.
pub const INVITE_LIFE: Duration = Duration::from_secs(10 * 60);
/// For the first contact with a relay, without which an invite works on the same network only. iroh alone looks for one for
/// 3 seconds, and connects after that.
const RELAY_WAIT: Duration = Duration::from_secs(10);
/// For the first words of a computer that wants to join. It sends them at once, and tries again when they are lost.
pub(crate) const KNOCK_WAIT: Duration = Duration::from_secs(3);
/// For reaching the other computer through the relay alone.
const RELAY_FIRST: Duration = Duration::from_secs(3);

/// What a computer that wants to join says.
#[derive(Serialize, Deserialize)]
pub(crate) struct Knock {
    pub(crate) secret: String,
    pub(crate) name: String,
    pub(crate) addr: EndpointAddr,
    /// How many computers would come along from another team. The computer that made the invite lets in none of them.
    pub(crate) team: usize,
}

/// One team cannot become part of another one, because nobody could take that back.
fn way_out(why: &str) -> Error {
    Error::Whole(format!(
        "{why} To join the other team, first remove the devices in this list that are not in it. Compare with the team list on \
         the other device. If one is in both, turn it on, open AgentMind there and wait up to ten minutes. If it still shows as \
         offline here, or no longer exists, remove it here too. At worst it then needs a new invite."
    ))
}

fn two_teams() -> Error {
    way_out("Both devices already have a team, and two teams cannot be connected.")
}

/// Why the computer that made an invite let nobody in, if it said so.
fn turned_away(conn: &Connection, they: &str) -> Option<Error> {
    Some(match () {
        _ if closed_with(conn, TWO_TEAMS) => two_teams(),
        _ if closed_with(conn, USED) => "This invite was already used. Each invite lets in one device. Make a new one on the other device.".into(),
        _ if closed_with(conn, DISCONNECTED) => format!("{they} is not connected to this one. Press Reconnect there.").into(),
        _ if closed_with(conn, RAN_OUT) => "This invite ran out after 10 minutes. Make a new one on the other device.".into(),
        _ if closed_with(conn, REFUSED) => "This invite no longer works. It was cancelled, or AgentMind was closed there. Make a new one on the other device.".into(),
        _ => return None,
    })
}

/// Asks to be let in. The answer is the name of the other computer, and whether it knew this one.
async fn say(conn: &Connection, knock: &Knock) -> Res<(String, bool)> {
    let (mut tx, mut rx) = conn.open_bi().await?;
    send(&mut tx, knock).await?;
    receive(&mut rx, MAX_SHORT, MESSAGE_WAIT).await
}

/// What became of an invite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Invited {
    Waiting,
    Used,
    /// Still valid, but a computer that is in the team already came with it. After `cancel`, it is ended too.
    Member,
    /// Its time ran out, or a computer was removed.
    Ended,
}

pub(crate) struct Made {
    pub(crate) at: SystemTime,
    /// A clock that nobody sets, but it can stand still while the computer sleeps.
    pub(crate) begun: Instant,
    /// How many computers had been removed by then. A removed one may have seen the invite.
    pub(crate) removed: usize,
    pub(crate) used: bool,
    /// A computer that was in the team already came with it.
    pub(crate) member: bool,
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

impl Team {
    /// A secret that lets one computer join within ten minutes, while `run` is running here.
    pub async fn invite(&self) -> Res<String> {
        let mut endpoint = self.endpoint().await?;
        // Two that removed each other shut out each other's key for good, and stay with that. So both come with a new one:
        // this computer now, and the other one when it uses the invite.
        let one_at_a_time = self.admitting.lock().await;
        if self.db(|s| Ok(s.needs_new_key()?)).await? {
            self.renew_key().await?;
            endpoint = self.endpoint().await?;
        }
        drop(one_at_a_time);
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
            return Err("This device is not connected to a network. Connect it and try again.".into());
        }
        let secret = random_id();
        let removed = self.db(|s| Ok(s.removed()?.len())).await?;
        let invite = write_invite(&addr, &secret)?;
        held(&self.invites)
            .insert(secret, Made { at: SystemTime::now(), begun: Instant::now(), removed, used: false, member: false });
        Ok(invite)
    }

    /// What became of an invite made here. A removal ends every invite, because the removed computer may have seen it.
    pub async fn invited(&self, invite: &str) -> Res<Invited> {
        let (_, secret) = read_invite(invite)?;
        let removed = self.db(|s| Ok(s.removed()?.len())).await?;
        Ok(match held(&self.invites).get(&secret).map(|made| (made.check(removed), made.member)) {
            Some((Ok(()), false)) => Invited::Waiting,
            Some((Ok(()), true)) => Invited::Member,
            Some((Err(USED), _)) => Invited::Used,
            _ => Invited::Ended,
        })
    }

    /// Ends an invite made here, and tells what became of it: a computer can have joined with it a moment ago.
    pub async fn cancel(&self, invite: &str) -> Res<Invited> {
        let (_, secret) = read_invite(invite)?;
        let mut invites = held(&self.invites);
        Ok(match invites.get(&secret) {
            Some(made) if made.used => Invited::Used,
            made => {
                let member = made.is_some_and(|made| made.member);
                invites.remove(&secret);
                if member { Invited::Member } else { Invited::Ended }
            }
        })
    }

    /// Joins the computer that made the invite, and with it its team. Returns its name.
    /// `invite` is what a person pasted, so other words can stand around it. The same computer can try again with it, and
    /// two that already are in one team but lost each other find each other again.
    pub async fn join(&self, invite: &str) -> Res<String> {
        self.join_as(invite, false).await
    }

    /// `nearby` is for a person who never saw an invite.
    pub(crate) async fn join_as(&self, invite: &str, nearby: bool) -> Res<String> {
        let they = if nearby { "The other device" } else { "The device that made this invite" };
        let (addr, secret) = read_invite(invite)?;
        let id = addr.id.to_string();
        self.did_not_remove(&addr, they, nearby).await?;
        // Just after a person disconnected it, the old connection can still look alive.
        let together = self.touch(&id, |t| t.link.online()) && !self.is_disconnected(&id).await?;
        let met = self.peer(&id).await?.is_some_and(|peer| !peer.synced_at.is_empty());
        let mut renewed = false;
        let mut was_alone = false;
        for tries_left in (0..3).rev() {
            let endpoint = self.endpoint().await?;
            if addr.id == endpoint.id() {
                return Err("This invite was made on this device. Paste it on the other one.".into());
            }
            let conn = match reach(&endpoint, &addr, JOIN).await {
                Ok(Ok(conn)) => conn,
                Ok(Err(e)) if other_version(&e) => return Err(format!("{they} {OTHER_VERSION}").into()),
                _ => return Err(format!("{they} did not answer. Check that AgentMind is open there and that both devices are online, then try again.").into()),
            };
            // Until the answer is stored nobody joins this computer, or it could bring two teams together.
            let one_at_a_time = self.admitting.lock().await;
            let inviter = id.clone();
            let team = self.db(move |s| Ok(s.other_team(&inviter)?)).await?;
            // Somebody joined between two tries, and the inviter perhaps let this one in while it was alone.
            if was_alone && team > 0 && self.peer(&id).await?.is_none() {
                return Err(two_teams());
            }
            let knock = Knock { secret: secret.clone(), name: self.name().await?, addr: address(&endpoint), team };
            let (name, known) = match timeout(HELLO_WAIT, say(&conn, &knock)).await {
                Ok(Ok((name, known))) => (clean_name(&name), known),
                // This computer was removed once, and its old key stays shut out for good.
                _ if closed_with(&conn, REMOVED) && !renewed => {
                    self.come_back(&id, they).await?;
                    renewed = true;
                    continue;
                }
                // It knew this computer once, and perhaps lost its graph. A teammate of both then names this one in a moment.
                _ if closed_with(&conn, TWO_TEAMS) && met && tries_left > 0 => {
                    drop(one_at_a_time);
                    sleep(Duration::from_secs(2)).await;
                    continue;
                }
                _ if let Some(why) = turned_away(&conn, they) => return Err(why),
                // The invite lets in the same computer again, so nothing can go wrong twice.
                _ if tries_left > 0 => {
                    drop(one_at_a_time);
                    was_alone |= team == 0;
                    // Perhaps many ask at the same moment, or the two ask each other. Then one of them has to be first.
                    sleep(Duration::from_secs(if endpoint.id() < addr.id { 1 } else { 2 })).await;
                    continue;
                }
                _ if nearby => return Err("The connection dropped while joining. Press Connect again.".into()),
                _ => return Err("The connection dropped while joining. Try again with the same invite.".into()),
            };
            let inviter = id.clone();
            self.add_peer(id, name.clone(), addr).await?;
            // It stored this one before it answered, so whatever it refuses from now on is a real removal.
            self.db(move |s| Ok(s.note_refusal(&inviter, false)?)).await?;
            conn.close(VarInt::from_u32(0), b"");
            // Two that lost each other, because both moved while they were closed, find each other again this way.
            return match together && known {
                true if nearby => Err(Error::Whole("Both devices are already in one team.".into())),
                true => {
                    Err(format!("{name} is already in your team. The invite can still be used for another device.")
                        .into())
                }
                false => Ok(name),
            };
        }
        Err("This invite does not work on this device. Ask for a new one.".into())
    }

    /// Refuses the invite of a computer that was removed here, and finds out whether it removed this one too.
    async fn did_not_remove(&self, addr: &EndpointAddr, they: &str, nearby: bool) -> Res<()> {
        let id = addr.id.to_string();
        let inviter = id.clone();
        let look =
            self.db(move |s| Ok((s.removed()?.contains(&inviter), s.teammates("")? == 0 && !s.refused_by(&inviter)?)));
        let (removed, unsure) = look.await?;
        if !removed {
            return Ok(());
        }
        // If it removed this one too, the invite that is made here next has to name a new key. That one learns where this
        // computer is, so it is asked only when the answer matters.
        if unsure && self.is_refused_at(addr).await.unwrap_or(false) {
            self.db(move |s| Ok(s.note_refusal(&id, true)?)).await?;
        }
        let or = if nearby { ", or press Connect on the other one" } else { "" };
        Err(format!("{they} was removed from the team. Make the invite on this device instead{or}.").into())
    }

    /// Takes a new key, because `inviter` once removed this computer. With it, the present team would not know this one any
    /// more, so it fails when there is one.
    async fn come_back(&self, inviter: &str, they: &str) -> Res<()> {
        let inviter = inviter.to_string();
        let team = self.db(move |s| {
            if s.cursor(&inviter).is_ok() {
                s.note_refusal(&inviter, true)?;
            }
            Ok(s.other_team(&inviter)?)
        });
        if team.await? > 0 {
            return Err(way_out(&format!(
                "{they} once removed this one, so this one needs a new key. To keep its present team, remove this \
                 device on another one of that team, wait until every device of that team has been online, join again \
                 with an invite from there, and then try this again."
            )));
        }
        self.renew_key().await
    }

    /// Asks a computer that this one removed whether it removed this one too.
    async fn is_refused_at(&self, addr: &EndpointAddr) -> Res<bool> {
        let conn = reach(&self.endpoint().await?, addr, ASK).await??;
        let peer = Peer { id: addr.id.to_string(), name: String::new(), synced_at: String::new() };
        // The answer itself is not used.
        let _ = timeout(HELLO_WAIT, question::<News>(&conn, &peer, &Ask::Live { about: Vec::new() })).await;
        let refused = closed_with(&conn, REFUSED);
        conn.close(VarInt::from_u32(0), b"");
        Ok(refused)
    }

    async fn renew_key(&self) -> Res<()> {
        if let Some((endpoint, mut file)) = self.net.lock().await.take() {
            endpoint.close().await;
            self.db(|s| Ok(s.note_new_key()?)).await?;
            write_key(&mut file, &SecretKey::generate())?;
            held(&self.invites).clear(); // They name the old key.
        }
        Ok(())
    }

    /// Lets a computer join that has an invite. The error is the reason to close with.
    pub(crate) async fn admit(&self, conn: &Connection) -> Result<(), VarInt> {
        // Old ones are kept for a day, only to say why they do not work.
        held(&self.invites).retain(|_, made| made.age() < 24 * 6 * INVITE_LIFE);
        if held(&self.invites).is_empty() {
            return Err(REFUSED);
        }
        let id = conn.remote_id().to_string();
        // That says nothing about the invite, so the computer can try again.
        let unclear = VarInt::from_u32(0);
        let join = async {
            let knock = async {
                let (tx, mut rx) = conn.accept_bi().await?;
                Ok::<(_, Knock), Error>((tx, receive(&mut rx, MAX_SHORT, MESSAGE_WAIT).await?))
            };
            let (mut tx, knock) = timeout(KNOCK_WAIT, knock).await??;
            // One computer at a time is counted and let in, and none while this one is joining another.
            let Ok(one_at_a_time) = timeout(KNOCK_WAIT, self.admitting.lock()).await else { return Ok(Err(unclear)) };
            // Another process can remove a computer too, and that one may have seen the invite.
            let (removed, team) = self.db(|s| Ok((s.removed()?, s.team()?))).await?;
            // A member that comes again may not have heard that it was let in. That takes no invite.
            let known = self.peer(&id).await?.is_some() && !self.is_former(&id).await?;
            if known {
                // It did not hear that it was let in, and has found another team since.
                if knock.team > 0 && !team.is_empty() && !team.iter().any(|peer| peer.id == id) {
                    self.tell();
                    return Ok(Err(TWO_TEAMS));
                }
                // The person here broke the connection, so it needs an invite like everybody else.
                let apart = self.is_disconnected(&id).await?;
                match held(&self.invites).get_mut(&knock.secret).filter(|made| made.check(removed.len()).is_ok()) {
                    Some(made) => made.member = true,
                    None if apart => return Ok(Err(DISCONNECTED)),
                    None => {}
                }
            } else {
                let mut invites = held(&self.invites);
                let Some(made) = invites.get_mut(&knock.secret) else { return Ok(Err(REFUSED)) };
                if let Err(why) = made.check(removed.len()) {
                    return Ok(Err(why));
                }
                // The computer tries again with a new key and the same invite.
                if removed.contains(&id) {
                    return Ok(Err(REMOVED));
                }
                // Only now, or somebody without an invite could find out that this computer has a team.
                if knock.team > 0 && !team.is_empty() {
                    self.tell(); // A teammate can know better whether it is one of them.
                    return Ok(Err(TWO_TEAMS));
                }
                made.used = true;
            }
            self.add_peer(id, clean_name(&knock.name), knock.addr).await?;
            drop(one_at_a_time);
            send(&mut tx, &(self.name().await?, known)).await?;
            Ok::<_, Error>(Ok(()))
        };
        // Too slow, or cut off.
        timeout(HELLO_WAIT, join).await.map_err(|_| unclear)?.map_err(|_| unclear)?
    }

    pub(crate) async fn add_peer(&self, id: String, name: String, addr: EndpointAddr) -> Res<()> {
        let addr = possible(addr, &self.relays().await?, MAX_ADDRESSES);
        let former = self.db(move |s| {
            s.admit(&id)?;
            keep_address(s, &id, &addr);
            s.name_peer(&id, &name)?;
            Ok(s.former()?)
        });
        self.hang_up(&former.await?, REFUSED);
        self.wake.send_replace(());
        self.changed.send_replace(());
        Ok(())
    }
}

/// A computer answers only where the first word reached it, until the two are connected. When it cannot send there, as
/// behind some firewalls, whatever comes through the relay is lost too. So the relay is tried alone first.
async fn reach(
    endpoint: &Endpoint,
    addr: &EndpointAddr,
    protocol: &[u8],
) -> Result<Result<Connection, ConnectError>, Elapsed> {
    let relays = EndpointAddr::from_parts(addr.id, addr.addrs.iter().filter(|addr| addr.is_relay()).cloned());
    if !relays.is_empty()
        && let Ok(Ok(conn)) = timeout(RELAY_FIRST, endpoint.connect(relays, protocol)).await
    {
        return Ok(Ok(conn));
    }
    timeout(CONNECT_WAIT, endpoint.connect(addr.clone(), protocol)).await
}

pub(crate) fn write_invite(addr: &EndpointAddr, secret: &str) -> Res<String> {
    let invite = serde_json::to_vec(&(addr, secret, checksum(addr, secret)?))?;
    Ok(format!("{INVITE_PREFIX}{}", BASE64URL_NOPAD.encode(&invite)))
}

/// A sentence for the user when an invite does not work from everywhere.
pub fn only_nearby(invite: &str) -> Option<&'static str> {
    let (addr, _) = read_invite(invite).ok()?;
    let limit = "Without internet, this invite only works on this network.";
    addr.relay_urls().next().is_none().then_some(limit)
}

/// Finds an invite in pasted text. Mail and chat programs break it into lines, and put words and marks around it.
pub(crate) fn read_invite(text: &str) -> Res<(EndpointAddr, String)> {
    if !text.contains(INVITE_PREFIX) {
        return Err(format!(
            "There is no invite in this text. An invite starts with {INVITE_PREFIX} and is one long word."
        )
        .into());
    }
    let read = |(at, _): (usize, &str)| {
        let code =
            text[at + INVITE_PREFIX.len()..].chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        let mut code: String = code.take(MAX_SHORT).collect();
        // Words that follow become a tail behind the invite, which reading one value leaves out.
        while !code.len().is_multiple_of(4) {
            code.push('A');
        }
        let bytes = BASE64URL_NOPAD.decode(code.as_bytes()).ok()?;
        let (addr, secret, sum) =
            serde_json::Deserializer::from_slice(&bytes).into_iter::<(EndpointAddr, String, u32)>().next()?.ok()?;
        (checksum(&addr, &secret).ok()? == sum).then_some((addr, secret))
    };
    let found = text.match_indices(INVITE_PREFIX).take(10).find_map(read);
    found.ok_or("This invite is not complete, or it comes from another version of AgentMind. Copy the whole invite, and check that both devices have the newest version.".into())
}

/// Finds a wrong character. It protects against nothing else.
fn checksum(addr: &EndpointAddr, secret: &str) -> Res<u32> {
    let bytes = serde_json::to_vec(&(addr, secret))?;
    Ok(bytes.iter().fold(7, |sum: u32, byte| sum.wrapping_mul(31).wrapping_add(u32::from(*byte))))
}
