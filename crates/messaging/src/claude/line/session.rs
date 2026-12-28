//! One Claude Code session that a program of AgentMind runs: how it opens, what it is asked, and how it ends. What it tells
//! meanwhile is in `now.rs`.

use super::now::{Note, Now};
use crate::accounts;
use crate::agents::{QUICK, SLOW, collect, read};
use crate::claude::{MODE, refused, wake};
use crate::delivery::{Sent, UNSURE};
use crate::line::{Line, Timed};
use crate::pipe::Pipe;
use crate::{Agent, Blocked, Command, Error, LiveSession, Res, What, cut_off, free, signal};
use agentmind::live::{Answer, now};
use agentmind::models::Choice;
use agentmind::modes::BYPASS;
use agentmind::secrets::clean;
use agentmind::store::{Store, clip, held};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// How long a program is kept after its last turn, for the next follow-up.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// How long a stop waits for the end of the turn. After that the program is ended.
const STOPS: Duration = Duration::from_secs(10);
/// How long the reason may take to come after a program ended.
const REASON: Duration = Duration::from_secs(3);
const ENDED: &str = "Claude Code ended a moment ago, so nothing was sent. Send this again.";
/// Tells the add-on that AgentMind itself runs this session, so that it takes no follow-ups there.
const OURS: &str = "AGENTMIND_LINE";
/// With this, Claude Code says when a turn begins and ends.
const STATES: &str = "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS";

/// What a program begins with.
#[derive(Clone, Copy)]
pub enum Opens<'a> {
    New,
    Old,
    /// A new session that knows what this one does. Of another account it is named by its transcript.
    Copy(&'a str),
}

/// What a program is started with, and keeps until it ends.
#[derive(Clone, PartialEq, Default)]
pub struct Rights {
    /// Whose pictures and files it reads without a question, see `claude::settings`.
    pub reader: Option<String>,
    /// It may work without checks, because the person chose that.
    pub free: bool,
    /// It may go on with another account, because the person said yes.
    pub switched: bool,
    /// The folder of its account, when the person added that one.
    pub own: Option<PathBuf>,
}

pub struct Session {
    pub id: String,
    pub rights: Rights,
    pipe: Pipe,
    data: PathBuf,
    cwd: String,
    started_at: i64,
    now: Mutex<Now>,
    /// Wakes those who wait for something in `now`.
    news: Condvar,
    /// The questions that Claude Code has not answered.
    waiting: Mutex<HashMap<String, Sender<Result<Value, String>>>>,
}

impl Session {
    /// Starts the program, and in it a session in `folder`. `options` are those of the person. Can take half a minute.
    pub fn open(
        data: &Path,
        folder: &Path,
        id: &str,
        opens: Opens,
        rights: Rights,
        options: &[String],
    ) -> Res<Arc<Self>> {
        let mut errors = None;
        let setup = |command: &mut std::process::Command| {
            command.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
            command.args(["--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool", "stdio"]);
            match opens {
                Opens::New => command.args(["--session-id", id]),
                Opens::Old => command.args(["--resume", id]),
                Opens::Copy(from) => command.args(["--resume", from, "--fork-session", "--session-id", id]),
            };
            // A copy needs no such word.
            if rights.switched && !matches!(opens, Opens::Copy(_)) {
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

    /// Asks Claude Code for something and waits for its answer. An error is its reason, or empty when there is none.
    fn ask(&self, request: Value, limit: Duration) -> Result<Value, String> {
        let (tell, told) = channel();
        let id = self.request(request, Some(tell)).ok_or_else(String::new)?;
        let answer = told.recv_timeout(limit);
        held(&self.waiting).remove(&id);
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

    /// Why Claude Code did not begin.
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

    /// Waits until `done` says so, or the time is over.
    fn wait(&self, limit: Duration, mut done: impl FnMut(&mut Now) -> bool) -> MutexGuard<'_, Now> {
        self.news.wait_timeout_while(held(&self.now), limit, |now| !done(now)).unwrap_or_else(|e| e.into_inner()).0
    }

    /// Takes over a model, a strength and a mode.
    pub fn choose(&self, choice: &Choice) -> Res<()> {
        let model = choice.model.as_ref().map(|model| json!({ "subtype": "set_model", "model": model }));
        let effort = choice
            .effort
            .as_ref()
            .map(|effort| json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": effort } }));
        let mode = choice.mode.as_ref().map(|mode| json!({ "subtype": "set_permission_mode", "mode": mode }));
        for change in [model, effort, mode].into_iter().flatten() {
            let mode = change["mode"].as_str().map(String::from);
            self.ask(change, QUICK).map_err(|why| {
                format!("Claude Code did not take this choice, so nothing was sent. {}", clip(&clean(&why), 300))
            })?;
            if mode.is_some() {
                held(&self.now).mode = mode;
            }
        }
        Ok(())
    }

    /// Gives Claude Code words of a person. `into` puts them into the turn that runs, after its present step. An error says
    /// that it does not have them, or that nobody knows. `key` makes sure that the same words never arrive twice: Claude
    /// Code knows them by their id, also in a program that comes later.
    pub fn say(&self, text: &str, pictures: &[Sent], key: &str, into: bool) -> Res<()> {
        let id = id(key);
        let mut content = vec![json!({ "type": "text", "text": text })];
        content.extend(pictures.iter().map(
            |(kind, data)| json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } }),
        ));
        // As a list a command is no command.
        let content = if pictures.is_empty() { json!(text) } else { json!(content) };
        let mut row = json!({ "type": "user", "message": { "role": "user", "content": content }, "parent_tool_use_id": null, "uuid": id });
        if into {
            row["priority"] = "next".into();
        }
        {
            let mut now = held(&self.now);
            now.prompted(&id, key, text);
            now.last = std::time::Instant::now();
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

    /// Another mode for the turn that runs and all after it.
    pub fn turn_to(&self, mode: &str) -> Res<()> {
        if self.rights.reader.is_some() {
            return Err("It works on somebody else's words.".into());
        }
        if mode == BYPASS && !self.rights.free {
            free::note(&self.data, &self.id, true)?;
            let given = held(&self.now).freed();
            return if given.iter().all(|given| self.pipe.write(given)) { Ok(()) } else { Err(ENDED.into()) };
        }
        self.choose(&Choice { mode: Some(mode.into()), ..Choice::default() })?;
        held(&self.now).free = false;
        free::note(&self.data, &self.id, mode == BYPASS)
    }

    /// Whether it works without checks, also when its program did not begin so.
    pub fn free(&self) -> bool {
        self.rights.free || held(&self.now).free
    }

    pub fn mode(&self) -> Option<String> {
        held(&self.now).mode.clone()
    }

    /// Ends a command that goes on in the background.
    pub fn end_task(&self, task: &str) -> Res<()> {
        let end = json!({ "subtype": "stop_task", "task_id": task });
        self.ask(end, QUICK)
            .map(drop)
            .map_err(|why| format!("Claude Code did not end this. {}", clip(&clean(&why), 300)).trim_end().into())
    }

    /// Whether commands or agents go on behind the turn, which would end with the program.
    pub fn works_behind(&self) -> bool {
        held(&self.now).background
    }

    pub fn busy(&self) -> bool {
        held(&self.now).busy()
    }

    pub fn notes(&self) -> Vec<Note> {
        std::mem::take(&mut held(&self.now).notes)
    }

    /// Ends the program when Claude Code waits for its server and heard nothing for so long. The turn has failed then.
    pub fn gives_up(&self, limit: Duration) {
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
        held(&self.now).heard.join()
    }

    fn commands(&self) -> Vec<Command> {
        held(&self.now).commands.clone()
    }

    fn settle(&self, store: &Store) -> Res<()> {
        super::settle(store, self)
    }

    fn rests(&self) -> bool {
        let now = held(&self.now);
        !now.busy() && !now.background && now.last.elapsed() > IDLE
    }

    fn gone(&self) -> bool {
        held(&self.now).gone
    }

    fn close(&self) -> bool {
        if held(&self.now).free
            && let Err(e) = free::note(&self.data, &self.id, true)
        {
            // Newer than its last prompt, so the next start knows it.
            eprintln!("agentmind: the mode of a session was not noted: {e}");
        }
        let ended = self.pipe.close();
        drop(self.wait(REASON, |now| now.gone)); // Until its last rows are read.
        ended
    }
}

/// The options that begin a session in a mode.
pub fn in_mode(mode: &str) -> [String; 2] {
    [MODE.into(), mode.into()]
}

/// The key of a follow-up, which is random, in the form in which Claude Code names a message.
fn id(key: &str) -> String {
    let part = |from: usize, to: usize| key.get(from..to).unwrap_or_default();
    format!("{}-{}-{}-{}-{}", part(0, 8), part(8, 12), part(12, 16), part(16, 20), part(20, 32))
}
