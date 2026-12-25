//! One attempt to connect: what the two computers say to each other, from the call to the invite.

use super::code::{Half, new_code};
use super::{BUSY, NEARBY, NOT_JOINED, Shown, Step, TOO_LONG, Times, WRONG, Why};
use crate::contact::{address, closed_with, other_version, possible, receive, send};
use crate::hello;
use crate::invites::Whole;
use crate::{CONNECT_WAIT, Error, HELLO_WAIT, Invited, MAX_ADDRESSES, MAX_SHORT, MESSAGE_WAIT, Team};
use agentmind::store::held;
use agentmind::team::MAX_COMPUTERS;
use iroh::endpoint::{Connection, ConnectionError, Incoming, RecvStream, SendStream, VarInt};
use iroh::{Endpoint, EndpointAddr};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::error::Elapsed;
use tokio::time::{sleep, timeout};

/// A connection to another computer that looks. It ends with this.
pub(super) struct Line {
    pub(super) conn: Connection,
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
pub(super) async fn greet(incoming: Incoming) -> Option<(Line, usize)> {
    let greeting = async {
        let conn = incoming.await?;
        let (tx, mut rx) = conn.accept_bi().await?;
        let size = receive(&mut rx, MAX_SHORT, HELLO_WAIT).await?;
        Ok::<_, Error>((Line { conn, tx, rx }, size))
    };
    timeout(HELLO_WAIT, greeting).await.ok()?.ok()
}

/// One attempt to connect with one computer.
pub(super) struct Talk {
    pub(super) team: Arc<Team>,
    pub(super) endpoint: Endpoint,
    pub(super) shown: Arc<Shown>,
    pub(super) times: Times,
    /// The codes that the person typed.
    pub(super) typed: mpsc::UnboundedReceiver<String>,
}

impl Talk {
    pub(super) async fn call(mut self, to: EndpointAddr) -> Step {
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

    pub(super) async fn answer(self, mut line: Line, there: usize) -> Step {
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

fn not_joined(e: Error) -> Why {
    Why::NotJoined(if e.is::<Whole>() { e.to_string() } else { format!("The computers did not connect. {e}") })
}

/// The size of a team that can be true. A larger one could be a message to the person.
fn real(size: usize) -> Result<usize, Why> {
    if (1..=MAX_COMPUTERS as usize).contains(&size) { Ok(size) } else { Err(Why::Stopped) }
}
