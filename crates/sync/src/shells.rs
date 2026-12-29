//! A terminal on another computer of the same person. The shell runs there, and what it prints waits there until this one
//! has it. So nothing is lost when the connection breaks, and a program that prints without end has to wait.

use crate::contact::{cut, receive, send, why_closed};
use crate::files::{read, write};
use crate::questions::{ANY_TIME, Ask, check, clean, said};
use crate::{ASK, Error, MESSAGE_WAIT, Res, Team, random_id};
use agentmind::store::held;
use agentmind::team::Peer;
use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::{Notify, watch};
use tokio::time::{sleep, timeout};

/// Of what a shell printed, the most that waits for the other computer. After that the shell stands still.
pub(crate) const WAITS: usize = 256 * 1024;
const PIECE: usize = 32 * 1024;
/// So much came before the other side hears that it can forget it.
const TOLD: u64 = 64 * 1024;
const MAX_WORD: usize = 4 * 1024;
/// The most shells that one computer has here at once.
pub(crate) const MOST: usize = 6;
/// So long a shell goes on without the computer that shows it.
pub(crate) const AWAY: Duration = Duration::from_secs(10 * 60);
const AGAIN: Duration = Duration::from_secs(10);

const TOO_MANY: &str = "too many terminals of this device are open there. Close one first";
const ENDED: &str = "this terminal has ended there";
const NOT_MINE: &str = "it does not call this device “My device”";

/// Columns, lines, and the width and height of a letter.
pub type Grid = [u16; 4];

/// A shell that runs here. The app starts it.
pub trait Program: Send + Sync + 'static {
    fn write(&self, bytes: Vec<u8>);
    fn resize(&self, grid: Grid);
    fn end(&self);
}

/// What a shell printed and the other computer does not have yet. It is never stored, cleaned or logged.
pub struct Printed {
    waits: Mutex<Waits>,
    room: Condvar,
    news: watch::Sender<()>,
}

#[derive(Default)]
struct Waits {
    bytes: VecDeque<u8>,
    /// How much was printed before these.
    before: u64,
    over: bool,
    dropped: bool,
}

impl Default for Printed {
    fn default() -> Self {
        Self { waits: Mutex::default(), room: Condvar::new(), news: watch::Sender::new(()) }
    }
}

impl Printed {
    /// Returns once there is room for more, so call it on the thread that reads the shell.
    pub fn add(&self, bytes: &[u8]) {
        let waits = held(&self.waits);
        let full = |waits: &mut Waits| waits.bytes.len() >= WAITS && !waits.dropped;
        let mut waits = self.room.wait_while(waits, full).unwrap_or_else(|e| e.into_inner());
        if !waits.dropped {
            waits.bytes.extend(bytes);
            self.news.send_replace(());
        }
    }

    /// The shell has ended.
    pub fn over(&self) {
        held(&self.waits).over = true;
        self.news.send_replace(());
    }

    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        held(&self.waits).bytes.len()
    }

    #[cfg(test)]
    pub(crate) fn is_dropped(&self) -> bool {
        held(&self.waits).dropped
    }

    fn drop_all(&self) {
        *held(&self.waits) = Waits { dropped: true, ..Waits::default() };
        self.room.notify_all();
    }

    /// The other computer has all up to here. False when it cannot be so.
    fn arrived(&self, at: u64) -> bool {
        let mut waits = held(&self.waits);
        let Some(more) = at.checked_sub(waits.before).filter(|more| *more <= waits.bytes.len() as u64) else {
            return false;
        };
        waits.bytes.drain(..more as usize);
        waits.before = at;
        self.room.notify_all();
        true
    }

    /// The next piece, and whether the shell ends with it.
    fn after(&self, at: u64) -> (Vec<u8>, bool) {
        let waits = held(&self.waits);
        let (from, end) = (at.saturating_sub(waits.before) as usize, waits.bytes.len());
        let piece: Vec<u8> = waits.bytes.range(from.min(end)..end.min(from + PIECE)).copied().collect();
        // One that was taken away did not end by itself. The other computer asks again then, and hears why.
        let last = waits.over && !waits.dropped && from + piece.len() >= end;
        (piece, last)
    }
}

#[derive(Default)]
pub(crate) struct Shells {
    pub all: Mutex<Vec<Open>>,
    /// Held while one is opened, so that a second try does not start another one.
    opening: tokio::sync::Mutex<()>,
}

pub(crate) struct Open {
    computer: String,
    shell: Arc<Shell>,
    /// Where it is shown. None while that computer is away.
    pub conn: Option<Connection>,
    pub since: Instant,
}

struct Shell {
    id: String,
    printed: Arc<Printed>,
    program: Box<dyn Program>,
    /// How much of what was typed it has. After a break the rest comes again.
    typed: Mutex<u64>,
}

/// Comes with `Ask::Shell`.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Wanted {
    pub id: String,
    pub session: String,
    /// See `Start::mark` in `crates/engine/src/shell.rs`.
    pub mark: String,
    pub grid: Grid,
    /// How much of its output is there already. None when it was never open.
    pub has: Option<u64>,
}

impl Wanted {
    pub fn fits(&self) -> bool {
        let word = |word: &str| (1..=100).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_alphanumeric());
        word(&self.id) && word(&self.mark) && self.session.len() <= MAX_WORD
    }
}

/// To the computer with the shell. The bytes of `Typed` follow it.
#[derive(Serialize, Deserialize)]
enum ToShell {
    Typed { at: u64, len: usize },
    Grid(Grid),
    Has(u64),
    End,
}

/// From it. So many bytes of output follow.
#[derive(Serialize, Deserialize)]
struct FromShell {
    typed: u64,
    len: usize,
    last: bool,
}

impl Team {
    /// Until the connection ends, or the shell.
    pub(crate) async fn serve_shell(
        &self,
        conn: &Connection,
        (tx, rx): (&mut SendStream, &mut RecvStream),
        peer: Peer,
        wanted: Wanted,
    ) -> Res<()> {
        let has = wanted.has.unwrap_or(0);
        let shell = match self.shell_for(conn, &peer, wanted).await? {
            Ok(shell) => shell,
            Err(why) => return send(tx, &clean(&Err::<(String, u64), _>(why))?).await,
        };
        let typed = *held(&shell.typed);
        send(tx, &Ok::<_, String>((std::env::consts::OS, typed))).await?;
        let over = tokio::select! {
            told = tell(&shell, tx, has) => told.is_ok(),
            heard = hear(&shell, rx) => heard.is_ok(),
            _ = conn.closed() => false,
        };
        // The last words are still on their way, so the other computer hangs up.
        let shown = |open: &Open| open.conn.as_ref().is_some_and(|other| other.stable_id() == conn.stable_id());
        if let Some(open) = held(&self.shells.all).iter_mut().find(|open| shown(open)) {
            (open.conn, open.since) = (None, Instant::now());
        }
        if over {
            self.end_shells(|open| Arc::ptr_eq(&open.shell, &shell));
        }
        Ok(())
    }

    async fn shell_for(&self, conn: &Connection, peer: &Peer, wanted: Wanted) -> Res<Result<Arc<Shell>, String>> {
        let _one = self.shells.opening.lock().await;
        if !self.shows_shells(peer).await? {
            return Ok(Err(NOT_MINE.into()));
        }
        let (id, grid, has) = (wanted.id.clone(), wanted.grid, wanted.has);
        let known = {
            let mut all = held(&self.shells.all);
            all.iter_mut().find(|open| open.computer == peer.id && open.shell.id == id).map(|open| {
                if let Some(before) = open.conn.replace(conn.clone()) {
                    before.close(VarInt::from_u32(0), b"");
                }
                open.shell.clone()
            })
        };
        if let Some(shell) = known {
            shell.program.resize(grid);
            return Ok(if shell.printed.arrived(has.unwrap_or(0)) { Ok(shell) } else { Err(ENDED.into()) });
        }
        if has.is_some() {
            return Ok(Err(ENDED.into()));
        }
        let away = {
            let all = held(&self.shells.all);
            let theirs = || all.iter().filter(|open| open.computer == peer.id);
            match theirs().filter(|open| open.conn.is_none()).min_by_key(|open| open.since) {
                _ if theirs().count() < MOST => None,
                Some(open) => Some(open.shell.clone()),
                None => return Ok(Err(TOO_MANY.into())),
            }
        };
        if let Some(away) = away {
            self.end_shells(|open| Arc::ptr_eq(&open.shell, &away));
        }
        let printed = Arc::<Printed>::default();
        let (handler, out) = (self.handler.clone(), printed.clone());
        let started =
            tokio::task::spawn_blocking(move || handler.shell(&wanted.session, &wanted.mark, wanted.grid, out));
        let program = match started.await? {
            Ok(program) => program,
            Err(why) => return Ok(Err(why)),
        };
        let shell = Arc::new(Shell { id, printed, program, typed: Mutex::default() });
        held(&self.shells.all).push(Open {
            computer: peer.id.clone(),
            shell: shell.clone(),
            conn: Some(conn.clone()),
            since: Instant::now(),
        });
        // The person can have taken it back while the shell started.
        if !self.shows_shells(peer).await? {
            self.end_shells(|open| Arc::ptr_eq(&open.shell, &shell));
            return Ok(Err(NOT_MINE.into()));
        }
        Ok(Ok(shell))
    }

    async fn shows_shells(&self, peer: &Peer) -> Res<bool> {
        if *self.closed.borrow() || self.peer(&peer.id).await?.is_none() || self.is_disconnected(&peer.id).await? {
            return Ok(false);
        }
        let (handler, peer) = (self.handler.clone(), peer.clone());
        Ok(tokio::task::spawn_blocking(move || handler.trusts(&peer)).await?)
    }

    fn end_shells(&self, which: impl Fn(&Open) -> bool) {
        let gone: Vec<_> = held(&self.shells.all).extract_if(.., |open| which(open)).collect();
        for Open { shell, conn, .. } in gone {
            shell.printed.drop_all();
            shell.program.end();
            conn.inspect(|conn| conn.close(VarInt::from_u32(0), b""));
        }
    }

    /// At once, whatever runs in them.
    pub(crate) fn end_shells_of(&self, computers: &[String]) {
        self.end_shells(|open| computers.contains(&open.computer));
    }

    pub(crate) fn end_all_shells(&self) {
        self.end_shells(|_| true);
    }

    pub(crate) fn end_left_shells(&self) {
        self.end_shells(|open| open.conn.is_none() && open.since.elapsed() > AWAY);
    }

    /// Shows a shell of another computer until it ends or `Typed::End` comes. It comes back after a break by itself.
    pub async fn show_shell(
        &self,
        computer: &str,
        session: &str,
        mark: &str,
        grid: Grid,
        mut typed: UnboundedReceiver<Typed>,
        mut tell: impl FnMut(Shown) + Send,
    ) {
        let id = random_id();
        let wanted = Wanted { id, session: session.into(), mark: mark.into(), grid, has: None };
        let mine = Mutex::new(Mine { wanted, left: VecDeque::new(), from: 0 });
        loop {
            let why = match self.attach(computer, &mine, &mut typed, &mut tell).await {
                Ok(Ok(())) => return tell(Shown::Ended),
                Ok(Err(why)) => return tell(Shown::Refused(why)),
                Err(e) => e,
            };
            tell(Shown::Away(why.to_string()));
            let mut changes = self.changes();
            let back = async {
                sleep(Duration::from_secs(1)).await;
                let online = async {
                    while !self.touch(computer, |touch| touch.link.online()) && changes.changed().await.is_ok() {}
                };
                let _ = timeout(AGAIN, online).await;
            };
            tokio::pin!(back);
            loop {
                tokio::select! {
                    _ = &mut back => break,
                    next = typed.recv() => match next {
                        None | Some(Typed::End) => return,
                        Some(Typed::Grid(grid)) => held(&mine).wanted.grid = grid,
                        // The window takes no more once it knows. This came just before.
                        Some(Typed::Bytes(bytes)) => held(&mine).left.extend(bytes),
                    }
                }
            }
        }
    }

    /// The outer error is one of the connection.
    async fn attach(
        &self,
        computer: &str,
        mine: &Mutex<Mine>,
        typed: &mut UnboundedReceiver<Typed>,
        tell: &mut (impl FnMut(Shown) + Send),
    ) -> Res<Result<(), String>> {
        let wanted = held(mine).wanted.clone();
        if wanted.has.is_none() {
            let system = self.live(computer).await?.system;
            let name = || async { self.peer(computer).await.ok().flatten().map_or("It".into(), |peer| peer.name) };
            match system.as_deref() {
                None => {
                    let name = name().await;
                    return Ok(Err(format!(
                        "{name} has an older AgentMind that opens no terminal for this device. Update it there."
                    )));
                }
                Some("") => return Ok(Err(not_mine(&name().await))),
                Some(_) => {}
            }
        }
        let ask = Ask::Shell(wanted);
        check(&ask)?;
        let (conn, peer) = self.connect(computer, ASK).await?;
        let shown = show(&conn, &peer, &ask, mine, typed, tell).await;
        let why = why_closed(&conn, &peer);
        conn.close(VarInt::from_u32(0), b"");
        shown.map_err(|_| cut(why, &peer.name))
    }
}

pub enum Typed {
    Bytes(Vec<u8>),
    Grid(Grid),
    End,
}

pub enum Shown<'a> {
    /// The shell is there, on a computer with this system, as `std::env::consts::OS` names it.
    Here(&'a str),
    Printed(&'a [u8]),
    /// The connection broke or there was none, and why. It goes on by itself.
    Away(String),
    Ended,
    Refused(String),
}

/// What this computer knows of a shell on another one.
struct Mine {
    wanted: Wanted,
    /// What was typed and may not have arrived, and how much came before it.
    left: VecDeque<u8>,
    from: u64,
}

impl Mine {
    fn arrived(&mut self, at: u64) {
        let more = (at.saturating_sub(self.from) as usize).min(self.left.len());
        self.left.drain(..more);
        self.from += more as u64;
    }
}

fn not_mine(name: &str) -> String {
    format!("{name} does not know that this device is yours. Choose “My device” for this one there.")
}

async fn show(
    conn: &Connection,
    peer: &Peer,
    ask: &Ask,
    mine: &Mutex<Mine>,
    typed: &mut UnboundedReceiver<Typed>,
    tell: &mut (impl FnMut(Shown) + Send),
) -> Res<Result<(), String>> {
    let (mut tx, mut rx) = timeout(MESSAGE_WAIT, conn.open_bi()).await??;
    send(&mut tx, &clean(ask)?).await?;
    let (system, has) = match receive::<Result<(String, u64), String>>(&mut rx, MAX_WORD, MESSAGE_WAIT).await? {
        Ok(opened) => opened,
        Err(why) if why == NOT_MINE => return Ok(Err(not_mine(&peer.name))),
        Err(why) if why == ENDED => {
            return Ok(Err(format!(
                "The terminal on {} has ended. AgentMind was closed there, or this device was away for too long.",
                peer.name
            )));
        }
        Err(why) => return Ok(Err(said(&peer.name, &why))),
    };
    let (mut at, left) = {
        let mut mine = held(mine);
        mine.wanted.has.get_or_insert(0);
        mine.arrived(has);
        (mine.from, mine.left.iter().copied().collect::<Vec<_>>())
    };
    tell(Shown::Here(&system));
    let came = Notify::new();
    let writes = async {
        type_all(&mut tx, &mut at, &left).await?;
        loop {
            tokio::select! {
                next = typed.recv() => match next {
                    Some(Typed::Bytes(bytes)) => {
                        held(mine).left.extend(&bytes);
                        type_all(&mut tx, &mut at, &bytes).await?;
                    }
                    Some(Typed::Grid(grid)) => {
                        held(mine).wanted.grid = grid;
                        send(&mut tx, &ToShell::Grid(grid)).await?;
                    }
                    None | Some(Typed::End) => {
                        send(&mut tx, &ToShell::End).await?;
                        let _ = tx.finish();
                        let _ = timeout(Duration::from_secs(2), tx.stopped()).await;
                        return Ok(());
                    }
                },
                _ = came.notified() => {
                    let has = held(mine).wanted.has.unwrap_or(0);
                    send(&mut tx, &ToShell::Has(has)).await?;
                }
            }
        }
    };
    let reads = async {
        let mut told = held(mine).wanted.has.unwrap_or(0);
        loop {
            let FromShell { typed, len, last } = receive(&mut rx, MAX_WORD, ANY_TIME).await?;
            if len > PIECE {
                return Err("there is too much at once".into());
            }
            let bytes = read(&mut rx, len as u64).await?;
            if len > 0 {
                tell(Shown::Printed(&bytes));
            }
            let has = {
                let mut mine = held(mine);
                mine.arrived(typed);
                let has = mine.wanted.has.get_or_insert(0);
                *has += len as u64;
                *has
            };
            if has - told >= TOLD {
                told = has;
                came.notify_one();
            }
            if last {
                return Ok::<_, Error>(());
            }
        }
    };
    tokio::select! {
        wrote = writes => wrote,
        heard = reads => heard,
    }
    .map(Ok)
}

async fn type_all(tx: &mut SendStream, at: &mut u64, bytes: &[u8]) -> Res<()> {
    for piece in bytes.chunks(PIECE) {
        send(tx, &ToShell::Typed { at: *at, len: piece.len() }).await?;
        write(tx, piece).await?;
        *at += piece.len() as u64;
    }
    Ok(())
}

/// Until the shell has ended and all of it was sent.
async fn tell(shell: &Shell, tx: &mut SendStream, mut at: u64) -> Res<()> {
    let mut news = shell.printed.news.subscribe();
    let mut told = *held(&shell.typed);
    loop {
        news.borrow_and_update();
        let ((piece, last), typed) = (shell.printed.after(at), *held(&shell.typed));
        if piece.is_empty() && !last && typed == told {
            news.changed().await.map_err(|_| "the shell is gone")?;
            continue;
        }
        send(tx, &FromShell { typed, len: piece.len(), last }).await?;
        write(tx, &piece).await?;
        (at, told) = (at + piece.len() as u64, typed);
        if last {
            let _ = tx.finish();
            return Ok(());
        }
    }
}

/// Until the other computer ends it.
async fn hear(shell: &Shell, rx: &mut RecvStream) -> Res<()> {
    loop {
        match receive(rx, MAX_WORD, ANY_TIME).await? {
            ToShell::Typed { at, len } => {
                if len > PIECE {
                    return Err("there is too much at once".into());
                }
                let mut bytes = read(rx, len as u64).await?;
                let mut typed = held(&shell.typed);
                // What came before the connection broke comes again.
                let again = typed.checked_sub(at).ok_or("something that was typed is missing")? as usize;
                if again < len {
                    shell.program.write(bytes.split_off(again));
                    *typed = at + len as u64;
                    drop(typed);
                    shell.printed.news.send_replace(());
                }
            }
            ToShell::Grid(grid) => shell.program.resize(grid),
            ToShell::Has(at) if shell.printed.arrived(at) => {}
            ToShell::Has(_) => return Err("it cannot have so much".into()),
            ToShell::End => return Ok(()),
        }
    }
}
