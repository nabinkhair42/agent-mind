//! Questions and requests to one other computer: what its sessions do, their changes, follow-ups and new tasks.

mod calls;
mod handler;

pub use calls::Delivery;
pub use handler::{Changed, Fate, Handler, Live, LiveSession, Paused, Work};

use crate::contact::{cut, receive, send, why_closed};
use crate::exchange::last_change;
use crate::{ANSWER_WAIT, ASK, Error, Link, MESSAGE_WAIT, REFUSED, Res, Team};
use agentmind::attached::Attached;
use agentmind::live::{Live as Picture, Now};
use agentmind::models::Choice;
use agentmind::store::{Store, held};
use agentmind::team::Peer;
use agentmind_changes::{Diff, Scope};
use iroh::endpoint::{Connection, SendStream, VarInt};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use tokio::time::{sleep, timeout};

pub(crate) const MAX_ASK: usize = 512 * 1024;
pub(crate) const MAX_ANSWER: usize = 16 * 1024 * 1024;
const MAX_DIFF: usize = 1024 * 1024;
const MAX_PICTURE: usize = 4 * 1024 * 1024;
/// The least time between two pictures of what an agent does.
const PACE: Duration = Duration::from_millis(250);
/// Until the next picture. A connection that is lost ends by itself.
const ANY_TIME: Duration = Duration::from_secs(365 * 86_400);
/// The same limit as `MAX_BYTES` in agentmind-messaging.
pub(crate) const MAX_TEXT: usize = 30_000;
/// The most characters that are kept of a reason from another computer.
pub(crate) const MAX_WHY: usize = 300;
const MAX_ID: usize = 8 * 1024;
pub const ONLY_MINE: &str =
    "files open only for the person's own devices. Choose \"My device\" for this one there, under Devices";
const NOT_ACCEPTED: &str = "this computer does not accept requests";
/// Follow-ups and tasks from one teammate in a week.
pub(crate) const MAX_REQUESTS: i64 = 1000;

/// A computer's answer to `Ask::Live`: its sessions, the number of its last change, so that the teammate knows when to
/// sync, and what it knows about the requests that were asked about.
pub(crate) type News = (Live, i64, Vec<(String, Fate)>);

#[derive(Serialize, Deserialize)]
pub(crate) enum Ask {
    /// Also asks what became of these requests.
    Live {
        about: Vec<String>,
    },
    ChangedFiles {
        session: String,
        scope: Scope,
    },
    Diff {
        session: String,
        scope: Scope,
        path: String,
    },
    FollowUp {
        request: String,
        session: String,
        text: String,
        /// Only for a computer that `switches`, like `SessionModels`.
        #[serde(default)]
        choice: Choice,
    },
    NewTask {
        request: String,
        agent: String,
        folder: String,
        text: String,
        #[serde(default)]
        choice: Choice,
    },
    /// Only for a computer that `chooses`.
    Models {
        agent: String,
    },
    SessionModels {
        session: String,
    },
    /// Only for a computer that says `modes`.
    SessionModes {
        session: String,
    },
    /// The same for a new task.
    TaskModes {
        agent: String,
    },
    /// Only for a computer whose `Live` says `lists_and_moves`, like the next one.
    Files {
        folder: String,
    },
    /// Both are requests of `FollowUp`.
    Move {
        request: String,
        before: Option<String>,
    },
    /// Only for a computer that `tells_steps`, like the next three. The answers go on until the caller hangs up.
    Follow {
        id: String,
    },
    Steps {
        message: String,
    },
    Work {
        id: String,
        from: String,
    },
    Output {
        id: String,
        step: String,
    },
    /// Only for a computer that `tells_context`.
    Context {
        session: String,
    },
    /// Only for a computer that `takes_files`, like the next one. The bytes follow once it says that it wants them.
    Give {
        file: Attached,
    },
    /// The answer has their sizes, and their bytes follow.
    Pictures {
        message: String,
    },
    /// Only for a computer that `takes_files`, like the next two.
    SessionFiles {
        session: String,
    },
    FindFile {
        session: String,
        from: String,
        path: String,
    },
    /// The bytes follow the answer.
    OpenFile {
        session: String,
        path: String,
        known: Option<(SystemTime, u64)>,
    },
    /// Only for a computer that `answers`.
    Question {
        session: String,
        text: String,
    },
    /// Only for a turn that a picture of `Follow` named, and an older AgentMind names none.
    Stop {
        session: String,
        turn: String,
    },
    /// Only for a question that such a picture has open, which it is for the person's own computers alone.
    Permit {
        session: String,
        id: String,
        yes: bool,
    },
}

impl Team {
    pub(crate) async fn ask<T: DeserializeOwned>(&self, computer: &str, ask: &Ask) -> Res<T> {
        check(ask)?;
        let (conn, peer) = self.connect(computer, ASK).await?;
        let reply = question(&conn, &peer, ask).await;
        conn.close(VarInt::from_u32(0), b"");
        reply
    }

    /// Answers one question after the other, until the teammate hangs up.
    pub(crate) async fn reply(&self, conn: &Connection, peer: Peer) -> Res<()> {
        let mut listed = None;
        while let Ok((mut tx, mut rx)) = conn.accept_bi().await {
            // Another process can remove a computer too, and its name can be another one than when it called.
            let Some(peer) = self.peer(&peer.id).await? else {
                conn.close(REFUSED, b"");
                break;
            };
            let ask: Ask = receive(&mut rx, MAX_ASK, MESSAGE_WAIT).await?;
            let answer = match check(&ask) {
                Err(e) => Err(e.to_string()),
                Ok(()) if let Ask::Follow { id } = ask => return self.tell_pictures(conn, &mut tx, &peer, id).await,
                Ok(()) if let Ask::Give { file } = ask => {
                    self.take_file(conn, (&mut tx, &mut rx), file, peer).await?;
                    continue;
                }
                Ok(()) if let Ask::Pictures { message } = ask => {
                    self.show(&mut tx, message, &peer).await?;
                    continue;
                }
                Ok(()) if let Ask::OpenFile { session, path, known } = ask => {
                    self.show_file(&mut tx, (session, path), known, peer).await?;
                    continue;
                }
                Ok(()) if matches!(ask, Ask::FollowUp { .. } | Ask::NewTask { .. }) => {
                    self.carry_out(ask, peer).await?.map(Value::from)
                }
                Ok(()) => {
                    let (handler, store) = (self.handler.clone(), self.store.clone());
                    let mut last = listed.take();
                    let looked_up =
                        tokio::task::spawn_blocking(move || (look_up(&*handler, &store, &peer, ask, &mut last), last))
                            .await;
                    let (answer, last) = looked_up
                        .unwrap_or_else(|_| (Err("there was an unexpected problem in AgentMind there".into()), None));
                    listed = last;
                    answer
                }
            };
            send(&mut tx, &clean(&answer)?).await?;
        }
        Ok(())
    }

    /// Sends each new picture of what an agent does, and nothing while nothing changes. A removal closes the connection.
    async fn tell_pictures(&self, conn: &Connection, tx: &mut SendStream, peer: &Peer, id: String) -> Res<()> {
        let handler = self.handler.clone();
        let mut news = match tokio::task::spawn_blocking(move || handler.follow(&id)).await? {
            Ok(news) => news,
            Err(why) => return send(tx, &clean(&Err::<Next, _>(why))?).await,
        };
        let mut told: Vec<Now> = Vec::new();
        loop {
            tokio::select! {
                changed = news.changed() => if changed.is_err() { return Ok(()) },
                _ = conn.closed() => return Ok(()),
            }
            let mut live = news.borrow_and_update().clone();
            let same = told.iter().zip(&live.steps).take_while(|(before, now)| before == now).count();
            told = live.steps.clone();
            live.steps.drain(..same);
            let (handler, peer) = (self.handler.clone(), peer.clone());
            let next = tokio::task::spawn_blocking(move || {
                // A teammate sees the question, and only the person of this computer answers it.
                if let Some(permission) = &mut live.permission {
                    permission.open &= handler.trusts(&peer);
                }
                let next = clean(&Ok::<Next, String>((same, live.clone()))).map_err(|e| e.to_string())?;
                if next.to_string().len() <= MAX_PICTURE / 2 {
                    return Ok(next);
                }
                live.steps.iter_mut().for_each(|now| now.step.more.clear());
                clean(&Ok::<Next, String>((same, live))).map_err(|e| e.to_string())
            });
            send(tx, &next.await??).await?;
            sleep(PACE).await;
        }
    }

    /// The request is written down before the handler runs, so a crash can lose it but never repeat it.
    pub(crate) async fn carry_out(&self, ask: Ask, peer: Peer) -> Res<Result<String, String>> {
        let (Ask::FollowUp { request, .. } | Ask::NewTask { request, .. }) = &ask else {
            return Err("not a message".into());
        };
        let (id, request) = (peer.id.clone(), request.clone());
        let kind = (id.clone(), matches!(ask, Ask::NewTask { .. }));
        let lock = held(&self.requests).entry(kind).or_default().clone();
        let _one_at_a_time = lock.lock().await;
        let (i, r) = (id.clone(), request.clone());
        let earlier = self.db(move |s| {
            s.cursor(&i)?; // Fails if the computer was removed while this waited.
            let earlier = s.begin_request(&i, &r)?;
            if earlier.is_none() && s.requests(&i)? > MAX_REQUESTS {
                s.end_request(&i, &r, None)?;
                return Ok(Err("it has received too many requests from this computer this week".to_string()));
            }
            Ok(Ok(earlier))
        });
        let earlier = match earlier.await? {
            Ok(earlier) => earlier,
            Err(e) => return Ok(Err(e)),
        };
        match earlier {
            Some(reply) if reply.is_empty() => {
                return Ok(Err(
                    "this was received earlier but may not have finished. Check there before sending it again".into(),
                ));
            }
            Some(reply) => return Ok(Ok(reply)),
            None => {}
        }
        let handler = self.handler.clone();
        let done = tokio::task::spawn_blocking(move || match &ask {
            Ask::NewTask { agent, folder, text, choice, .. } => {
                let live = handler.live();
                if !live.agents.contains(agent) || !live.folders.contains(folder) {
                    return Err("that agent or project folder is not available there".to_string());
                }
                handler.new_task(agent, folder, text, choice, &peer)
            }
            Ask::FollowUp { session, text, choice, .. } => handler.follow_up(session, text, choice, &peer),
            _ => Err(NOT_ACCEPTED.into()),
        })
        .await?;
        let reply = done.clone().ok();
        self.db(move |s| Ok(s.end_request(&id, &request, reply.as_deref())?)).await?;
        Ok(done)
    }
}

/// How many steps are the same as in the picture before, and a picture that has only those after them.
type Next = (usize, Picture);

/// Of which session and scope the diffs were asked last, and what was found.
struct Listed {
    session: String,
    scope: Scope,
    changed: Changed,
}

/// Answers what only reads. Nothing here needs to be remembered for a retry. `listed` lives as long as the connection.
fn look_up(
    handler: &dyn Handler,
    store: &Mutex<Store>,
    peer: &Peer,
    ask: Ask,
    listed: &mut Option<Listed>,
) -> Result<Value, String> {
    let answer = match ask {
        Ask::Live { about } => {
            let last = last_change(&held(store));
            let fates = about.into_iter().take(100).map(|request| {
                // Only this teammate's own requests are found.
                let queued = held(store).reply(&peer.id, &request).ok().flatten();
                let fate = queued.map_or(Fate::Gone, |queued| handler.fate(&queued, peer));
                (request, fate)
            });
            let live = handler.live();
            let mine = handler.trusts(peer);
            let refuses = if mine { Vec::new() } else { live.refuses };
            let limits = if mine { live.limits } else { Vec::new() };
            let news: News = (
                Live {
                    lists_and_moves: true,
                    tells_steps: true,
                    tells_context: true,
                    answers: true,
                    refuses,
                    limits,
                    modes: mine && live.modes,
                    ..live
                },
                last.map_err(|e| e.to_string())?,
                fates.collect(),
            );
            serde_json::to_value(news)
        }
        Ask::Models { agent } if !handler.live().agents.contains(&agent) => {
            return Err("that agent is not available there".into());
        }
        Ask::Models { agent } => serde_json::to_value(handler.models(&agent)?),
        Ask::SessionModels { session } => serde_json::to_value(handler.session_models(&session)?),
        Ask::SessionModes { .. } | Ask::TaskModes { .. } if !handler.trusts(peer) => return Err(NOT_ACCEPTED.into()),
        Ask::SessionModes { session } => serde_json::to_value(handler.session_modes(&session)?),
        Ask::TaskModes { agent } if !handler.live().agents.contains(&agent) => {
            return Err("that agent is not available there".into());
        }
        Ask::TaskModes { agent } => serde_json::to_value(handler.task_modes(&agent)?),
        Ask::Stop { session, turn } => serde_json::to_value(handler.stop(&session, &turn)?),
        Ask::Permit { .. } if !handler.trusts(peer) => return Err(NOT_ACCEPTED.into()),
        Ask::Permit { session, id, yes } => serde_json::to_value(handler.permit(&session, &id, yes)?),
        Ask::ChangedFiles { session, scope } => serde_json::to_value(handler.changed_files(&session, &scope)?.files),
        Ask::Diff { session, scope, path } => {
            let changed = match listed.take() {
                Some(last) if last.session == session && last.scope == scope => last.changed,
                _ => handler.changed_files(&session, &scope)?,
            };
            let Listed { changed, .. } = listed.insert(Listed { session, scope, changed });
            let file =
                changed.files.iter().find(|f| f.path == path).ok_or("that file has no changes in this session")?;
            serde_json::to_value(shorten(handler.diff(changed, file)?))
        }
        Ask::Files { folder } => {
            if !handler.live().folders.contains(&folder) {
                return Err("that project folder is not available there".into());
            }
            serde_json::to_value(handler.files(&folder)?)
        }
        Ask::SessionFiles { .. } | Ask::FindFile { .. } if !handler.trusts(peer) => return Err(ONLY_MINE.into()),
        Ask::SessionFiles { session } => serde_json::to_value(handler.session_files(&session)?),
        Ask::FindFile { session, from, path } => serde_json::to_value(handler.find_file(&session, &from, &path)?),
        Ask::Move { request, before } => {
            // Only this teammate's own requests are found.
            let queued =
                |request: &str| held(store).reply(&peer.id, request).ok().flatten().filter(|queued| !queued.is_empty());
            let moved = queued(&request).ok_or("it does not know this follow-up")?;
            let before = before.map(|before| queued(&before).ok_or("it does not know this follow-up")).transpose()?;
            serde_json::to_value(handler.move_follow_up(&moved, before.as_deref(), peer)?)
        }
        Ask::Steps { message } => serde_json::to_value(handler.steps(&message)?),
        Ask::Work { id, from } => serde_json::to_value(handler.work(&id, &from)?),
        Ask::Output { id, step } => serde_json::to_value(handler.output(&id, &step)?),
        Ask::Context { session } => serde_json::to_value(handler.context(&session)?),
        Ask::Question { session, text } => serde_json::to_value(handler.answer(&session, &text)?),
        _ => return Err(NOT_ACCEPTED.into()),
    };
    let answer = answer.map_err(|e| e.to_string())?;
    // Half, because marking removed secrets can make the text longer.
    if answer.to_string().len() > MAX_ANSWER / 2 {
        return Err("there is too much to send".into());
    }
    Ok(answer)
}

/// Cuts a diff to a size that can be sent, and hides private keys: they span lines, but lines are cleaned one by one.
pub(crate) fn shorten(mut diff: Diff) -> Diff {
    let mut room = MAX_DIFF;
    for hunk in &mut diff.hunks {
        let has_key = hunk.lines.iter().any(|l| l.text.contains("PRIVATE KEY-----"));
        // After the numbers, git repeats a line from above. That can be part of a key, which has no spaces.
        let above = hunk.heading.splitn(3, "@@").nth(2).unwrap_or("").len();
        let start = hunk.heading.len() - above;
        if has_key || !hunk.heading[start..].trim().contains(' ') {
            hunk.heading.truncate(start);
        }
        hunk.lines.retain_mut(|line| {
            if has_key {
                line.text = "[secret removed: private key]".into();
            }
            // Each line also carries about 50 bytes of numbers and names.
            let size = line.text.len() + 50;
            let fits = size <= room;
            room = if fits { room - size } else { 0 };
            diff.cut |= !fits;
            fits
        });
    }
    // A changed file mode is a sentence without lines.
    diff.hunks.retain(|h| !h.lines.is_empty() || !h.heading.starts_with("@@"));
    diff
}

/// Every request and answer passes through here on its way out, because it does not pass through the graph.
pub(crate) fn clean(message: &impl Serialize) -> Res<Value> {
    fn walk(value: &mut Value) {
        match value {
            Value::String(text) => *text = agentmind::secrets::clean(text),
            Value::Array(items) => items.iter_mut().for_each(walk),
            Value::Object(fields) => fields.values_mut().for_each(walk),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(message)?;
    walk(&mut value);
    Ok(value)
}

pub(crate) fn check(ask: &Ask) -> Res<()> {
    let (request, text, names) = match ask {
        Ask::Live { .. }
        | Ask::Files { .. }
        | Ask::Move { .. }
        | Ask::Models { .. }
        | Ask::SessionModels { .. }
        | Ask::SessionModes { .. }
        | Ask::TaskModes { .. } => return Ok(()),
        Ask::Follow { id }
        | Ask::Steps { message: id }
        | Ask::Pictures { message: id }
        | Ask::Context { session: id }
            if id.len() <= MAX_ID =>
        {
            return Ok(());
        }
        Ask::Work { id, from: other }
        | Ask::Output { id, step: other }
        | Ask::Stop { session: id, turn: other }
        | Ask::Permit { session: id, id: other, .. }
            if id.len() + other.len() <= MAX_ID =>
        {
            return Ok(());
        }
        Ask::Give { file } if file.id.len() + file.name.len() <= MAX_ID => return Ok(()),
        Ask::SessionFiles { session } if session.len() <= MAX_ID => return Ok(()),
        Ask::FindFile { session, from, path } if session.len() <= MAX_ID && from.len() + path.len() <= MAX_ID => {
            return Ok(());
        }
        Ask::OpenFile { session, path, .. } if session.len() <= MAX_ID && path.len() <= MAX_ID => return Ok(()),
        Ask::Question { session, text }
            if session.len() <= MAX_ID && !text.trim().is_empty() && text.len() <= MAX_TEXT =>
        {
            return Ok(());
        }
        Ask::SessionFiles { .. }
        | Ask::FindFile { .. }
        | Ask::OpenFile { .. }
        | Ask::Give { .. }
        | Ask::Pictures { .. }
        | Ask::Follow { .. }
        | Ask::Steps { .. }
        | Ask::Work { .. }
        | Ask::Output { .. }
        | Ask::Context { .. }
        | Ask::Question { .. }
        | Ask::Stop { .. }
        | Ask::Permit { .. } => return Err("The request is not valid.".into()),
        Ask::ChangedFiles { scope, .. } | Ask::Diff { scope, .. } => {
            // The hash ends up on a git command line.
            return match scope {
                Scope::Commit(hash)
                    if !(4..=64).contains(&hash.len()) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    Err("That is not a commit.".into())
                }
                _ => Ok(()),
            };
        }
        Ask::FollowUp { request, session, text, choice } => {
            choice.check()?;
            (request, text, session.len())
        }
        Ask::NewTask { request, agent, folder, text, choice } => {
            choice.check()?;
            (request, text, agent.len() + folder.len())
        }
    };
    if text.trim().is_empty() {
        return Err("The message is empty.".into());
    }
    if text.len() > MAX_TEXT {
        return Err(format!("The message is too long. The limit is {MAX_TEXT} bytes.").into());
    }
    if request.is_empty() || request.len() > 100 || names > MAX_ID {
        return Err("The request is not valid.".into());
    }
    Ok(())
}

/// Why another computer says that something did not work. A person or an agent there may have written it, so it must not
/// pass for a sentence of this AgentMind.
pub(crate) fn said(name: &str, why: &str) -> String {
    // Shortened once more after the filter, so that no half of a secret is left that the filter does not know.
    let why = agentmind::secrets::clean(&why.chars().take(MAX_WHY * 30).collect::<String>());
    format!("{name}: {}", agentmind_changes::visible(&why).chars().take(MAX_WHY).collect::<String>())
}

pub(crate) async fn question<T: DeserializeOwned>(conn: &Connection, peer: &Peer, ask: &Ask) -> Res<T> {
    let reply: Res<Result<T, String>> = async {
        let (mut tx, mut rx) = timeout(MESSAGE_WAIT, conn.open_bi()).await??;
        send(&mut tx, &clean(ask)?).await?;
        receive(&mut rx, MAX_ANSWER, if matches!(ask, Ask::Question { .. }) { ANSWER_WAIT } else { MESSAGE_WAIT }).await
    }
    .await;
    let name = &peer.name;
    match (reply, why_closed(conn, peer)) {
        (Ok(reply), _) => reply.map_err(|e| said(name, &e).into()),
        (Err(_), Link::Offline) => Err(Error::Unsure(format!("The connection to {name} dropped before it answered."))),
        (Err(_), link) => Err(cut(link, name)),
    }
}
