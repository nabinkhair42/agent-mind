//! Each time over a connection that nobody else uses meanwhile, so that a large file holds up nothing else. The bytes
//! come after a message on the same stream, in pieces.

use crate::contact::{receive, send, why_closed, why_not};
use crate::kept::Asked;
use crate::questions::{Ask, Delivery, Handler, News, Pictures, check, clean, question, said};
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
/// When a file was last changed and how large it was. Two stamps that differ mean that the file is not the one that was
/// opened; two that are the same are no promise, so a save is still whole or not at all.
pub type Stamp = (SystemTime, u64);

/// The true text of a file, without the filter for secrets, for the editor of one window alone. Never stored, logged or
/// sent anywhere else (ADR 0053).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    pub text: String,
    pub stamp: Stamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Saved {
    Done(Stamp),
    /// The file is no longer the one that was opened. Nothing was written. A second call with the stamp of now is the
    /// person's "Save mine".
    Changed,
}

/// A file of another device travels in one question, so it is half of `MAX_ASK`: a text with many escapes grows on the way.
/// On the device that has the file nothing travels, and `change::LARGEST_EDIT` of the engine is larger.
pub const LARGEST_EDIT_THERE: u64 = 256 * 1024;

/// How many files lie below a folder. `more` says that the counting stopped at `MOST_COUNTED`, so that a folder like
/// `node_modules` costs nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Counted {
    pub files: usize,
    pub more: bool,
}

pub const MOST_COUNTED: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opened {
    pub stamp: Option<(SystemTime, u64)>,
    pub what: What,
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum What {
    Same,
    /// As a diff in which nothing changed, already through the filter for secrets.
    Text {
        cut: bool,
    },
    Picture,
    /// Why there is nothing to see.
    Nothing(String),
}

pub const NEEDS_NEW: &str = "Needs the new AgentMind there";

impl Team {
    /// Goes before the message itself. What arrived is not sent again, so this can be called for each try. After an
    /// error nothing of the message left.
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

    pub async fn pictures(&self, computer: &str, message: &str) -> Res<Vec<Option<Vec<u8>>>> {
        self.shown(computer, Ask::Pictures { message: message.into() }).await
    }

    pub async fn step_pictures(&self, computer: &str, id: &str, step: &str) -> Res<Vec<Option<Vec<u8>>>> {
        self.shown(computer, Ask::StepPictures { id: id.into(), step: step.into() }).await
    }

    async fn shown(&self, computer: &str, ask: Ask) -> Res<Vec<Option<Vec<u8>>>> {
        check(&ask)?;
        let mut asked = self.put(computer, &ask).await?;
        let got: Res<Result<_, String>> = async {
            let sizes: Vec<Option<u64>> = match asked.hear(MAX_SHORT, TURN).await? {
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
                    Some(size) => Some(read(asked.bytes()?, size).await?),
                    None => None,
                });
            }
            Ok(Ok(pictures))
        }
        .await;
        self.shut(asked, got)
    }

    /// The connection stays for the next question only when all of the answer came.
    fn shut<T>(&self, asked: Asked, got: Res<Result<T, String>>) -> Res<T> {
        let failed: Error = match got {
            Ok(Ok(all)) => {
                self.keep(asked);
                return Ok(all);
            }
            Ok(Err(why)) => said(&asked.peer.name, &why).into(),
            Err(_) => asked.lost(),
        };
        asked.conn.close(VarInt::from_u32(0), b"");
        Err(failed)
    }

    /// `known` is the stamp of what is here already.
    pub async fn open_file(
        &self,
        computer: &str,
        session: &str,
        path: &str,
        known: Option<(SystemTime, u64)>,
    ) -> Res<Opened> {
        let ask = Ask::OpenFile { session: session.into(), path: path.into(), known };
        check(&ask)?;
        let mut asked = self.put(computer, &ask).await?;
        let got: Res<Result<Opened, String>> = async {
            let (mut file, size): (Opened, u64) = match asked.hear(MAX_SHORT, TURN).await? {
                Ok(file) => file,
                Err(why) => return Ok(Err(why)),
            };
            if size > LARGEST_FILE {
                return Ok(Err("the file is too large".into()));
            }
            file.bytes = read(asked.bytes()?, size).await?;
            Ok(Ok(file))
        }
        .await;
        self.shut(asked, got)
    }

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
        let file = tokio::task::spawn_blocking(move || handler.open_file(&session, &path, known)).await?;
        send(tx, &clean(&file.as_ref().map(|file| (file, file.bytes.len())))?).await?;
        match file {
            Ok(file) => write(tx, &file.bytes).await,
            Err(_) => Ok(()),
        }
    }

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

pub(crate) async fn write(tx: &mut SendStream, bytes: &[u8]) -> Res<()> {
    for piece in bytes.chunks(PIECE) {
        timeout(MESSAGE_WAIT, tx.write_all(piece)).await??;
    }
    Ok(())
}

/// The memory grows with what really comes, whatever size was said.
pub(crate) async fn read(rx: &mut RecvStream, size: u64) -> Res<Vec<u8>> {
    let (mut bytes, size) = (Vec::new(), size as usize);
    while bytes.len() < size {
        let from = bytes.len();
        bytes.resize(size.min(from + PIECE), 0);
        timeout(MESSAGE_WAIT, rx.read_exact(&mut bytes[from..])).await??;
    }
    Ok(bytes)
}
