//! The one connection to a computer that stays open after a question, for the next one. Whoever asks has it alone, so a slow
//! answer or a large file holds up nothing else: a question at the same time opens its own, as the first one did.

use crate::contact::{cut, receive, send, why_closed};
use crate::questions::{Ask, clean};
use crate::{ASK, Error, Link, MESSAGE_WAIT, Res, Team};
use agentmind::store::held;
use agentmind::team::Peer;
use iroh::endpoint::{Connection, RecvStream, VarInt};
use serde::de::DeserializeOwned;
use std::time::{Duration, Instant};
use tokio::time::timeout;

/// How long it waits for the next question.
const KEPT: Duration = Duration::from_secs(60);
/// Until a computer that is there has said that a question arrived, beside the time that the way takes. After a sleep or in
/// another network it says nothing.
const ARRIVES: Duration = Duration::from_millis(500);

/// A question that left, and where its answer comes. Dropping it hangs up.
pub(crate) struct Asked {
    pub conn: Connection,
    pub peer: Peer,
    /// The error is one of the connection.
    answer: Res<RecvStream>,
}

impl Asked {
    /// The next message of the answer. Outside is what is wrong with the connection, inside what the other computer says.
    pub async fn hear<T: DeserializeOwned>(&mut self, most: usize, wait: Duration) -> Res<Result<T, String>> {
        let heard = match &mut self.answer {
            Ok(rx) => receive(rx, most, wait).await,
            Err(_) => Err("it did not leave".into()),
        };
        heard.map_err(|_| self.lost())
    }

    /// The bytes after that message.
    pub fn bytes(&mut self) -> Res<&mut RecvStream> {
        self.answer.as_mut().map_err(|_| "it did not leave".into())
    }

    /// Why no answer comes.
    pub fn lost(&self) -> Error {
        cut(why_closed(&self.conn, &self.peer), &self.peer.name)
    }
}

impl Team {
    /// Puts a question on the kept connection, or else on a new one. An error says that the computer was not reached.
    pub(crate) async fn put(&self, computer: &str, ask: &Ask) -> Res<Asked> {
        // Asked twice, a session would answer twice, and that costs credit.
        let once = matches!(ask, Ask::Question { .. });
        let kept = (!once).then(|| held(&self.kept).remove(computer)).flatten().map(|(conn, _)| conn);
        let mut silent = None;
        if let Some(conn) = kept.filter(|conn| conn.close_reason().is_none()) {
            let peer = self.may_call(computer).await?;
            let way = conn.paths().iter().find(|path| path.is_selected()).map(|path| path.rtt()).unwrap_or_default();
            if let Ok(Ok(rx)) = timeout(ARRIVES + way * 3, arrive(&conn, ask)).await {
                return Ok(Asked { conn, peer, answer: Ok(rx) });
            }
            conn.close(VarInt::from_u32(0), b"");
            silent = Some(peer);
        }
        let (conn, peer) = self.connect(computer, ASK).await.map_err(|e| match (e, silent) {
            // The first try can lie there, and be read when that computer wakes up.
            (Error::Cut { link: Link::Offline, .. }, Some(peer)) => dropped(&peer),
            (e, _) => e,
        })?;
        let answer = leave(&conn, ask).await;
        Ok(Asked { conn, peer, answer })
    }

    /// Keeps a connection whose answer was read to its end.
    pub(crate) fn keep(&self, Asked { conn, peer, .. }: Asked) {
        let mut kept = held(&self.kept);
        if kept.get(&peer.id).is_some_and(|(other, _)| other.close_reason().is_none()) {
            return conn.close(VarInt::from_u32(0), b"");
        }
        kept.insert(peer.id, (conn, Instant::now()));
    }

    /// Closes those that nobody used for a while.
    pub(crate) fn let_go(&self) {
        held(&self.kept).retain(|_, (conn, since)| {
            let stays = since.elapsed() < KEPT && conn.close_reason().is_none();
            if !stays {
                conn.close(VarInt::from_u32(0), b"");
            }
            stays
        });
    }
}

pub(crate) fn dropped(peer: &Peer) -> Error {
    Error::Unsure(format!("The connection to {} dropped before it answered.", peer.name))
}

pub(crate) async fn leave(conn: &Connection, ask: &Ask) -> Res<RecvStream> {
    let (mut tx, rx) = timeout(MESSAGE_WAIT, conn.open_bi()).await??;
    send(&mut tx, &clean(ask)?).await?;
    Ok(rx)
}

/// Returns once the other computer has the question.
async fn arrive(conn: &Connection, ask: &Ask) -> Res<RecvStream> {
    let (mut tx, rx) = conn.open_bi().await?;
    send(&mut tx, &clean(ask)?).await?;
    let _ = tx.finish(); // When it fails, the next line says why.
    tx.stopped().await.map_err(|_| "the connection ended")?;
    Ok(rx)
}
