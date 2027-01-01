//! What the program tells is in `now.rs`.

use super::now::{Note, Now};
use crate::accounts;
use crate::agents::{QUICK, SLOW, collect, note_commands, read};
use crate::claude::{ASKS, MODE, refused, wake};
use crate::delivery::{Sent, UNSURE};
use crate::line::{Line, Timed};
use crate::pipe::Pipe;
use crate::runs::{self, RUN};
use crate::{Agent, Blocked, Command, Error, LiveSession, Res, What, cut_off, free, signal};
use agentmind::live::{Answer, now};
use agentmind::models::Choice;
use agentmind::modes::BYPASS;
use agentmind::secrets::clean;
use agentmind::store::{Store, clip, held};
use agentmind::team::NOT_TYPED;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(5 * 60);
/// The same while the person can still allow what auto mode blocked: only the program knows it.
const DECIDES: Duration = Duration::from_secs(60 * 60);
/// After that the program is ended.
const STOPS: Duration = Duration::from_secs(10);
/// The reason can come after a program ended.
const REASON: Duration = Duration::from_secs(3);
/// Only where nothing went to the program: `claude::go_on` starts it again on that.
pub(crate) const ENDED: &str = "Claude Code ended a moment ago, so nothing was sent. Send this again.";
/// Tells the add-on that AgentMind itself runs this session, so that it takes no follow-ups there.
const OURS: &str = "AGENTMIND_LINE";
const STATES: &str = "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS";

#[derive(Clone, Copy)]
pub enum Opens<'a> {
    New,
    /// By its id or its transcript, see `accounts::named`.
    Old(&'a str),
    Copy(&'a str),
}

#[derive(Clone, PartialEq, Default)]
pub struct Rights {
    /// See `claude::settings`.
    pub reader: Option<String>,
    /// Without checks, because the person chose that.
    pub free: bool,
    /// With another account, because the person said yes.
    pub switched: bool,
    pub own: Option<PathBuf>,
}

pub struct Session {
    pub id: String,
    pub rights: Rights,
    pipe: Pipe,
    data: PathBuf,
    key: String,
    cwd: String,
    started_at: i64,
    now: Mutex<Now>,
    news: Condvar,
    waiting: Mutex<HashMap<String, Sender<Result<Value, String>>>>,
}

/// Of a message to the model.
pub(crate) fn content(text: &str, pictures: &[Sent]) -> Value {
    if pictures.is_empty() {
        return json!(text); // As a list a command is no command.
    }
    let picture = |(kind, data): &Sent| json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } });
    std::iter::once(json!({ "type": "text", "text": text })).chain(pictures.iter().map(picture)).collect()
}

impl Session {
    /// `options` are those of the person. Can take half a minute.
    pub fn open(
        data: &Path,
        folder: &Path,
        id: &str,
        opens: Opens,
        rights: Rights,
        options: &[String],
    ) -> Res<Arc<Self>> {
        let (mut errors, key) = (None, runs::fresh()?);
        let setup = |command: &mut std::process::Command| {
            command.env(RUN, &key);
            command.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
            command.args(["--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool", "stdio"]);
            match opens {
                Opens::New => command.args(["--session-id", id]),
                Opens::Old(name) => command.args(["--resume", name]),
                Opens::Copy(from) => command.args(["--resume", from, "--fork-session", "--session-id", id]),
            };
            if rights.switched {
                command.arg("--allow-account-switch");
            }
            command.args(options).current_dir(folder).stderr(Stdio::piped()).env(OURS, "1").env(STATES, "1");
            accounts::enter(command, Agent::Claude, rights.own.as_deref());
            Ok(())
        };
        let (pipe, output) = Pipe::open("claude", &setup, |child| errors = child.stderr.take())?;
        let started_at = now();
        let session = Arc::new(Self {
            id: id.into(),
            now: Mutex::new(Now::new(format!("line-{started_at}"), rights.switched)),
            rights,
            pipe,
            data: data.into(),
            key,
            cwd: folder.to_string_lossy().into_owned(),
            started_at,
            news: Condvar::new(),
            waiting: Mutex::default(),
        });
        let (reader, errors) = (session.clone(), read(errors));
        std::thread::spawn(move || {
            reader.pipe.read(output, |row| reader.hear(&row));
            let errors = collect(errors);
            // A program that stopped to talk is of no use.
            reader.pipe.close();
            {
                let mut now = held(&reader.now);
                now.errors.push_str(&errors);
                // One that was cut off keeps its note, and goes on.
                now.lost(reader.pipe.code());
            }
            held(&reader.waiting).clear();
            let _ = std::fs::remove_file(signal(&reader.data, &reader.id, "state")); // The engine sees that too.
            reader.news.notify_all();
        });
        let said = session.ask(json!({ "subtype": "initialize" }), SLOW).map_err(|why| {
            session.close();
            session.why(why)
        })?;
        held(&session.now).begins(&said);
        let listed = held(&session.now).listed();
        if let Err(e) = note_commands(data, id, &listed) {
            eprintln!("agentmind: the commands of a session were not noted: {e}");
        }
        Ok(session)
    }

    fn hear(&self, row: &Value) {
        if row["type"] == "control_response" {
            let answer = &row["response"];
            // Our own answers come back too.
            if let Some(asker) = answer["request_id"].as_str().and_then(|id| held(&self.waiting).remove(id)) {
                let refused = answer["error"].as_str().map(String::from);
                let _ = asker.send(refused.map_or_else(|| Ok(answer["response"].clone()), Err));
            }
            return;
        }
        let mut now = held(&self.now);
        if row["type"] == "result"
            && let Some(errors) = row["errors"].as_array()
        {
            // The reason why it does not begin at all.
            now.errors = errors.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
        }
        let before = (now.turn.is_some(), now.asks(), now.answered);
        if let Some(answer) = now.hear(row) {
            self.pipe.write(&answer);
        }
        // Not only once it is idle: what waits in it can begin before that.
        if row["type"] == "result" || now.turn.is_none() {
            self.take_back(&mut now);
        }
        if std::mem::take(&mut now.relisted)
            && let Err(e) = note_commands(&self.data, &self.id, &now.listed())
        {
            eprintln!("agentmind: the commands of a session were not noted: {e}");
        }
        let after = (now.turn.is_some(), now.asks(), now.answered);
        if before != after {
            if !after.0 {
                cut_off::over(&self.data, Agent::Claude, &self.id);
            } else if !now.stops {
                cut_off::runs(&self.data, Agent::Claude, &self.id, after.2);
            }
        }
        drop(now);
        if (before.0, before.1) != (after.0, after.1) {
            wake(&self.data, &self.id);
        }
        self.news.notify_all();
    }

    /// An error is Claude Code's reason, or empty when there is none.
    fn ask(&self, request: Value, limit: Duration) -> Result<Value, String> {
        let (tell, told) = channel();
        let id = self.request(request, Some(tell)).ok_or_else(String::new)?;
        self.answer(&id, &told, limit)
    }

    fn answer(&self, id: &str, told: &Receiver<Result<Value, String>>, limit: Duration) -> Result<Value, String> {
        let answer = told.recv_timeout(limit);
        held(&self.waiting).remove(id);
        answer.unwrap_or_else(|e| {
            Err(if e == RecvTimeoutError::Timeout { "It did not answer.".into() } else { String::new() })
        })
    }

    fn request(&self, request: Value, tell: Option<Sender<Result<Value, String>>>) -> Option<String> {
        let id = crate::local::uuid().ok()?;
        if let Some(tell) = tell {
            held(&self.waiting).insert(id.clone(), tell);
        }
        self.pipe.write(&json!({ "type": "control_request", "request_id": id, "request": request })).then_some(id)
    }

    fn why(&self, why: String) -> Error {
        let now = self.wait(if why.is_empty() { REASON } else { Duration::ZERO }, |now| now.gone);
        let words = if why.is_empty() { now.errors.trim() } else { &why };
        if words.contains("This session was started with") {
            return Error::OtherAccount;
        }
        if let Some(why) = refused(words) {
            return why.into();
        }
        if words.contains("--allow-account-switch") {
            return "Update Claude Code to go on with a session of another account.".into(); // It does not know the option.
        }
        let words = if words.is_empty() { "It ended without a word." } else { words };
        // It can name who is signed in.
        let hidden = |word: &str| if word.contains('@') { "[address]" } else { word }.to_string();
        let words = words.split_whitespace().map(hidden).collect::<Vec<_>>().join(" ");
        format!("Claude Code did not take this: {}", clip(&clean(&words), 300)).into()
    }

    fn wait(&self, limit: Duration, mut done: impl FnMut(&mut Now) -> bool) -> MutexGuard<'_, Now> {
        self.news.wait_timeout_while(held(&self.now), limit, |now| !done(now)).unwrap_or_else(|e| e.into_inner()).0
    }

    pub fn choose(&self, choice: &Choice) -> Res<()> {
        let model = choice.model.as_ref().map(|model| json!({ "subtype": "set_model", "model": model }));
        let effort = choice
            .effort
            .as_ref()
            .map(|effort| json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": effort } }));
        let mode = choice.mode.as_deref().map(sets);
        for change in [model, effort, mode].into_iter().flatten() {
            let mode = change["mode"].as_str().map(String::from);
            // Claude Code itself takes up to 15 seconds to check a model (code.claude.com/docs/en/errors).
            self.ask(change, SLOW).map_err(|why| -> Error {
                if why.is_empty() {
                    return ENDED.into(); // It could not be asked.
                }
                format!("Claude Code did not take this choice. {}", clip(&clean(&why), 300)).into()
            })?;
            if mode.is_some() {
                let mut now = held(&self.now);
                (now.free, now.checked) = (false, mode.as_deref() != Some(BYPASS));
                now.mode = mode;
            }
        }
        Ok(())
    }

    /// `into` puts the words into the turn that runs, after its present step. An error says that Claude Code does not
    /// have them, or that nobody knows. It knows them by the id from `key`, also in a program that comes later, so they
    /// never arrive twice.
    pub fn say(&self, text: &str, pictures: &[Sent], key: &str, into: bool) -> Res<()> {
        let id = id(key);
        let content = content(text, pictures);
        let mut row = json!({ "type": "user", "message": { "role": "user", "content": content }, "parent_tool_use_id": null, "uuid": id });
        if into {
            row["priority"] = "next".into();
        }
        {
            let mut now = held(&self.now);
            if into && now.lent.is_some() && text.starts_with(NOT_TYPED) {
                return Err(Error::Later);
            }
            now.prompted(&id, key, text);
            now.last = Instant::now();
            if !self.pipe.write(&row) {
                return Err(ENDED.into());
            }
        }
        if into {
            return Ok(()); // It is read after the present step, which can take minutes.
        }
        let now = self.wait(QUICK, |now| now.gone || !now.waits(&id));
        if now.gone && now.waits(&id) { Err(UNSURE.into()) } else { Ok(()) }
    }

    /// For the turn that runs and all after it. `clicked` is when the person chose it, and None for an agent. False where
    /// the next message of the person has to bring it: this program works on somebody else's words.
    pub fn turn_to(&self, mode: &str, clicked: Option<Instant>) -> Res<bool> {
        if self.rights.reader.is_some() {
            return self.lend(mode, clicked.ok_or("It works on somebody else's words.")?).map(|()| false);
        }
        if mode == BYPASS && !self.rights.free {
            free::note(&self.data, &self.id, true)?;
            self.give(&held(&self.now).freed())?;
            return Ok(true);
        }
        self.choose(&Choice { mode: Some(mode.into()), ..Choice::default() })?;
        free::note(&self.data, &self.id, mode == BYPASS).map(|()| true)
    }

    /// Only for the turn that the person saw when they clicked (ADR 0016).
    fn lend(&self, mode: &str, clicked: Instant) -> Res<()> {
        let (tell, told) = channel();
        let asked = {
            let mut now = held(&self.now);
            if now.turn.is_none() || now.began > clicked {
                return Ok(());
            }
            let before = now.mode.clone().unwrap_or(ASKS.into());
            now.lent.get_or_insert(before);
            if mode == BYPASS {
                return self.give(&now.freed());
            }
            // Still under the lock, so that `take_back` comes after it.
            self.request(sets(mode), Some(tell)).ok_or(ENDED)?
        };
        self.answer(&asked, &told, SLOW)
            .map_err(|why| format!("Claude Code did not take this mode. {}", clip(&clean(&why), 300)))?;
        let mut now = held(&self.now);
        if now.lent.is_some() {
            (now.free, now.mode) = (false, Some(mode.into()));
            if std::mem::take(&mut now.stays) {
                free::note(&self.data, &self.id, false)?;
            }
        }
        Ok(())
    }

    fn take_back(&self, now: &mut Now) {
        let Some(before) = now.lent.take() else { return };
        now.free = false;
        self.request(sets(&before), None);
        // Newer than its last prompt, as in `close`.
        if std::mem::take(&mut now.stays)
            && let Err(e) = free::note(&self.data, &self.id, true)
        {
            eprintln!("agentmind: the mode of a session was not noted: {e}");
        }
        now.mode = Some(before.clone());
        now.before = Some(before);
    }

    fn give(&self, answers: &[Value]) -> Res<()> {
        if answers.iter().all(|given| self.pipe.write(given)) { Ok(()) } else { Err(ENDED.into()) }
    }

    /// Whether the turn that runs has a mode only for itself.
    pub fn lent(&self) -> bool {
        held(&self.now).lent.is_some()
    }

    /// Whether a mode that the person chooses now would hold only until the turn ends.
    pub fn lends(&self) -> bool {
        self.rights.reader.is_some() && held(&self.now).turn.is_some()
    }

    /// The mode for whatever comes next, once a turn had another for itself.
    pub fn before(&self) -> Option<String> {
        held(&self.now).before.clone()
    }

    /// The person wrote into a turn that has the mode without checks for itself, so their next words go in it too.
    pub fn stays_free(&self) {
        let mut now = held(&self.now);
        now.stays = now.lent.is_some();
    }

    /// Not for a turn that has it only for itself: the words of others wait for its end.
    pub fn free(&self) -> bool {
        let now = held(&self.now);
        now.free && now.lent.is_none() || self.rights.free && !now.checked
    }

    pub fn mode(&self) -> Option<String> {
        held(&self.now).mode.clone()
    }

    pub fn end_task(&self, task: &str) -> Res<()> {
        let end = json!({ "subtype": "stop_task", "task_id": task });
        self.ask(end, QUICK)
            .map(drop)
            .map_err(|why| format!("Claude Code did not end this. {}", clip(&clean(&why), 300)).trim_end().into())
    }

    /// Commands or agents go on behind the turn, and would end with the program.
    pub fn works_behind(&self) -> bool {
        held(&self.now).background
    }

    pub fn busy(&self) -> bool {
        held(&self.now).busy()
    }

    /// The person writes to it, so it rests from now on.
    pub fn awaits(&self) {
        let mut now = held(&self.now);
        if !now.busy() {
            now.last = Instant::now();
        }
    }

    pub fn unused(&self) -> bool {
        held(&self.now).unused()
    }

    pub fn notes(&self) -> Vec<Note> {
        std::mem::take(&mut held(&self.now).notes)
    }

    pub fn pid(&self) -> Option<u64> {
        held(&self.now).pid
    }

    /// Whether this process is its program, by what the program says itself: what npm installs is a script around it.
    pub fn is(&self, pid: u64) -> bool {
        held(&self.now).pid.is_none_or(|own| own == pid)
    }
}

impl Line for Session {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn run(&self) -> (&Path, &str) {
        (&self.data, &self.key)
    }

    fn live(&self) -> LiveSession {
        let now = held(&self.now);
        let needs_you = now.asks().map(|question| {
            if question { "It asked you a question." } else { "It needs your permission to continue." }.into()
        });
        LiveSession {
            agent: Agent::Claude,
            session: self.id.clone(),
            cwd: self.cwd.clone(),
            busy: Some(now.busy()),
            started_at: Some(self.started_at),
            needs_you,
            can_send: true,
            blocked: None::<Blocked>,
            joins: true,
        }
    }

    fn stop(&self, turn: &str) -> Res<bool> {
        let runs = |now: &Now| now.turn.as_deref() == Some(turn);
        {
            let mut now = held(&self.now);
            if !runs(&now) {
                return Ok(false);
            }
            now.stops = true;
            cut_off::over(&self.data, Agent::Claude, &self.id);
        }
        let (tell, told) = channel();
        // Else a follow-up that waits for the next step would begin a turn of its own.
        self.request(json!({ "subtype": "interrupt", "cancel_queued": true }), Some(tell));
        let ended = {
            let now = self.wait(STOPS, |now| !runs(now));
            !runs(&now)
        };
        if let Ok(Ok(answer)) = told.try_recv() {
            let mut now = held(&self.now);
            for id in answer["cancelled"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                now.back(id);
            }
        }
        if !ended {
            held(&self.now).notes.push(Note::Log(What::Forced, String::new()));
        }
        // A command in the background goes on as in Claude Code itself. Else nobody needs the program any more.
        let keeps = ended && held(&self.now).background;
        if keeps || self.close() { Ok(true) } else { Err("Claude Code does not end. End its program yourself.".into()) }
    }

    fn behind(&self) -> Vec<String> {
        held(&self.now).behind.clone()
    }

    fn permit(&self, id: &str, answer: &Answer) -> Res<()> {
        let given = held(&self.now).permitted(id, answer);
        let given = given.ok_or("This was answered already, or it is no longer asked.")?;
        if self.pipe.write(&given) { Ok(()) } else { Err(ENDED.into()) }
    }

    fn join(&self) -> (Vec<Timed>, Receiver<Timed>) {
        let mut now = held(&self.now);
        let (mut so_far, news) = now.heard.join();
        if now.turn.is_none() {
            so_far.extend(now.blocked.clone().map(|blocked| (blocked, self::now())));
        }
        (so_far, news)
    }

    fn commands(&self) -> Vec<Command> {
        held(&self.now).commands.clone()
    }

    fn settle(&self, store: &Store) -> Res<()> {
        super::settle(store, self)
    }

    fn rests(&self) -> bool {
        let now = held(&self.now);
        !now.busy() && !now.background && now.last.elapsed() > if now.blocked.is_some() { DECIDES } else { IDLE }
    }

    fn gives_up(&self, limit: Duration) {
        {
            let mut now = held(&self.now);
            if !now.silent(limit) {
                return;
            }
            now.stops = true;
            let unread = now.unread();
            now.notes.push(Note::Silent(unread));
        }
        cut_off::over(&self.data, Agent::Claude, &self.id);
        self.close();
    }

    fn gone(&self) -> bool {
        held(&self.now).gone
    }

    fn close(&self) -> bool {
        let free = {
            let now = held(&self.now);
            now.free && (now.lent.is_none() || now.stays)
        };
        if free && let Err(e) = free::note(&self.data, &self.id, true) {
            // Newer than its last prompt, so the next start knows it.
            eprintln!("agentmind: the mode of a session was not noted: {e}");
        }
        let ended = self.pipe.close();
        drop(self.wait(REASON, |now| now.gone)); // Until its last rows are read.
        ended
    }
}

fn sets(mode: &str) -> Value {
    json!({ "subtype": "set_permission_mode", "mode": mode })
}

pub fn in_mode(mode: &str) -> [String; 2] {
    [MODE.into(), mode.into()]
}

/// The key of a follow-up, which is random, in the form in which Claude Code names a message.
fn id(key: &str) -> String {
    let part = |from: usize, to: usize| key.get(from..to).unwrap_or_default();
    format!("{}-{}-{}-{}-{}", part(0, 8), part(8, 12), part(12, 16), part(16, 20), part(20, 32))
}
