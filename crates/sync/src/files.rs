//! Pictures and other files on their way between two computers. Each time over a connection of its own, so that a large one
//! holds up nothing else. The bytes come after a message on the same stream, in pieces.

use crate::contact::{cut, receive, send, why_closed, why_not};
use crate::questions::{Ask, Delivery, Handler, News, ONLY_MINE, Pictures, check, clean, question, said};
use crate::{ASK, Error, MAX_SHORT, MESSAGE_WAIT, REFUSED, Res, Team};
use agentmind::attached::{Attached, LARGEST_ALL, LARGEST_FILE, MOST_SHOWN};
use agentmind::pictures::LARGEST;
use agentmind::store::held;
use agentmind::team::Peer;
use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::time::timeout;

/// Each piece has a minute, so a slow connection can still carry a large file.
const PIECE: usize = 128 * 1024;
/// Until the other computer takes a file. It can still be busy with another one from here.
const TURN: Duration = Duration::from_secs(10 * 60);
/// A file below a session's folder, for the same person on another computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opened {
    /// When it was changed last, and its size.
    pub stamp: Option<(SystemTime, u64)>,
    pub what: What,
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum What {
    /// As it was when it was asked for before.
    Same,
    /// As a diff in which nothing changed, already through the filter for secrets.
    Text {
        cut: bool,
    },
    Picture,
    /// Why there is nothing to see.
    Nothing(String),
}

/// What stands beside a file that an older AgentMind cannot take or show.
pub const NEEDS_NEW: &str = "Needs the new AgentMind there";

impl Team {
    /// Brings the files of a message to a computer, before the message itself. What arrived is not sent again, so this can be
    /// called for each try. Without an error all of them are there, and otherwise nothing of the message left.
    // shortcut: a file that was cut off begins anew, go on where it stopped if large files over bad connections matter.
    pub async fn give_files(&self, computer: &str, files: &[(Attached, PathBuf)]) -> Result<(), Delivery> {
        if files.is_empty() {
            return Ok(());
        }
        let (conn, peer) = self.connect(computer, ASK).await.map_err(|e| Delivery::NotSent(why_not(e)))?;
        let lost = || Delivery::NotSent(why_closed(&conn, &peer));
        let (live, ..) = question::<News>(&conn, &peer, &Ask::Live { about: Vec::new() }).await.map_err(|_| lost())?;
        if !live.takes_files {
            return Err(Delivery::Refused(NEEDS_NEW.into()));
        }
        for (file, path) in files {
            match give_one(&conn, file, path).await {
                Ok(Ok(())) => {}
                Ok(Err(why)) => return Err(Delivery::Refused(said(&peer.name, &why))),
                Err(Error::Io(_)) => {
                    return Err(Delivery::Refused("A picture or file of this message is gone. Add it again.".into()));
                }
                Err(_) => return Err(lost()),
            }
        }
        conn.close(VarInt::from_u32(0), b"");
        Ok(())
    }

    /// The other side of `give_files`, for one file.
    pub(crate) async fn take_file(
        &self,
        conn: &Connection,
        (tx, rx): (&mut SendStream, &mut RecvStream),
        file: Attached,
        peer: Peer,
    ) -> Res<()> {
        let turn = held(&self.carrying).entry((peer.id.clone(), true)).or_default().clone();
        let _one_at_a_time = turn.lock().await;
        let (handler, asked, from) = (self.handler.clone(), file.clone(), peer.clone());
        let wants = tokio::task::spawn_blocking(move || handler.wants(&asked, &from)).await?;
        send(tx, &clean(&wants)?).await?;
        if wants != Ok(true) || file.size > LARGEST_FILE {
            return Ok(());
        }
        let bytes = read(rx, file.size).await?;
        // It can have been removed meanwhile.
        if self.peer(&peer.id).await?.is_none() {
            conn.close(REFUSED, b"");
            return Ok(());
        }
        let handler = self.handler.clone();
        let taken = tokio::task::spawn_blocking(move || handler.take(&file, &bytes, &peer)).await?;
        send(tx, &clean(&taken)?).await
    }

    /// The pictures of a message on another computer, whose id there this is. None for one that is gone.
    pub async fn pictures(&self, computer: &str, message: &str) -> Res<Vec<Option<Vec<u8>>>> {
        self.shown(computer, Ask::Pictures { message: message.into() }).await
    }

    /// Those that came back from a step there.
    pub async fn step_pictures(&self, computer: &str, id: &str, step: &str) -> Res<Vec<Option<Vec<u8>>>> {
        self.shown(computer, Ask::StepPictures { id: id.into(), step: step.into() }).await
    }

    async fn shown(&self, computer: &str, ask: Ask) -> Res<Vec<Option<Vec<u8>>>> {
        check(&ask)?;
        let (conn, peer) = self.connect(computer, ASK).await?;
        let got: Res<Result<_, String>> = async {
            let (mut tx, mut rx) = timeout(MESSAGE_WAIT, conn.open_bi()).await??;
            send(&mut tx, &clean(&ask)?).await?;
            let sizes: Vec<Option<u64>> = match receive(&mut rx, MAX_SHORT, TURN).await? {
                Ok(sizes) => sizes,
                Err(why) => return Ok(Err(why)),
            };
            if sizes.len() > MOST_SHOWN
                || sizes.iter().flatten().any(|size| *size > LARGEST)
                || sizes.iter().flatten().sum::<u64>() > LARGEST_ALL
            {
                return Ok(Err("there is too much to send".into()));
            }
            let mut pictures = Vec::new();
            for size in sizes {
                pictures.push(match size {
                    Some(size) => Some(read(&mut rx, size).await?),
                    None => None,
                });
            }
            Ok(Ok(pictures))
        }
        .await;
        let got = got.map_err(|_| cut(why_closed(&conn, &peer), &peer.name));
        conn.close(VarInt::from_u32(0), b"");
        got?.map_err(|why| said(&peer.name, &why).into())
    }

    /// A file below the folder of a session on another computer. `known` is the stamp of what is here already.
    pub async fn open_file(
        &self,
        computer: &str,
        session: &str,
        path: &str,
        known: Option<(SystemTime, u64)>,
    ) -> Res<Opened> {
        let ask = Ask::OpenFile { session: session.into(), path: path.into(), known };
        check(&ask)?;
        let (conn, peer) = self.connect(computer, ASK).await?;
        let got: Res<Result<Opened, String>> = async {
            let (mut tx, mut rx) = timeout(MESSAGE_WAIT, conn.open_bi()).await??;
            send(&mut tx, &clean(&ask)?).await?;
            let (mut file, size): (Opened, u64) = match receive(&mut rx, MAX_SHORT, TURN).await? {
                Ok(file) => file,
                Err(why) => return Ok(Err(why)),
            };
            if size > LARGEST_FILE {
                return Ok(Err("the file is too large".into()));
            }
            file.bytes = read(&mut rx, size).await?;
            Ok(Ok(file))
        }
        .await;
        let got = got.map_err(|_| cut(why_closed(&conn, &peer), &peer.name));
        conn.close(VarInt::from_u32(0), b"");
        got?.map_err(|why| said(&peer.name, &why).into())
    }

    /// The other side of `open_file`.
    pub(crate) async fn show_file(
        &self,
        tx: &mut SendStream,
        (session, path): (String, String),
        known: Option<(SystemTime, u64)>,
        peer: Peer,
    ) -> Res<()> {
        let turn = held(&self.carrying).entry((peer.id.clone(), false)).or_default().clone();
        let _one_at_a_time = turn.lock().await;
        let handler = self.handler.clone();
        let file = tokio::task::spawn_blocking(move || {
            if handler.trusts(&peer) { handler.open_file(&session, &path, known) } else { Err(ONLY_MINE.into()) }
        })
        .await?;
        send(tx, &clean(&file.as_ref().map(|file| (file, file.bytes.len())))?).await?;
        match file {
            Ok(file) => write(tx, &file.bytes).await,
            Err(_) => Ok(()),
        }
    }

    /// The other side of `pictures` and `step_pictures`.
    pub(crate) async fn show(
        &self,
        tx: &mut SendStream,
        read: impl FnOnce(&dyn Handler) -> Pictures + Send + 'static,
        peer: &Peer,
    ) -> Res<()> {
        let turn = held(&self.carrying).entry((peer.id.clone(), false)).or_default().clone();
        let _one_at_a_time = turn.lock().await;
        let handler = self.handler.clone();
        let pictures = tokio::task::spawn_blocking(move || read(&*handler)).await?;
        let sizes = pictures.as_ref().map(|all| all.iter().map(|one| one.as_ref().map(Vec::len)).collect::<Vec<_>>());
        send(tx, &clean(&sizes)?).await?;
        for bytes in pictures.into_iter().flatten().flatten() {
            write(tx, &bytes).await?;
        }
        Ok(())
    }
}

/// `Error::Io` says that the file cannot be read here. Any other one is the connection.
async fn give_one(conn: &Connection, file: &Attached, path: &Path) -> Res<Result<(), String>> {
    let (mut tx, mut rx) = timeout(MESSAGE_WAIT, conn.open_bi()).await??;
    send(&mut tx, &clean(&Ask::Give { file: file.clone() })?).await?;
    match receive(&mut rx, MAX_SHORT, TURN).await? {
        Ok(true) => {}
        Ok(false) => return Ok(Ok(())),
        Err(why) => return Ok(Err(why)),
    }
    let path = path.to_path_buf();
    let bytes = tokio::task::spawn_blocking(move || std::fs::read(path)).await??;
    if bytes.len() as u64 != file.size {
        return Err(std::io::Error::other("the copy changed").into());
    }
    write(&mut tx, &bytes).await?;
    receive(&mut rx, MAX_SHORT, MESSAGE_WAIT).await
}

async fn write(tx: &mut SendStream, bytes: &[u8]) -> Res<()> {
    for piece in bytes.chunks(PIECE) {
        timeout(MESSAGE_WAIT, tx.write_all(piece)).await??;
    }
    Ok(())
}

/// The memory grows with what really comes, whatever size was said.
async fn read(rx: &mut RecvStream, size: u64) -> Res<Vec<u8>> {
    let (mut bytes, size) = (Vec::new(), size as usize);
    while bytes.len() < size {
        let from = bytes.len();
        bytes.resize(size.min(from + PIECE), 0);
        timeout(MESSAGE_WAIT, rx.read_exact(&mut bytes[from..])).await??;
    }
    Ok(bytes)
}
