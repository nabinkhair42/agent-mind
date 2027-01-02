mod answers;
mod calls;
mod gate;
mod handler;

pub use calls::Delivery;
pub use handler::{Began, Behind, Changed, Choices, Fate, Handler, Live, LiveSession, Paused, Pictures, Wants, Work};

use crate::contact::{cut, receive, why_closed};
use crate::files::LARGEST_EDIT_THERE;
use crate::kept::{dropped, leave};
use crate::shells::Wanted;
use crate::{ANSWER_WAIT, ASIDE_WAIT, Error, Link, MESSAGE_WAIT, Res, Team};
use agentmind::attached::Attached;
use agentmind::live::{Answer, Live as Picture};
use agentmind::models::{Choice, Pick};
use agentmind::store::{Act, SessionMark, Wish};
use agentmind::team::Peer;
use agentmind_changes::{Diff, Scope, is_branch, is_id};
use iroh::endpoint::{Connection, VarInt};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::time::{Duration, SystemTime};

pub(crate) const MAX_ASK: usize = 512 * 1024;
pub(crate) const MAX_ANSWER: usize = 16 * 1024 * 1024;
const MAX_DIFF: usize = 1024 * 1024;
const MAX_PICTURE: usize = 4 * 1024 * 1024;
const PACE: Duration = Duration::from_millis(250);
/// A connection that is lost ends by itself.
pub(crate) const ANY_TIME: Duration = Duration::from_secs(365 * 86_400);
/// The same limit as `MAX_BYTES` in agentmind-messaging.
pub(crate) const MAX_TEXT: usize = 30_000;
/// In characters.
pub(crate) const MAX_WHY: usize = 300;
const MAX_ID: usize = 8 * 1024;
/// How many outputs one question asks for.
pub(crate) const MOST_OPEN: usize = 50;
const NOT_ACCEPTED: &str = "this computer does not accept requests";
/// The most requests that one question asks about. The other computer leaves out what is more.
pub(crate) const MAX_ABOUT: usize = 100;
/// Follow-ups and tasks from one teammate in a week.
pub(crate) const MAX_REQUESTS: i64 = 1000;

/// What it does, the number of its last change, which tells whether to sync, and what became of the requests.
pub(crate) type News = (Live, i64, Vec<(String, Fate)>);

/// What the person does with sessions of another device. Each works there as it does here, and what becomes of it is
/// known once this is answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Deed {
    Delete {
        sessions: Vec<String>,
    },
    /// `role` has `all` and `frees` of `Store::make_lead`. None takes it back.
    Lead {
        session: String,
        role: Option<(bool, bool)>,
    },
    /// It asks again before it starts others.
    AsksFirst {
        session: String,
    },
    /// What waits behind a pause goes on.
    GoOn {
        session: String,
    },
    /// As `Ask::Come`, with the first words for another account of that device. None is the usual one.
    Come {
        session: String,
        account: Option<String>,
        text: String,
        choice: Choice,
    },
    /// The click for one of `Live::approvals`.
    Click {
        id: i64,
        said: Answered,
    },
}

/// The click of the person for an approval that an agent wants.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Answered {
    No,
    Yes,
    /// Also what this session wants to start from now on, but never without checks.
    Always,
}

/// How a session goes on in another one, or in itself with another account. `at` is the agent's own id of a message.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum How {
    Fork {
        agent: String,
        at: Option<String>,
    },
    Edit {
        at: String,
        choice: Choice,
    },
    /// `name` is how the text names the session.
    As {
        account: Option<String>,
        name: String,
        choice: Choice,
    },
}

/// Every question of another computer. Each one passes `check` on the side that answers, before anything there is looked at, so a
/// limit on what another device may ask belongs there.
#[derive(Serialize, Deserialize)]
pub(crate) enum Ask {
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
        /// One of `Live::accounts`, here and below. None is the usual one.
        #[serde(default)]
        account: Option<String>,
    },
    /// Another agent goes on with the work of a session, in its folder. Only for a computer that says `hands_over`.
    GoOn {
        request: String,
        session: String,
        agent: String,
        text: String,
        choice: Choice,
        #[serde(default)]
        account: Option<String>,
    },
    /// Only for a computer that `does_all`, like the next five.
    Do {
        deed: Deed,
    },
    /// Like `GoOn` it is done once for each request, and answered with the session that goes on.
    Begin {
        request: String,
        session: String,
        text: String,
        how: How,
    },
    /// Whether another account goes on with the session itself, and whether it lacks the person's own instructions.
    Moving {
        session: String,
        agent: String,
        account: Option<String>,
    },
    /// `at` is a session, or with an `agent` the folder of a new task.
    Commands {
        agent: Option<String>,
        at: String,
    },
    /// The names of the skills that have a `SKILL.md` there. `at` as in `Commands`.
    SkillFiles {
        agent: Option<String>,
        at: String,
    },
    /// The path and the text of one of them, without its front matter. Only one that the list there found.
    Skill {
        agent: Option<String>,
        at: String,
        name: String,
    },
    /// Its part of the activity log.
    Happened {
        session: String,
    },
    /// Only for a computer that `chooses`.
    Models {
        agent: String,
        #[serde(default)]
        account: Option<String>,
    },
    SessionModels {
        session: String,
    },
    /// Only for a computer that says `modes`.
    SessionModes {
        session: String,
    },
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
    /// This one goes into the running turn. Only for a session that `joins`.
    Now {
        request: String,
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
    /// Only for a computer that `shows`, like the next two.
    Background {
        session: String,
        open: Vec<String>,
    },
    EndBackground {
        session: String,
        task: String,
    },
    Branches {
        session: String,
    },
    /// Only for a computer that `compares`, like a `Scope::Against`.
    Around {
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
    /// Only for a computer that `lists_ignored`. `open` has the ignored folders whose files are wanted too.
    Ignored {
        session: String,
        open: Vec<String>,
    },
    FindFile {
        session: String,
        from: String,
        path: String,
    },
    OpenFile {
        session: String,
        path: String,
        known: Option<(SystemTime, u64)>,
    },
    /// Only for a computer that `changes_files`, like the next five. A person there clicked or pressed a key; nothing
    /// else reaches them.
    MakeFile {
        session: String,
        path: String,
        folder: bool,
    },
    MoveFile {
        session: String,
        from: String,
        to: String,
    },
    /// Only for a computer that `copies_files`.
    CopyFile {
        session: String,
        from: String,
        /// The folder it goes into, empty for that of the session.
        into: String,
    },
    TrashFile {
        session: String,
        path: String,
    },
    /// How many files lie below a folder, for the question before a folder goes to the trash.
    CountFiles {
        session: String,
        path: String,
    },
    /// Answered with nothing for a file that can hold keys, or in which the filter covers something.
    EditFile {
        session: String,
        path: String,
    },
    SaveFile {
        session: String,
        path: String,
        text: String,
        stamp: (SystemTime, u64),
    },
    /// Only for a computer that `answers`.
    Question {
        session: String,
        text: String,
        /// A person asks it beside the session, and waits longer. An older AgentMind takes it for one of an agent.
        #[serde(default)]
        aside: bool,
    },
    /// `on` is false to take it back, and `ago` is in milliseconds. Only for a computer whose `Live` has `choices`.
    Choose {
        session: String,
        pick: Pick,
        on: bool,
        ago: u64,
    },
    /// Only for a computer whose `Live` has `leads`. `by` is the session of the asking one that is a control room.
    Lead {
        session: String,
        by: String,
        act: Act,
    },
    /// One wish as it is on the device that tells it, also when it is gone. Only for a computer whose `Live`
    /// has `wish_lists`.
    Wish {
        wish: Wish,
    },
    /// The name, the project or the archive of a session there. Only for a computer whose `Live` has `marks`.
    Mark {
        mark: SessionMark,
    },
    /// The tasks that a session suggests, with the sessions that it links, and what the person does with one. `open` has the ids of those whose plan is wanted.
    /// Only for a computer whose `Live` says `suggests`.
    Suggestions {
        session: String,
        open: Vec<String>,
    },
    Suggested {
        session: String,
        id: String,
        start: bool,
    },
    /// Only for a turn that a picture of `Follow` named, and an older AgentMind names none.
    Stop {
        session: String,
        turn: String,
    },
    /// Only for a question that such a picture has open, which it is not for an AgentMind before 0.9.0 on another person's computer.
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
    /// Only for a computer whose `Live` has `coming`, like the next one. `on` is false to take it back.
    Come {
        session: String,
        on: bool,
    },
    LetGo {
        session: String,
        sure: bool,
    },
    /// Opens a shell in the folder of a session, or shows one again that is open. Only for a computer whose `Live` has a
    /// `system`. After the answer both sides go on as `shells.rs` says.
    Shell(Wanted),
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
                    Error::Cut { link, .. } if asked.known || link == Link::Offline => dropped(&asked.peer),
                    e => e,
                })
            }
        })
    }
}

/// How many steps are the same as in the picture before, and a picture that has only those after them.
type Next = (usize, Picture);

/// Also hides private keys: they span lines, but lines are cleaned one by one.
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
    let fits = |parts: &[&str]| parts.iter().map(|part| part.len()).sum::<usize>() <= MAX_ID;
    let valid = match ask {
        Ask::Live { .. }
        | Ask::Files { .. }
        | Ask::Move { .. }
        | Ask::Now { .. }
        | Ask::Models { .. }
        | Ask::Moving { .. }
        | Ask::Commands { .. }
        | Ask::SkillFiles { .. }
        | Ask::SessionModels { .. }
        | Ask::SessionModes { .. }
        | Ask::TaskModes { .. } => true,
        Ask::Skill { name, .. } => fits(&[name]),
        Ask::Follow { id }
        | Ask::Steps { message: id }
        | Ask::Pictures { message: id }
        | Ask::Context { session: id }
        | Ask::Happened { session: id }
        | Ask::SessionFiles { session: id }
        | Ask::Come { session: id, .. }
        | Ask::LetGo { session: id, .. }
        | Ask::Branches { session: id }
        | Ask::Around { session: id } => fits(&[id]),
        Ask::Work { id, from: other }
        | Ask::Output { id, step: other }
        | Ask::StepPictures { id, step: other }
        | Ask::Stop { session: id, turn: other }
        | Ask::EndBackground { session: id, task: other }
        | Ask::Permit { session: id, id: other, .. } => fits(&[id, other]),
        Ask::Answer { session, id, answer } => {
            fits(&[session, id]) && serde_json::to_string(answer).is_ok_and(|answer| answer.len() <= MAX_TEXT)
        }
        Ask::Suggested { session, id, .. } => fits(&[session, id]),
        Ask::Background { session, open } | Ask::Suggestions { session, open } | Ask::Ignored { session, open } => {
            open.len() <= MOST_OPEN && session.len() + open.iter().map(String::len).sum::<usize>() <= MAX_ID
        }
        Ask::Shell(wanted) => wanted.fits(),
        Ask::Do { deed } => match deed {
            Deed::Delete { sessions } => sessions.iter().map(String::len).sum::<usize>() <= MAX_ASK / 2,
            Deed::Come { session, text, choice, .. } => {
                choice.check()?;
                fits(&[session]) && text.len() <= MAX_TEXT
            }
            Deed::Lead { session, .. } | Deed::AsksFirst { session } | Deed::GoOn { session } => fits(&[session]),
            Deed::Click { .. } => true,
        },
        Ask::Begin { request, session, text, how } => {
            if text.len() > MAX_TEXT {
                return Err(format!("The message is too long. The limit is {MAX_TEXT} bytes.").into());
            }
            if let How::Edit { choice, .. } | How::As { choice, .. } = how {
                choice.check()?;
            }
            let other = match how {
                How::Fork { at, .. } => at.as_deref().unwrap_or_default(),
                How::Edit { at: other, .. } | How::As { name: other, .. } => other,
            };
            !request.is_empty() && request.len() <= 100 && fits(&[session, other])
        }
        Ask::Give { file } => fits(&[&file.id, &file.name]),
        Ask::Choose { session, pick, .. } => fits(&[session]) && pick.choice().check().map(|()| true)?,
        Ask::Wish { wish } => wish.is_sound(),
        Ask::Mark { mark } => mark.is_sound(),
        Ask::Lead { session, by, act } => {
            let words = match act {
                Act::Mode(mode) => mode.len(),
                Act::Model(model, effort) => model.len() + effort.as_ref().map_or(0, String::len),
                Act::Stop | Act::Archive => 0,
            };
            fits(&[session, by]) && words <= MAX_ID
        }
        Ask::FindFile { session, from, path } => fits(&[session]) && fits(&[from, path]),
        Ask::MakeFile { session, path, .. }
        | Ask::TrashFile { session, path }
        | Ask::CountFiles { session, path }
        | Ask::EditFile { session, path } => fits(&[session]) && fits(&[path]),
        Ask::MoveFile { session, from, to } => fits(&[session]) && fits(&[from, to]),
        Ask::CopyFile { session, from, into } => fits(&[session]) && fits(&[from, into]),
        Ask::SaveFile { session, path, text, .. } => {
            if text.len() as u64 > LARGEST_EDIT_THERE {
                return Err("A file to edit on another device can have 256 KB at most.".into());
            }
            fits(&[session]) && fits(&[path])
        }
        Ask::OpenFile { session, path, .. } => fits(&[session]) && fits(&[path]),
        Ask::Question { session, text, .. } => fits(&[session]) && !text.trim().is_empty() && text.len() <= MAX_TEXT,
        Ask::ChangedFiles { scope, .. } | Ask::Diff { scope, .. } => match scope {
            // They end up on a git command line.
            Scope::Commit(hash) if !is_id(hash) => return Err("That is not a commit.".into()),
            Scope::Against(name) if !is_branch(name) => return Err("That is not a branch.".into()),
            _ => true,
        },
        Ask::FollowUp { request, session: at, text, choice }
        | Ask::NewTask { request, folder: at, text, choice, .. }
        | Ask::GoOn { request, session: at, text, choice, .. } => {
            choice.check()?;
            if text.trim().is_empty() {
                return Err("The message is empty.".into());
            }
            if text.len() > MAX_TEXT {
                return Err(format!("The message is too long. The limit is {MAX_TEXT} bytes.").into());
            }
            let agent = if let Ask::NewTask { agent, .. } | Ask::GoOn { agent, .. } = ask { agent } else { "" };
            !request.is_empty() && request.len() <= 100 && fits(&[agent, at])
        }
    };
    if valid { Ok(()) } else { Err("The request is not valid.".into()) }
}

/// A person or an agent there may have written `why`, so it must not pass for a sentence of this AgentMind.
pub(crate) fn said(name: &str, why: &str) -> String {
    // Shortened once more after the filter, so that no half of a secret is left that the filter does not know.
    let why = agentmind::secrets::clean(&why.chars().take(MAX_WHY * 30).collect::<String>());
    format!("{name}: {}", agentmind_changes::visible(&why).chars().take(MAX_WHY).collect::<String>())
}

fn patience(ask: &Ask) -> Duration {
    match ask {
        Ask::Question { aside: true, .. } => ASIDE_WAIT,
        Ask::Question { .. } | Ask::Lead { .. } | Ask::Suggested { .. } | Ask::Do { .. } | Ask::Begin { .. } => {
            ANSWER_WAIT
        }
        // A gigabyte on a slow disk.
        Ask::CopyFile { .. } => ASIDE_WAIT,
        _ => MESSAGE_WAIT,
    }
}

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
