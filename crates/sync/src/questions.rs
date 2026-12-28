//! Questions and requests to one other computer: what its sessions do, their changes, follow-ups and new tasks.

mod answers;
mod calls;
mod handler;

pub use calls::Delivery;
pub use handler::{Changed, Choices, Fate, Handler, Live, LiveSession, Paused, Pictures, Work};

use crate::contact::{cut, receive, why_closed};
use crate::kept::{dropped, leave};
use crate::{ANSWER_WAIT, Error, Link, MESSAGE_WAIT, Res, Team};
use agentmind::attached::Attached;
use agentmind::live::{Answer, Live as Picture};
use agentmind::models::{Choice, Pick};
use agentmind::team::Peer;
use agentmind_changes::{Diff, Scope};
use iroh::endpoint::{Connection, VarInt};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::time::{Duration, SystemTime};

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
/// What an older AgentMind answers a teammate that asks for a file. Nothing here says it any more.
pub const ONLY_MINE: &str =
    "files open only for the person's own devices. Choose \"My device\" for this one there, under Devices";
const NOT_ACCEPTED: &str = "this computer does not accept requests";
/// The most requests that one question asks about. The other computer leaves out what is more.
pub(crate) const MAX_ABOUT: usize = 100;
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
    /// Another agent goes on with the work of a session, in its folder. Only for a computer that says `hands_over`.
    GoOn {
        request: String,
        session: String,
        agent: String,
        text: String,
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
    /// The same for a step whose `Output` said that it has some, and an older AgentMind says that of none.
    StepPictures {
        id: String,
        step: String,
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
    /// Chooses the model or the mode for the next message of a session, or takes it back while it still stands. Only for a
    /// computer whose `Live` has `choices`. `ago` is in milliseconds.
    Choose {
        session: String,
        pick: Pick,
        on: bool,
        ago: u64,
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
    /// An answer that is more than yes or no. Only for a question that offers it, which one from an older AgentMind does not.
    Answer {
        session: String,
        id: String,
        answer: Answer,
    },
}

impl Team {
    pub(crate) async fn ask<T: DeserializeOwned>(&self, computer: &str, ask: &Ask) -> Res<T> {
        check(ask)?;
        self.answer_to(computer, ask).await?
    }

    /// The outer error says that the computer was not reached.
    pub(crate) async fn answer_to<T: DeserializeOwned>(&self, computer: &str, ask: &Ask) -> Res<Res<T>> {
        let mut asked = self.put(computer, ask).await?;
        let reply = asked.hear(MAX_ANSWER, patience(ask)).await;
        Ok(match reply {
            Ok(reply) => {
                let reply = reply.map_err(|e| said(&asked.peer.name, &e).into());
                self.keep(asked);
                reply
            }
            Err(e) => {
                asked.conn.close(VarInt::from_u32(0), b"");
                Err(match e {
                    Error::Cut { link: Link::Offline, .. } => dropped(&asked.peer),
                    e => e,
                })
            }
        })
    }
}

/// How many steps are the same as in the picture before, and a picture that has only those after them.
type Next = (usize, Picture);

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
        | Ask::StepPictures { id, step: other }
        | Ask::Stop { session: id, turn: other }
        | Ask::Permit { session: id, id: other, .. }
            if id.len() + other.len() <= MAX_ID =>
        {
            return Ok(());
        }
        Ask::Answer { session, id, answer }
            if session.len() + id.len() <= MAX_ID
                && serde_json::to_string(answer).is_ok_and(|answer| answer.len() <= MAX_TEXT) =>
        {
            return Ok(());
        }
        Ask::Give { file } if file.id.len() + file.name.len() <= MAX_ID => return Ok(()),
        Ask::Choose { session, pick, .. } if session.len() <= MAX_ID => return Ok(pick.choice().check()?),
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
        Ask::Choose { .. }
        | Ask::SessionFiles { .. }
        | Ask::FindFile { .. }
        | Ask::OpenFile { .. }
        | Ask::Give { .. }
        | Ask::Answer { .. }
        | Ask::Pictures { .. }
        | Ask::StepPictures { .. }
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
        Ask::NewTask { request, agent, folder: at, text, choice }
        | Ask::GoOn { request, agent, session: at, text, choice } => {
            choice.check()?;
            (request, text, agent.len() + at.len())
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

fn patience(ask: &Ask) -> Duration {
    if matches!(ask, Ask::Question { .. }) { ANSWER_WAIT } else { MESSAGE_WAIT }
}

/// The same on a connection that is there.
pub(crate) async fn question<T: DeserializeOwned>(conn: &Connection, peer: &Peer, ask: &Ask) -> Res<T> {
    let reply: Res<Result<T, String>> =
        async { receive(&mut leave(conn, ask).await?, MAX_ANSWER, patience(ask)).await }.await;
    let name = &peer.name;
    match (reply, why_closed(conn, peer)) {
        (Ok(reply), _) => reply.map_err(|e| said(name, &e).into()),
        (Err(_), Link::Offline) => Err(dropped(peer)),
        (Err(_), link) => Err(cut(link, name)),
    }
}
