//! Questions and requests to one other computer: what its sessions do, their changes, follow-ups and new tasks.

use crate::contact::{Cut, cut, receive, send, why_closed, why_not};
use crate::exchange::last_change;
use crate::files::Opened;
use crate::{ANSWER_WAIT, ASK, Link, MESSAGE_WAIT, REFUSED, Res, Team};
use agentmind::attached::Attached;
use agentmind::live::{Live as Picture, MOST_STEPS, Now, now};
use agentmind::models::{Choice, Model};
use agentmind::modes::Modes;
use agentmind::steps::{Output, Step};
use agentmind::store::{Store, held};
use agentmind::team::Peer;
use agentmind_changes::{Diff, FileChange, Scope};
use iroh::endpoint::{Connection, SendStream, VarInt};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use tokio::sync::watch;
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
/// Ends the error of a request that may have arrived.
pub const RETRY: &str = "It is safe to try again.";
pub(crate) const ONLY_MINE: &str = "files open only for the person's own devices. Choose \"My device\" for this one there, under Devices";
const NOT_ACCEPTED: &str = "this computer does not accept requests";
/// Follow-ups and tasks from one teammate in a week.
pub(crate) const MAX_REQUESTS: i64 = 1000;

/// What one computer can do right now.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Live {
    /// Running sessions only.
    pub sessions: Vec<LiveSession>,
    /// Project folders a new task may start in.
    pub folders: Vec<String>,
    /// The name of the project in each of the folders. A computer with an older AgentMind names none.
    #[serde(default)]
    pub projects: Vec<String>,
    /// Agents installed on the computer.
    pub agents: Vec<String>,
    /// It can list the files of a project and move follow-ups in its queue. An older AgentMind cannot, and would only hang
    /// up when it is asked.
    #[serde(default)]
    pub lists_and_moves: bool,
    /// The agents whose finished sessions go on when a follow-up comes. An older AgentMind keeps it until somebody opens
    /// the session.
    #[serde(default)]
    pub goes_on: Vec<String>,
    /// Finished sessions of these agents that only the person there can go on with.
    #[serde(default)]
    pub refuses: Vec<String>,
    /// It lists models, and takes the choice of one for a new task. An older AgentMind would ignore the choice.
    #[serde(default)]
    pub chooses: bool,
    /// It tells which models a session can go on with, and takes the choice of one with a follow-up. An older AgentMind
    /// would send the words without it.
    #[serde(default)]
    pub switches: bool,
    /// It takes the choice of a mode from the computer that asks: it calls that one its own. An older AgentMind would leave
    /// the mode out.
    #[serde(default)]
    pub modes: bool,
    /// It tells what its agents do and did, step by step. An older AgentMind cannot, and would only hang up when asked.
    #[serde(default)]
    pub tells_steps: bool,
    /// It takes the files that go with a message, and shows the pictures of its own ones. An older AgentMind cannot.
    #[serde(default)]
    pub takes_files: bool,
    /// Its sessions answer questions. An older AgentMind would only hang up.
    #[serde(default)]
    pub answers: bool,
    /// The version of its AgentMind. One from before 0.2 says none.
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveSession {
    pub agent: String,
    /// The graph's node id without its `session:` prefix, as everywhere in this crate.
    pub session: String,
    /// None when the agent does not say.
    pub busy: Option<bool>,
    /// When this run of the session began, in seconds since 1970. None when the agent or an older AgentMind does not say.
    pub started_at: Option<i64>,
    /// What the session waits for the user to do.
    pub needs_you: Option<String>,
    pub can_send: bool,
    /// Why `can_send` is false, as a sentence for the user.
    pub blocked: Option<String>,
    /// Why its follow-ups wait although it is free. An older AgentMind does not say.
    #[serde(default)]
    pub paused: Option<Paused>,
    /// A follow-up can go into its running turn. Only for the person at its own computer, so it is never sent.
    #[serde(skip)]
    pub joins: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paused {
    /// `stopped`, `error` or `credit`.
    pub why: String,
    /// When there is credit again, in seconds since 1970, if the agent said it.
    pub until: Option<i64>,
}

/// The files that a session changed, and what was compared to find them.
pub struct Changed {
    pub folder: PathBuf,
    pub scope: Scope,
    pub files: Vec<FileChange>,
}

/// What a computer knows about one message beyond its text, so that the line above it can be there. Nobody stores it.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Work {
    /// The graph's id of the message there.
    pub message: String,
    pub worked: bool,
    /// The title of what it thought, for how many milliseconds, and whether there is more to read.
    pub thought: Option<(String, Option<i64>, bool)>,
    /// It was the last one of a turn, which took so many seconds.
    pub ended: bool,
    pub seconds: Option<i64>,
}

/// What the app does with requests from teammates. An `Err` must mean nothing was started.
/// Called on a thread that may block. The defaults refuse everything.
pub trait Handler: Send + Sync + 'static {
    /// Whether the person here called that computer their own too.
    fn trusts(&self, _peer: &Peer) -> bool {
        false
    }
    /// Queues a follow-up and returns its queue id. Keep the sender's id with it, so that it ends with a removal.
    fn follow_up(&self, _session: &str, _text: &str, _choice: &Choice, _sender: &Peer) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Starts a task and returns the new session id. `folder` and `agent` are ones `live` listed.
    fn new_task(&self, _agent: &str, _folder: &str, _text: &str, _choice: &Choice, _sender: &Peer) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The models that one of the agents `live` listed offers for a new task.
    fn models(&self, _agent: &str) -> Result<Vec<Model>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The models that a follow-up can choose from for one session, or why it can choose none.
    fn session_models(&self, _session: &str) -> Result<Vec<Model>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The mode of one session, and those that a follow-up can choose. Only asked for a computer that this one `trusts`.
    fn session_modes(&self, _session: &str) -> Result<Modes, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Ends one turn, by the name that a picture from `follow` gave it, and never another one.
    fn stop(&self, _session: &str, _turn: &str) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    fn live(&self) -> Live {
        Live::default()
    }
    /// The app finds the folder of one of its own sessions; a teammate never names a folder.
    fn changed_files(&self, _session: &str, _scope: &Scope) -> Result<Changed, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// `file` is one of those in `changed`, which `changed_files` returned.
    fn diff(&self, _changed: &Changed, _file: &FileChange) -> Result<Diff, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What a session or a sub-agent of this computer does, each time that changes, until the receiver is dropped. This id
    /// and those below are the graph's, and only this computer's own may be found.
    fn follow(&self, _id: &str) -> Result<watch::Receiver<Picture>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What the agent did before a message. None when its transcript is gone or was rewritten.
    fn steps(&self, _message: &str) -> Result<Option<Vec<Step>>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What came back from one step of a session or a sub-agent, by the agent's own id of it.
    fn output(&self, _id: &str, _step: &str) -> Result<Option<Output>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What a session of this computer says to a question of another session, or why it does not. Can take two minutes.
    fn answer(&self, _session: &str, _question: &str) -> Result<String, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// About a page of the messages of a session or a sub-agent, from one on.
    fn work(&self, _id: &str, _from: &str) -> Result<Vec<Work>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Whether a file that a teammate offers still has to come, or why it is not taken.
    fn wants(&self, _file: &Attached, _sender: &Peer) -> Result<bool, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Keeps such a file, for a message that comes after it.
    fn take(&self, _file: &Attached, _bytes: &[u8], _sender: &Peer) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The pictures that a person sent with a message, and None for one that is gone.
    fn pictures(&self, _message: &str) -> Result<Vec<Option<Vec<u8>>>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The files below a session's folder, like `files`. This and the next two are asked for computers that it trusts only.
    fn session_files(&self, _session: &str) -> Result<Vec<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What a text in the file `from`, or in the session when that is empty, names: the path of a file below the folder.
    fn find_file(&self, _session: &str, _from: &str, _path: &str) -> Result<Option<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    fn open_file(&self, _session: &str, _path: &str, _known: Option<(SystemTime, u64)>) -> Result<Opened, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// What became of a follow-up from this teammate, by the id that `follow_up` returned.
    fn fate(&self, _queued: &str, _sender: &Peer) -> Fate {
        Fate::Waits
    }
    /// Files in a project's folder. `folder` is one `live` listed.
    fn files(&self, _folder: &str) -> Result<Vec<String>, String> {
        Err(NOT_ACCEPTED.into())
    }
    /// Gives a follow-up from this teammate another place among its own that wait here. Both are ids that `follow_up`
    /// returned; without `before` it goes last.
    fn move_follow_up(&self, _queued: &str, _before: Option<&str>, _sender: &Peer) -> Result<(), String> {
        Err(NOT_ACCEPTED.into())
    }
    /// The requests that a teammate took and whose end the app wants to know, 100 at most.
    fn unanswered(&self, _computer: &str) -> Vec<String> {
        Vec::new()
    }
    fn ended(&self, _computer: &str, _request: &str, _fate: Fate) {}
}

impl Handler for () {}

/// What became of a follow-up on the computer that has the session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Fate {
    Waits,
    /// The agent has it.
    Sent,
    /// A sentence says why the agent does not.
    Failed(String),
    /// It is not in the queue there any more.
    Gone,
}

/// A computer's answer to `Ask::Live`: its sessions, the number of its last change, so that the teammate knows when to
/// sync, and what it knows about the requests that were asked about.
pub(crate) type News = (Live, i64, Vec<(String, Fate)>);

#[derive(Serialize, Deserialize)]
pub(crate) enum Ask {
    /// Also asks what became of these requests.
    Live { about: Vec<String> },
    ChangedFiles { session: String, scope: Scope },
    Diff { session: String, scope: Scope, path: String },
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
    Models { agent: String },
    SessionModels { session: String },
    /// Only for a computer that says `modes`.
    SessionModes { session: String },
    /// Only for a computer whose `Live` says `lists_and_moves`, like the next one.
    Files { folder: String },
    /// Both are requests of `FollowUp`.
    Move { request: String, before: Option<String> },
    /// Only for a computer that `tells_steps`, like the next three. The answers go on until the caller hangs up.
    Follow { id: String },
    Steps { message: String },
    Work { id: String, from: String },
    Output { id: String, step: String },
    /// Only for a computer that `takes_files`, like the next one. The bytes follow once it says that it wants them.
    Give { file: Attached },
    /// The answer has their sizes, and their bytes follow.
    Pictures { message: String },
    /// Only for a computer that `takes_files`, like the next two.
    SessionFiles { session: String },
    FindFile { session: String, from: String, path: String },
    /// The bytes follow the answer.
    OpenFile { session: String, path: String, known: Option<(SystemTime, u64)> },
    /// Only for a computer that `answers`.
    Question { session: String, text: String },
    /// Only for a turn that a picture of `Follow` named, and an older AgentMind names none.
    Stop { session: String, turn: String },
}

/// What became of a follow-up for another computer.
#[derive(Debug, Clone, PartialEq)]
pub enum Delivery {
    /// It is in the queue there.
    Done,
    /// That computer does not take it. A sentence says why.
    Refused(String),
    /// It never left.
    NotSent(Link),
    /// It may have arrived. Trying again with the same request is safe for a week.
    Unsure,
}

fn no_mode(name: &str) -> String {
    format!("{name} takes no mode from this device. Choose “My device” for this one there, or send it without a mode.")
}

impl Team {
    /// Asks one computer which sessions are running and where a new task could start.
    pub async fn live(&self, computer: &str) -> Res<Live> {
        self.ask(computer, &Ask::Live { about: Vec::new() }).await.map(|(live, ..): News| live)
    }

    /// Queues a follow-up on the computer that owns the session. With the same `request` it is queued only once.
    pub async fn follow_up(&self, computer: &str, request: &str, session: &str, text: &str, choice: &Choice) -> Delivery {
        let ask = Ask::FollowUp { request: request.into(), session: session.into(), text: text.into(), choice: choice.clone() };
        if let Err(e) = check(&ask) {
            return Delivery::Refused(e.to_string());
        }
        let (conn, peer) = match self.connect(computer, ASK).await {
            Ok(connected) => connected,
            Err(e) => return Delivery::NotSent(why_not(e)),
        };
        if *choice != Choice::default() {
            // An older one would leave the choice out without a word. Nothing has left yet.
            match question::<News>(&conn, &peer, &Ask::Live { about: Vec::new() }).await {
                Ok((live, ..)) if live.switches && (live.modes || choice.mode.is_none()) => {}
                Ok(_) if choice.mode.is_some() => return Delivery::Refused(no_mode(&peer.name)),
                Ok(_) => return Delivery::Refused(format!("{} has an older AgentMind that cannot change the model. Update it there, or send this without choosing one.", peer.name)),
                Err(e) => return Delivery::NotSent(why_not(e)),
            }
        }
        let answer = question::<String>(&conn, &peer, &ask).await;
        conn.close(VarInt::from_u32(0), b"");
        match answer {
            Ok(_) => Delivery::Done,
            // It hung up before it read this.
            Err(e) if e.is::<Cut>() => Delivery::NotSent(why_not(e)),
            Err(e) if e.to_string().ends_with(RETRY) => Delivery::Unsure,
            Err(e) => Delivery::Refused(e.to_string()),
        }
    }

    /// Starts a task on one computer and returns the new session id. `request` works as in `follow_up`.
    pub async fn new_task(&self, computer: &str, request: &str, agent: &str, folder: &str, text: &str, choice: &Choice) -> Res<String> {
        let live = if *choice == Choice::default() { None } else { Some(self.live(computer).await?) };
        if let Some(live) = live.filter(|live| !live.chooses || !live.modes && choice.mode.is_some()) {
            let name = self.peer(computer).await?.map_or("That computer".into(), |peer| peer.name);
            if live.chooses {
                return Err(no_mode(&name).into());
            }
            return Err(format!("{name} has an older AgentMind that cannot use the chosen model or effort. Update it there, or start the task without choosing.").into());
        }
        let (request, agent, folder, text, choice) = (request.into(), agent.into(), folder.into(), text.into(), choice.clone());
        self.ask(computer, &Ask::NewTask { request, agent, folder, text, choice }).await
    }

    /// The models that an agent on one computer offers for a new task. None from an older AgentMind.
    pub async fn models(&self, computer: &str, agent: &str) -> Res<Vec<Model>> {
        if !self.live(computer).await?.chooses {
            return Ok(Vec::new());
        }
        self.ask(computer, &Ask::Models { agent: agent.into() }).await
    }

    /// The modes of a session on one computer. None from one that takes no mode from here.
    pub async fn session_modes(&self, computer: &str, session: &str) -> Res<Modes> {
        if !self.live(computer).await?.modes {
            return Ok(Modes::default());
        }
        self.ask(computer, &Ask::SessionModes { session: session.into() }).await
    }

    /// The models that a session on one computer can go on with. An error also says why there are none.
    pub async fn session_models(&self, computer: &str, session: &str) -> Res<Vec<Model>> {
        if !self.live(computer).await?.switches {
            let name = self.peer(computer).await?.map_or("That computer".into(), |peer| peer.name);
            return Err(format!("{name} has an older AgentMind that cannot change the model.").into());
        }
        self.ask(computer, &Ask::SessionModels { session: session.into() }).await
    }

    /// Ends a turn on another computer. It counts only now, so nothing is kept for one that cannot be reached.
    pub async fn stop(&self, computer: &str, session: &str, turn: &str) -> Res<()> {
        self.ask(computer, &Ask::Stop { session: session.into(), turn: turn.into() }).await
    }

    /// The files a session changed, read on the computer that owns the session.
    pub async fn changed_files(&self, computer: &str, session: &str, scope: Scope) -> Res<Vec<FileChange>> {
        self.ask(computer, &Ask::ChangedFiles { session: session.into(), scope }).await
    }

    /// The changes in some of the files `changed_files` listed, by their `path`. They are asked for over one connection,
    /// so that the other computer finds out only once what to compare.
    pub async fn diffs(&self, computer: &str, session: &str, scope: &Scope, paths: &[&str]) -> Res<Vec<Res<Diff>>> {
        let ask = |path: &&str| Ask::Diff { session: session.into(), scope: scope.clone(), path: path.to_string() };
        let asks: Vec<Ask> = paths.iter().map(ask).collect();
        asks.iter().try_for_each(check)?;
        let (conn, peer) = self.connect(computer, ASK).await?;
        let mut diffs = Vec::new();
        for ask in &asks {
            diffs.push(question(&conn, &peer, ask).await);
        }
        conn.close(VarInt::from_u32(0), b"");
        Ok(diffs)
    }

    /// The files in a folder that `live` listed, relative to it and with forward slashes.
    pub async fn files(&self, computer: &str, folder: &str) -> Res<Vec<String>> {
        self.ask(computer, &Ask::Files { folder: folder.into() }).await
    }

    /// The files below the folder of a session there.
    pub async fn session_files(&self, computer: &str, session: &str) -> Res<Vec<String>> {
        self.ask(computer, &Ask::SessionFiles { session: session.into() }).await
    }

    /// See `Handler::find_file`.
    pub async fn find_file(&self, computer: &str, session: &str, from: &str, path: &str) -> Res<Option<String>> {
        self.ask(computer, &Ask::FindFile { session: session.into(), from: from.into(), path: path.into() }).await
    }

    /// Moves a follow-up that waits on the other computer: before another one from here, or behind them all. Both are named
    /// by their requests. Doing it twice changes nothing.
    pub async fn move_follow_up(&self, computer: &str, request: &str, before: Option<&str>) -> Res<()> {
        self.ask(computer, &Ask::Move { request: request.into(), before: before.map(String::from) }).await
    }

    /// Tells what an agent on another computer does, each time that changes, until the connection ends or this is dropped.
    pub async fn follow_page(&self, computer: &str, id: &str, tell: impl Fn(Picture)) -> Res<()> {
        let ask = Ask::Follow { id: id.into() };
        check(&ask)?;
        let (conn, peer) = self.connect(computer, ASK).await?;
        let (mut tx, mut rx) = conn.open_bi().await?;
        send(&mut tx, &clean(&ask)?).await?;
        let mut steps: Vec<Now> = Vec::new();
        loop {
            let next: Result<Next, String> = match receive(&mut rx, MAX_PICTURE, ANY_TIME).await {
                Ok(next) => next,
                Err(_) => return Err(cut(why_closed(&conn, &peer), &peer.name)),
            };
            let (same, new) = next.map_err(|e| said(&peer.name, &e))?;
            let mut live = tokio::task::spawn_blocking(move || new.checked(now())).await?;
            steps.truncate(same);
            steps.append(&mut live.steps);
            steps.truncate(MOST_STEPS);
            live.steps = steps.clone();
            tell(live);
            sleep(PACE / 2).await; // Nobody can keep this computer busy with more.
        }
    }

    /// What the agent did before a message on another computer, whose id there this is.
    pub async fn steps(&self, computer: &str, message: &str) -> Res<Option<Vec<Step>>> {
        self.ask(computer, &Ask::Steps { message: message.into() }).await
    }

    /// What came back from one step of a session or a sub-agent there.
    pub async fn output(&self, computer: &str, id: &str, step: &str) -> Res<Option<Output>> {
        let output: Option<Output> = self.ask(computer, &Ask::Output { id: id.into(), step: step.into() }).await?;
        Ok(tokio::task::spawn_blocking(|| output.map(Output::checked)).await?)
    }

    /// What a session there says to a question of a session here. Can take two minutes.
    pub async fn ask_session(&self, computer: &str, session: &str, question: &str) -> Res<String> {
        if !self.live(computer).await?.answers {
            let name = self.peer(computer).await?.map_or("That computer".into(), |peer| peer.name);
            return Err(format!("{name} has an older AgentMind whose sessions answer no questions.").into());
        }
        self.ask(computer, &Ask::Question { session: session.into(), text: question.into() }).await
    }

    /// About a page of the messages of a session or a sub-agent there, from one on.
    pub async fn work(&self, computer: &str, id: &str, from: &str) -> Res<Vec<Work>> {
        self.ask(computer, &Ask::Work { id: id.into(), from: from.into() }).await
    }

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
                Ok(()) if let Ask::Follow { id } = ask => return self.tell_pictures(conn, &mut tx, id).await,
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
                Ok(()) if matches!(ask, Ask::FollowUp { .. } | Ask::NewTask { .. }) => self.carry_out(ask, peer).await?.map(Value::from),
                Ok(()) => {
                    let (handler, store) = (self.handler.clone(), self.store.clone());
                    let mut last = listed.take();
                    let looked_up = tokio::task::spawn_blocking(move || (look_up(&*handler, &store, &peer, ask, &mut last), last)).await;
                    let (answer, last) = looked_up.unwrap_or_else(|_| (Err("there was an unexpected problem in AgentMind there".into()), None));
                    listed = last;
                    answer
                }
            };
            send(&mut tx, &clean(&answer)?).await?;
        }
        Ok(())
    }

    /// Sends each new picture of what an agent does, and nothing while nothing changes. A removal closes the connection.
    async fn tell_pictures(&self, conn: &Connection, tx: &mut SendStream, id: String) -> Res<()> {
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
            let next = tokio::task::spawn_blocking(move || {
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
        let (Ask::FollowUp { request, .. } | Ask::NewTask { request, .. }) = &ask else { return Err("not a message".into()) };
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
                return Ok(Err("this was received earlier but may not have finished. Check there before sending it again".into()));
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
type Listed = Option<(String, Scope, Changed)>;

/// Answers what only reads. Nothing here needs to be remembered for a retry. `listed` lives as long as the connection.
fn look_up(handler: &dyn Handler, store: &Mutex<Store>, peer: &Peer, ask: Ask, listed: &mut Listed) -> Result<Value, String> {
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
            let news: News = (Live { lists_and_moves: true, tells_steps: true, answers: true, refuses, modes: mine && live.modes, ..live }, last.map_err(|e| e.to_string())?, fates.collect());
            serde_json::to_value(news)
        }
        Ask::Models { agent } if !handler.live().agents.contains(&agent) => return Err("that agent is not available there".into()),
        Ask::Models { agent } => serde_json::to_value(handler.models(&agent)?),
        Ask::SessionModels { session } => serde_json::to_value(handler.session_models(&session)?),
        Ask::SessionModes { .. } if !handler.trusts(peer) => return Err(NOT_ACCEPTED.into()),
        Ask::SessionModes { session } => serde_json::to_value(handler.session_modes(&session)?),
        Ask::Stop { session, turn } => serde_json::to_value(handler.stop(&session, &turn)?),
        Ask::ChangedFiles { session, scope } => serde_json::to_value(handler.changed_files(&session, &scope)?.files),
        Ask::Diff { session, scope, path } => {
            let changed = match listed.take() {
                Some((of, within, changed)) if of == session && within == scope => changed,
                _ => handler.changed_files(&session, &scope)?,
            };
            let (.., changed) = listed.insert((session, scope, changed));
            let file = changed.files.iter().find(|f| f.path == path).ok_or("that file has no changes in this session")?;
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
            let queued = |request: &str| held(store).reply(&peer.id, request).ok().flatten().filter(|queued| !queued.is_empty());
            let moved = queued(&request).ok_or("it does not know this follow-up")?;
            let before = before.map(|before| queued(&before).ok_or("it does not know this follow-up")).transpose()?;
            serde_json::to_value(handler.move_follow_up(&moved, before.as_deref(), peer)?)
        }
        Ask::Steps { message } => serde_json::to_value(handler.steps(&message)?),
        Ask::Work { id, from } => serde_json::to_value(handler.work(&id, &from)?),
        Ask::Output { id, step } => serde_json::to_value(handler.output(&id, &step)?),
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
        Ask::Live { .. } | Ask::Files { .. } | Ask::Move { .. } | Ask::Models { .. } | Ask::SessionModels { .. } | Ask::SessionModes { .. } => return Ok(()),
        Ask::Follow { id } | Ask::Steps { message: id } | Ask::Pictures { message: id } if id.len() <= MAX_ID => return Ok(()),
        Ask::Work { id, from: other } | Ask::Output { id, step: other } | Ask::Stop { session: id, turn: other } if id.len() + other.len() <= MAX_ID => return Ok(()),
        Ask::Give { file } if file.id.len() + file.name.len() <= MAX_ID => return Ok(()),
        Ask::SessionFiles { session } if session.len() <= MAX_ID => return Ok(()),
        Ask::FindFile { session, from, path } if session.len() <= MAX_ID && from.len() + path.len() <= MAX_ID => return Ok(()),
        Ask::OpenFile { session, path, .. } if session.len() <= MAX_ID && path.len() <= MAX_ID => return Ok(()),
        Ask::Question { session, text } if session.len() <= MAX_ID && !text.trim().is_empty() && text.len() <= MAX_TEXT => return Ok(()),
        Ask::SessionFiles { .. } | Ask::FindFile { .. } | Ask::OpenFile { .. } | Ask::Give { .. } | Ask::Pictures { .. } | Ask::Follow { .. } | Ask::Steps { .. } | Ask::Work { .. } | Ask::Output { .. } | Ask::Question { .. } | Ask::Stop { .. } => return Err("The request is not valid.".into()),
        Ask::ChangedFiles { scope, .. } | Ask::Diff { scope, .. } => {
            // The hash ends up on a git command line.
            return match scope {
                Scope::Commit(hash) if !(4..=64).contains(&hash.len()) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) => {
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
        (Err(_), Link::Offline) => Err(format!("The connection to {name} dropped before it answered. {RETRY}").into()),
        (Err(_), link) => Err(cut(link, name)),
    }
}
