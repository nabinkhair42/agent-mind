//! The sync itself: when it is worth a call, and what two computers of a team tell each other then.

use crate::contact::{
    ADDRESS, HINT, address, address_at, closed_with, cut, keep_address, possible, receive, send, why_closed,
};
use crate::{
    DISCONNECTED, MAX_ADDRESSES, MAX_HINTS, MAX_SHORT, MESSAGE_WAIT, REFUSED, Res, SYNC, Team, clean_name, log_once,
};
use agentmind::store::{Store, held};
use agentmind::team::Batch;
use iroh::endpoint::{Connection, VarInt};
use iroh::{EndpointAddr, EndpointId, RelayUrl};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::sleep;

/// Between two syncs with a teammate that nothing was heard from. News makes it sooner.
const INTERVAL: Duration = Duration::from_secs(5 * 60);
/// News that comes within this time travels together.
const TOGETHER: Duration = Duration::from_millis(200);
/// Room for a full batch of changes even if every character has to be escaped.
pub(crate) const MAX_BATCH: usize = 8 * 1024 * 1024;
/// Room for every computer a team can have had, each with a name and a few addresses.
pub(crate) const MAX_HELLO: usize = 1024 * 1024;

/// What one computer says about another. Only its id counts. The rest helps until the two have met, because a member
/// could say anything, and the key alone proves who answers.
#[derive(PartialEq, Serialize, Deserialize)]
pub(crate) struct Member {
    pub(crate) id: String,
    pub(crate) name: Option<String>,
    pub(crate) addr: Option<EndpointAddr>,
}

/// What each side says first on a sync connection.
#[derive(PartialEq, Serialize, Deserialize)]
pub(crate) struct Hello {
    /// How far it has read the other side's changes.
    pub(crate) cursor: i64,
    /// Where it is, for when no server can be asked.
    pub(crate) addr: EndpointAddr,
    pub(crate) members: Vec<Member>,
    pub(crate) removed: Vec<String>,
}

/// All that a sync brings to a teammate. While it is the same as last time, another sync brings it nothing.
#[derive(PartialEq)]
pub(crate) struct Told {
    /// This computer's last change.
    last: i64,
    name: String,
    /// Without the cursor, and without what it says about the teammate itself.
    hello: Hello,
}

impl Team {
    /// Syncs with a computer whenever it can be reached and one of the two has something new.
    pub(crate) async fn keep_synced(&self, id: &str) {
        let (mut wake, news, mut last_error) =
            (self.wake.subscribe(), self.touch(id, |t| t.news.clone()), String::new());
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

    pub(crate) async fn sync_with(&self, id: &str) -> Res<()> {
        let (conn, peer) = self.connect(id, SYNC).await?;
        let done = self.exchange(&conn, id).await;
        if done.is_err() && (closed_with(&conn, REFUSED) || closed_with(&conn, DISCONNECTED)) {
            return Err(cut(why_closed(&conn, &peer), &peer.name));
        }
        conn.close(VarInt::from_u32(0), b"");
        done.map_err(|e| format!("sync with {} stopped and will resume: {e}", peer.name).into())
    }

    /// Both sides send what the other is missing at the same time.
    pub(crate) async fn exchange(&self, conn: &Connection, id: &str) -> Res<()> {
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
        let hello: Hello = receive(&mut rx, MAX_HELLO, MESSAGE_WAIT).await?;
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
                    true => {
                        s.conn.query_row("SELECT count(*) FROM change WHERE seq > ?1", [batch.cursor], |r| r.get(0))?
                    }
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
    pub(crate) async fn learn(&self, id: &str, hello: Hello) -> Res<()> {
        let me = self.endpoint().await?.id().to_string();
        let relays = self.relays().await?;
        let addr = possible(hello.addr, &relays, MAX_ADDRESSES);
        // One key can be written in more than one way.
        let other = |id: &String| *id != me && id.parse::<EndpointId>().is_ok_and(|key| key.to_string() == *id);
        let (mut members, mut removed) = (hello.members, hello.removed);
        members.retain(|member| other(&member.id));
        removed.retain(other);
        let id = id.to_string();
        let (dropped, names, grew, found) = self
            .db(move |s| {
                s.cursor(&id)?; // Fails once the computer is removed.
                keep_address(s, &id, &addr);
                let (mut before, size) = (s.peers()?, s.teammates("")?);
                let ids: Vec<String> = members.iter().map(|member| member.id.clone()).collect();
                let dropped = s.update_team(&ids, &removed)?;
                let found = take_hints(s, members, &relays)?;
                let grew = s.teammates("")? > size;
                before.retain(|peer| dropped.contains(&peer.id));
                Ok((dropped, before.into_iter().map(|peer| peer.name), grew, found))
            })
            .await?;
        held(&self.dropped).extend(names);
        self.shut_out(&dropped);
        for id in found {
            self.touch(&id, |t| {
                if !t.link.online() {
                    t.called.notify_one()
                }
            });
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
            let members = s
                .team()?
                .into_iter()
                .map(|p| Ok(Member { name: s.given_name(&p.id)?, addr: addr_of(&p.id), id: p.id }));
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
        let (peer, name) = (id.to_string(), clean_name(&receive::<String>(&mut rx, MAX_SHORT, MESSAGE_WAIT).await?));
        self.db(move |s| Ok(s.name_peer(&peer, &name)?)).await?;
        self.changed.send_replace(()); // The name can be new. The rest may take a while to arrive.
        let mut got = 0;
        loop {
            let (rows, cursor, left): (Vec<_>, i64, u32) = receive(&mut rx, MAX_BATCH, MESSAGE_WAIT).await?;
            got += rows.len() as u64;
            let (peer, batch) = (id.to_string(), Batch { rows, cursor, more: left > 0 });
            let stored = self.db(move |s| Ok(s.apply(&peer, &batch).map_err(|e| e.to_string())?)).await;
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
}

pub(crate) fn last_change(store: &Store) -> Res<i64> {
    Ok(store.conn.query_row("SELECT coalesce(max(seq), 0) FROM change", [], |r| r.get(0))?)
}

/// A hello that is too large would be refused by everyone, and cut this computer off. The hints can go.
pub(crate) fn fitting(mut hello: Hello) -> Res<Hello> {
    if serde_json::to_vec(&hello)?.len() > MAX_HELLO {
        hello.members.iter_mut().for_each(|member| (member.name, member.addr) = (None, None));
    }
    Ok(hello)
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
        if let Some(addr) = addr
            .map(|addr| possible(addr, relays, MAX_HINTS))
            .filter(|addr| addr.id.to_string() == id && !addr.is_empty())
            && store.set_meta(&format!("{HINT}:{id}"), &serde_json::to_string(&addr)?)?
        {
            found.push(id);
        }
    }
    Ok(found)
}
