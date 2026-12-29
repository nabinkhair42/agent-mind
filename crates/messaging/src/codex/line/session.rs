//! What the program tells is in `now.rs`.

use super::now::{Note, Now, named};
use crate::accounts;
use crate::agents::{QUICK, SLOW, client};
use crate::codex::{Place, commands, server, transcript};
use crate::delivery::UNSURE;
use crate::line::{Line, Timed};
use crate::link::{Failed, Link, answer};
use crate::pipe::Pipe;
use crate::runs::{self, RUN};
use crate::{ANSWERED, Agent, Command, LiveSession, Res, What, claude, cut_off, is_id, modes};
use agentmind::background::{State, Task};
use agentmind::live::{Answer, now};
use agentmind::models::Choice;
use agentmind::secrets::clean;
use agentmind::store::{Store, clip, held};
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Short, because Codex lets nobody else open the session meanwhile, and a new program is there in half a second.
const IDLE: Duration = Duration::from_secs(30);
/// After that the program is ended.
const STOPS: Duration = Duration::from_secs(10);
/// The reason can come after a program ended.
const REASON: Duration = Duration::from_secs(3);
const ENDED: &str = "Codex ended a moment ago, so nothing was sent. Send this again.";

#[derive(Clone, Copy)]
pub enum Opens<'a> {
    New,
    Old(&'a str),
    Copy(&'a str),
}

pub struct Session {
    /// A teammate. What the person allows for the rest of a session is not for others.
    pub sender: Option<String>,
    link: Link,
    data: PathBuf,
    key: String,
    cwd: String,
    started_at: i64,
    now: Mutex<Now>,
    news: Condvar,
}

impl Session {
    /// Can take a minute.
    pub fn open(data: &Path, place: &Place, folder: &Path, opens: Opens, sender: Option<&str>) -> Res<Arc<Self>> {
        let lent = if let Opens::Old(id) = opens { place.lend(id)? } else { Vec::new() };
        let (mut errors, key) = (None, runs::fresh()?);
        let setup = |command: &mut std::process::Command| {
            command.env(RUN, &key);
            command.arg("app-server").args(tools()).args(&lent).current_dir(folder).stderr(Stdio::piped());
            accounts::enter(command, Agent::Codex, accounts::codex(&place.login));
            Ok(())
        };
        let (pipe, output) = Pipe::open("codex", &setup, |child| errors = child.stderr.take())?;
        let session = Arc::new(Self {
            sender: sender.map(String::from),
            link: Link::new(pipe, false),
            data: data.into(),
            key,
            cwd: folder.to_string_lossy().into_owned(),
            started_at: now(),
            now: Mutex::new(Now::new()),
            news: Condvar::new(),
        });
        let reader = session.clone();
        std::thread::spawn(move || {
            reader.link.read(output, |message| reader.hear(message));
            // One that was cut off keeps its note, and goes on.
            held(&reader.now).lost(reader.link.code());
            reader.news.notify_all();
        });
        let reader = session.clone();
        std::thread::spawn(move || {
            let (Some(mut errors), mut buffer) = (errors, [0; 4096]) else { return };
            while let Ok(count @ 1..) = errors.read(&mut buffer) {
                held(&reader.now).complains(&String::from_utf8_lossy(&buffer[..count]));
                reader.news.notify_all();
            }
        });
        session.begin(&place.home, opens).inspect_err(|_| {
            session.close();
        })?;
        Ok(session)
    }

    fn begin(&self, home: &Path, opens: Opens) -> Res<()> {
        let old = |id: &str| json!({ "threadId": id, "excludeTurns": true });
        // Without the folder in the request: with it Codex would note in the person's settings that it is trusted.
        let (method, params, from, what) = match opens {
            // Nobody asked this person whether a teammate's task may do more than its sandbox allows, and nobody is asked now.
            Opens::New if self.sender.is_some() => {
                ("thread/start", json!({ "approvalPolicy": "never" }), None, "start")
            }
            Opens::New => ("thread/start", json!({}), None, "start"),
            Opens::Old(id) => ("thread/resume", old(id), Some(id), "continue this session"),
            Opens::Copy(id) => ("thread/fork", old(id), Some(id), "copy this session"),
        };
        let [hello, _] = client();
        self.link.call("initialize", hello["params"].clone(), SLOW).map_err(|failed| self.why(failed, "start"))?;
        self.link.tell("initialized", json!({}));
        let opened = self.link.call(method, params, SLOW).map_err(|failed| self.why(failed, what))?;
        let id = opened["thread"]["id"].as_str().filter(|id| is_id(id)).ok_or("Codex did not name its session.")?;
        {
            let mut now = held(&self.now);
            now.thread = id.into();
            now.told = crate::codex::told::Told::new(&self.cwd);
        }
        let last = from.and_then(|from| modes::last(&transcript(home, from)?, "turn_context"));
        match last.and_then(|last| kept(&last["payload"], &opened)) {
            Some(settings) => self.set(settings),
            None => Ok(()),
        }
    }

    /// What is not named stays.
    fn set(&self, mut settings: Value) -> Res<()> {
        settings["threadId"] = self.id().into();
        let done = self.link.call("thread/settings/update", settings, QUICK);
        done.map(drop).map_err(|failed| format!("{} Nothing was sent.", self.why(failed, "change that")).into())
    }

    fn hear(&self, message: &Value) {
        let mut now = held(&self.now);
        let before = (now.turn.is_some(), now.answered);
        if message["method"].is_null() {
            now.answered(message["id"].as_u64().unwrap_or_default(), answer(message));
        } else if let Some(given) = now.hear(message) {
            match given {
                Value::Null => self.link.unknown(&message["id"]),
                given => self.link.answer(&message["id"], given),
            }
        }
        let after = (now.turn.is_some(), now.answered);
        if before != after {
            if !after.0 {
                cut_off::over(&self.data, Agent::Codex, &now.thread);
            } else if !now.stops {
                cut_off::runs(&self.data, Agent::Codex, &now.thread, after.1);
            }
        }
        drop(now);
        self.news.notify_all();
    }

    fn why(&self, failed: Failed, what: &str) -> String {
        let words = match failed {
            Failed::Refused(_, words) => words,
            Failed::Silent => {
                return format!("Codex did not answer in time, so it did not {what}. Try again in a moment.");
            }
            Failed::Gone => self.wait(REASON, |now| now.gone && !now.errors.trim().is_empty()).errors.trim().into(),
        };
        let words = if words.is_empty() { "It ended without a word." } else { &words };
        format!("Codex could not {what}: {}", clip(&clean(words), 300))
    }

    fn wait(&self, limit: Duration, mut done: impl FnMut(&mut Now) -> bool) -> MutexGuard<'_, Now> {
        self.news.wait_timeout_while(held(&self.now), limit, |now| !done(now)).unwrap_or_else(|e| e.into_inner()).0
    }

    pub fn choose(&self, choice: &Choice) -> Res<()> {
        if *choice == Choice::default() { Ok(()) } else { self.set(server::chosen(choice)?) }
    }

    /// `key` names the words in the transcript.
    pub fn say(&self, text: &str, key: &str) -> Res<()> {
        self.turn("turn/start", self.words(text, key), Some(key))
    }

    fn words(&self, text: &str, key: &str) -> Value {
        json!({ "threadId": self.id(), "clientUserMessageId": named(key), "input": [{ "type": "text", "text": text }] })
    }

    /// An error says that Codex does not have it, or that nobody knows.
    pub fn turn(&self, method: &str, params: Value, key: Option<&str>) -> Res<()> {
        {
            let mut now = held(&self.now);
            now.unread.extend(key.map(String::from));
            if self.link.ask(method, params, |number| now.begun = Some((number, None))).is_err() {
                return Err(ENDED.into());
            }
        }
        let mut now = self.wait(QUICK, |now| !matches!(now.begun, Some((_, None))));
        match now.begun.take() {
            Some((_, Some(Ok(())))) => Ok(()),
            Some((_, Some(Err(failed @ Failed::Refused(..))))) => {
                now.unread.retain(|unread| Some(unread.as_str()) != key);
                drop(now);
                Err(format!("{} Nothing was sent.", self.why(failed, "take this")).into())
            }
            _ => {
                drop(now);
                self.close(); // One that says nothing is of no use.
                Err(UNSURE.into())
            }
        }
    }

    /// Codex reads them after its present step. False when the turn is over, so they need one of their own.
    pub fn steer(&self, text: &str, key: &str) -> Res<bool> {
        let mut words = self.words(text, key);
        {
            let mut now = held(&self.now);
            let Some(turn) = &now.turn else { return Ok(false) };
            words["expectedTurnId"] = turn.as_str().into();
            now.unread.push(key.into());
        }
        match self.link.call("turn/steer", words, QUICK) {
            Ok(_) => Ok(true),
            Err(Failed::Refused(..)) => {
                held(&self.now).unread.retain(|unread| unread != key);
                Ok(false)
            }
            Err(_) => Err(UNSURE.into()),
        }
    }

    pub fn busy(&self) -> bool {
        held(&self.now).busy()
    }

    pub fn notes(&self) -> Vec<Note> {
        std::mem::take(&mut held(&self.now).notes)
    }
}

impl Line for Session {
    fn id(&self) -> String {
        held(&self.now).thread.clone()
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
            agent: Agent::Codex,
            session: now.thread.clone(),
            cwd: self.cwd.clone(),
            busy: Some(now.busy()),
            started_at: Some(self.started_at),
            needs_you,
            can_send: true,
            blocked: None,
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
            cut_off::over(&self.data, Agent::Codex, &now.thread);
            let _ = self.link.ask("turn/interrupt", json!({ "threadId": now.thread, "turnId": turn }), |_| {});
        }
        if runs(&self.wait(STOPS, |now| !runs(now))) {
            held(&self.now).notes.push(Note::Log(What::Forced, String::new()));
        }
        // With the program ends all that the turn left running, and the person can open the session elsewhere.
        if self.close() { Ok(true) } else { Err("Codex does not end. End its program yourself.".into()) }
    }

    fn permit(&self, id: &str, answer: &Answer) -> Res<()> {
        let (request, given) = held(&self.now).permitted(id, answer).ok_or(ANSWERED)?;
        self.link.answer(&request, given);
        Ok(())
    }

    fn join(&self) -> (Vec<Timed>, Receiver<Timed>) {
        held(&self.now).heard.join()
    }

    fn behind(&self) -> Vec<String> {
        let now = held(&self.now);
        let running = now.behind().filter(|task| task.state == State::Runs);
        running.take(20).map(|task| claude::few_words(&task.name)).collect()
    }

    /// During a turn only Codex knows which of its commands the model waits for no more.
    fn tasks(&self) -> Res<Vec<Task>> {
        let listed = self.link.call("thread/backgroundTerminals/list", json!({ "threadId": self.id() }), QUICK);
        let mut now = held(&self.now);
        // An older one does not know that request.
        for row in listed.unwrap_or_default()["data"].as_array().into_iter().flatten() {
            if let Some(ran) = row["itemId"].as_str().and_then(|id| now.ran.get_mut(id)) {
                (ran.behind, ran.process) = (true, row["processId"].clone());
            }
        }
        Ok(now.behind().cloned().collect())
    }

    fn end_task(&self, id: &str) -> Res<()> {
        self.tasks()?;
        let process = held(&self.now).ran.get(id).map(|ran| ran.process.clone());
        let process = process.filter(|process| !process.is_null()).ok_or("Codex does not run this any more.")?;
        let asked = json!({ "threadId": self.id(), "processId": process });
        let ended = self.link.call("thread/backgroundTerminals/terminate", asked, QUICK);
        ended.map_err(|failed| self.why(failed, "end this"))?;
        if let Some(ran) = held(&self.now).ran.get_mut(id) {
            (ran.task.state, ran.task.code) = (State::Stopped, None);
            ran.task.ended = ran.task.ended.or(Some(now()));
        }
        Ok(())
    }

    fn commands(&self) -> Vec<Command> {
        let listed = self.link.call("skills/list", json!({ "cwds": [self.cwd] }), QUICK);
        commands::with_own(commands::listed(&listed.unwrap_or_default()))
    }

    fn settle(&self, store: &Store) -> Res<()> {
        super::settle(store, self)
    }

    fn rests(&self) -> bool {
        let now = held(&self.now);
        !now.busy() && !now.serves() && now.last.elapsed() > IDLE
    }

    fn gone(&self) -> bool {
        held(&self.now).gone
    }

    fn close(&self) -> bool {
        let ended = self.link.close();
        drop(self.wait(REASON, |now| now.gone)); // Until its last rows are read.
        ended
    }
}

/// Only for this program: nothing in the person's settings changes. A string of JSON is one of TOML too.
fn tools() -> Vec<String> {
    let Some(program) = claude::server() else { return Vec::new() };
    let home = std::env::var("AGENTMIND_HOME").ok();
    let set = |name: &str, value: Value| ["-c".into(), format!("mcp_servers.agentmind.{name}={value}")];
    let mut options = [set("command", json!(program)), set("args", json!(["mcp"]))].concat();
    options.extend(home.into_iter().flat_map(|home| set("env.AGENTMIND_HOME", json!(home))));
    // By its name alone: everybody on this computer can read the arguments of a program.
    options.extend(set("env_vars", json!([RUN])));
    options
}

/// `turn` is the last one, from the transcript, and `opened` what Codex goes on with. Codex forgets a sandbox that has
/// no name, and would take the one of the person's settings, which can allow more (`persisted_resume_settings.rs` of
/// its app server).
fn kept(turn: &Value, opened: &Value) -> Option<Value> {
    let (saved, network) = (&turn["sandbox_policy"], turn["sandbox_policy"]["network_access"] == true);
    let sandbox = match saved["type"].as_str() {
        _ if turn["active_permission_profile"]["id"].is_string() => None,
        Some("read-only") => Some(json!({ "type": "readOnly", "networkAccess": network })),
        // Codex refuses other folders here, so the session asks for them.
        Some("workspace-write") => {
            Some(json!({ "type": "workspaceWrite", "networkAccess": network, "writableRoots": [],
            "excludeTmpdirEnvVar": saved["exclude_tmpdir_env_var"] == true, "excludeSlashTmp": saved["exclude_slash_tmp"] == true }))
        }
        Some("danger-full-access") => Some(json!({ "type": "dangerFullAccess" })),
        _ => None,
    };
    let present = &opened["sandbox"];
    let same = |one: &Value| one["type"] == present["type"] && network == (present["networkAccess"] == true);
    let mut settings = json!({});
    if let Some(sandbox) = sandbox.filter(|sandbox| !same(sandbox)) {
        settings["sandboxPolicy"] = sandbox;
    }
    for (saved, name) in [("approval_policy", "approvalPolicy"), ("approvals_reviewer", "approvalsReviewer")] {
        if turn[saved].is_string() && turn[saved] != opened[name] {
            settings[name] = turn[saved].clone();
        }
    }
    (settings != json!({})).then_some(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_keeps_the_rights_of_its_last_turn() {
        let turn = |kind: &str| json!({ "sandbox_policy": { "type": kind }, "approval_policy": "on-request" });
        let opened = |kind: &str| json!({ "sandbox": { "type": kind, "networkAccess": false }, "approvalPolicy": "on-request", "approvalsReviewer": "user" });
        assert_eq!(kept(&turn("read-only"), &opened("readOnly")), None);
        let back = kept(&turn("read-only"), &opened("dangerFullAccess")).unwrap();
        assert_eq!(back, json!({ "sandboxPolicy": { "type": "readOnly", "networkAccess": false } }));
        let write = kept(&turn("workspace-write"), &opened("readOnly")).unwrap();
        assert_eq!(write["sandboxPolicy"]["type"], "workspaceWrite");
        let mut named = turn("workspace-write");
        named["active_permission_profile"] = json!({ "id": ":workspace" });
        assert_eq!(kept(&named, &opened("readOnly")), None, "Codex knows it by its name");
        named["approval_policy"] = "never".into();
        assert_eq!(kept(&named, &opened("readOnly")), Some(json!({ "approvalPolicy": "never" })));
        assert_eq!(kept(&json!({}), &opened("readOnly")), None);
    }
}
