use super::form::declined;
use super::log::Log;
use super::now::{COMPACT, Given, Note, Now, Prompt, What};
use super::provider::{Provider, Steers, notes};
use crate::accounts::{self, Whose};
use crate::agents::{QUICK, SIGNED_OUT, SLOW};
use crate::claude::few_words;
use crate::delivery::{Claimed, Sent, UNSURE};
use crate::line::{Line, Timed};
use crate::link::{Failed, Link, answer};
use crate::pipe::Pipe;
use crate::queue::{command, offered};
use crate::runs::{self, RUN};
use crate::{Agent, Command, LiveSession, Res, is_id, local};
use agentmind::background::{State, Task};
use agentmind::live::{Answer, now};
use agentmind::mcp::{ASKER_FILE, ASKERS};
use agentmind::models::{Choice, Model};
use agentmind::modes::{self, Modes};
use agentmind::store::{Store, held};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long a program is kept after its last turn, for the next follow-up.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// How long a stop waits for the end of the turn. After that the program is ended.
const STOPS: Duration = Duration::from_secs(6);
/// How long an agent says nothing more after a stop, before that is believed.
const SILENT: Duration = Duration::from_millis(1500);
/// How long the commands may take to come after a session began.
const LISTS: Duration = Duration::from_secs(2);
/// How long the last rows of a program that was ended may take.
const COMPACTS: &str = "_kiro/session/compact";
const REASON: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
pub enum Opens<'a> {
    New,
    Old(&'a str),
    /// With the id of a prompt where the agent names its own, as Kiro does: the copy ends with that prompt's turn.
    Copy(&'a str, Option<&'a str>),
}

pub struct Session {
    pub provider: &'static Provider,
    link: Link,
    cwd: String,
    /// Holds the id of the session for the commands of its agent, as long as the program runs.
    asker: PathBuf,
    data: PathBuf,
    key: String,
    started_at: i64,
    now: Mutex<Now>,
    news: Condvar,
}

impl Session {
    /// `free` is for the mode without checks. Can take a minute.
    pub fn open(
        data: &Path,
        provider: &'static Provider,
        folder: &Path,
        whose: Whose,
        what: Opens,
        free: bool,
    ) -> Res<Arc<Self>> {
        // Without a login there Copilot takes the one of GitHub's own program, which can be another person's.
        if provider.agent == Agent::Copilot && whose.own.is_some() && !accounts::signed_in(provider.agent, whose.own)? {
            return Err(SIGNED_OUT.into());
        }
        if let Opens::Old(session) | Opens::Copy(session, _) = what {
            accounts::lend(provider.agent, whose, session)?;
        }
        let (asker, key) = (notes(data).join("askers").join(local::uuid()?), runs::fresh()?);
        let setup = |command: &mut std::process::Command| {
            command.args(provider.args).args(if free { provider.freeing() } else { &[] }).current_dir(folder);
            // Those of another agent, in whose terminal AgentMind may have been started, would name the wrong session.
            for name in ASKERS {
                command.env_remove(name);
            }
            command.env(ASKER_FILE, &asker).env(RUN, &key);
            accounts::enter_for(command, provider.agent, whose);
            Ok(())
        };
        let (pipe, output) = Pipe::open(&provider.place(), &setup, |_| {})?;
        let link = Link::new(pipe, true);
        let (cwd, news) = (folder.to_string_lossy().into_owned(), Condvar::new());
        let session = Arc::new(Self {
            provider,
            link,
            cwd,
            asker,
            data: data.into(),
            key,
            started_at: now(),
            now: Mutex::new(Now::new(provider, free)),
            news,
        });
        let reader = session.clone();
        std::thread::spawn(move || {
            reader.link.read(output, |message| reader.hear(message));
            let mut now = held(&reader.now);
            now.lost(reader.link.code());
            let _ = std::fs::remove_file(&reader.asker);
            reader.news.notify_all();
        });
        session.begin(what, whose.own.is_some()).inspect_err(|_| {
            session.link.close();
        })?;
        Ok(session)
    }

    fn begin(&self, opens: Opens, added: bool) -> Res<()> {
        let (from, what) = match opens {
            Opens::New => (None, "start"),
            Opens::Old(old) => (Some(old), "open this session"),
            Opens::Copy(old, _) => (Some(old), "copy this session"),
        };
        let old = if let Opens::Old(old) = opens { Some(old) } else { None };
        let why = |failed| self.provider.why(failed, what);
        let hello = self.link.call("initialize", self.provider.hello(), SLOW).map_err(why)?;
        if let Some(way) = self.provider.signs_in(&hello, added)? {
            self.link.call("authenticate", json!({"methodId": way, "_meta": {"headless": true}}), SLOW).map_err(why)?;
        }
        let can = &hello["agentCapabilities"];
        {
            let mut now = held(&self.now);
            now.images = can["promptCapabilities"]["image"] == true;
            now.copies = can["sessionCapabilities"]["fork"].is_object();
            now.steers = self.provider.steers(&hello);
            let methods = can["_meta"]["kiro"]["extensionMethods"].as_array();
            now.compacts = methods.is_some_and(|methods| methods.iter().any(|method| method == COMPACTS));
            // `session/load` tells the whole conversation once more, and that is no news.
            (now.id, now.replays) = (old.unwrap_or_default().into(), old.is_some());
        }
        // Kiro and Grok Build forget it with their program.
        let preset = if held(&self.now).free { self.provider.preset() } else { Value::Null };
        let loads = !preset.is_null() && self.provider.agent == Agent::Kiro;
        let method = match opens {
            Opens::New => "session/new",
            Opens::Copy(_, Some(_)) if can["sessionCapabilities"]["fork"]["_meta"]["kiro"]["messageId"] != true => {
                return Err(format!("This {} cannot copy a session up to a message.", self.provider.name).into());
            }
            Opens::Copy(..) if can["sessionCapabilities"]["fork"].is_object() => "session/fork",
            Opens::Copy(..) => return Err(format!("This {} cannot copy a session.", self.provider.name).into()),
            Opens::Old(_) if !loads && can["sessionCapabilities"]["resume"].is_object() => "session/resume",
            Opens::Old(_) if can["loadSession"] == true => "session/load",
            Opens::Old(_) => {
                return Err(format!(
                    "This {} cannot go on with a session. Update it, then try again.",
                    self.provider.name
                )
                .into());
            }
        };
        // So it finds other sessions as all agents do, and nothing in the person's settings changes.
        let home = std::env::var("AGENTMIND_HOME").ok().map(|home| json!({"name": "AGENTMIND_HOME", "value": home}));
        let home = home
            .into_iter()
            .chain([json!({"name": ASKER_FILE, "value": self.asker}), json!({"name": RUN, "value": self.key})]);
        let ours = crate::claude::server().map(
            |program| json!({"name": "agentmind", "command": program, "args": ["mcp"], "env": home.collect::<Vec<_>>()}),
        );
        let mut params = json!({"cwd": self.cwd, "mcpServers": Vec::from_iter(ours)});
        if let Some(from) = from {
            params["sessionId"] = from.into();
        }
        if !preset.is_null() {
            params["_meta"] = preset;
        }
        if let Opens::Copy(_, Some(at)) = opens {
            params["_meta"]["kiro"]["messageId"] = at.into();
        }
        let opened = self.link.call(method, params, SLOW).map_err(why)?;
        let mut now = held(&self.now);
        now.replays = false;
        if old.is_none() {
            now.id = opened["sessionId"]
                .as_str()
                .filter(|id| is_id(id))
                .ok_or_else(|| format!("{} did not name its new session.", self.provider.name))?
                .into();
        }
        now.named(&opened);
        now.last = Instant::now();
        // Only a notice needs it, so the session goes on without.
        let noted = self
            .asker
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&self.asker, &now.id));
        if let Err(e) = noted {
            eprintln!("agentmind: the id of a session was not noted: {e}");
        }
        Ok(())
    }

    /// Cursor writes no transcript for such a session, so AgentMind does.
    pub fn write_down(&self, data: &Path) -> Res<()> {
        let mut now = held(&self.now);
        now.log = Some(Log::open(data, &now.id, &self.cwd)?);
        now.note_model();
        Ok(())
    }

    /// From now on it is noted that a turn runs, so that one which AgentMind cuts off is told.
    pub fn noted_in(&self, data: &Path) {
        held(&self.now).data = Some(data.into());
    }

    fn hear(&self, message: &Value) {
        let (id, params) = (&message["id"], &message["params"]);
        let mut now = held(&self.now);
        match message["method"].as_str() {
            None => self.give(now.answered(id.as_u64().unwrap_or_default(), answer(message))),
            Some("session/update") if now.id.is_empty() || params["sessionId"] == *now.id => {
                now.update(&params["update"])
            }
            Some("session/request_permission") if now.wakes() && !now.stops => now.asked(id, params),
            // Its turn is over, or was stopped: without an answer it would never end.
            Some("session/request_permission") => self.link.answer(id, json!({"outcome": {"outcome": "cancelled"}})),
            // Grok Build asks with Cursor's as well, after it heard that nobody knows its own.
            Some(method @ ("elicitation/create" | "cursor/ask_question" | "_kiro/userInput")) => {
                let named = method == "cursor/ask_question" || params["sessionId"] == *now.id;
                if !(named && now.wakes() && !now.stops && now.elicits(id, params)) {
                    self.link.answer(id, declined(params));
                }
            }
            Some(method) if id.is_null() && method.starts_with("_x.ai/") && params["sessionId"] == *now.id => {
                self.give(now.grok(method, params))
            }
            // Without this answer the turn could hang (`docs/providers/acp.md`).
            Some("cursor/create_plan") => self.link.answer(id, json!({"outcome": {"outcome": "cancelled"}})),
            Some(_) if !id.is_null() => self.link.unknown(id),
            Some(_) => {}
        }
        self.news.notify_all();
    }

    fn give(&self, all: Vec<Given>) {
        all.into_iter().for_each(|given| self.link.answer(&given.request, given.result));
    }

    fn wait(&self, limit: Duration, mut done: impl FnMut(&mut Now) -> bool) -> MutexGuard<'_, Now> {
        self.news.wait_timeout_while(held(&self.now), limit, |now| !done(now)).unwrap_or_else(|e| e.into_inner()).0
    }

    /// Takes over a model, a strength and a mode, and holds back a session that would do everything unasked, unless the
    /// person chose just that.
    pub fn choose(&self, choice: &Choice) -> Res<()> {
        let before = self.free();
        held(&self.now).free = choice.mode.as_deref().map_or(before, modes::unchecked);
        self.change(choice).inspect_err(|_| held(&self.now).free = before)
    }

    /// Also in the middle of a turn, as the protocol allows. False when it takes a new program or a note of what the
    /// person allowed, and then the next message does it.
    pub fn turn_to(&self, mode: &str) -> Res<bool> {
        if modes::unchecked(mode) || self.free() {
            return Ok(false);
        }
        self.choose(&Choice { mode: Some(mode.into()), ..Choice::default() }).map(|()| true)
    }

    fn change(&self, choice: &Choice) -> Res<()> {
        let mode = &choice.mode.clone().filter(|mode| !modes::unchecked(mode));
        let wanted = [(What::Model, &choice.model), (What::Effort, &choice.effort), (What::Mode, mode)];
        let wanted = || wanted.iter().filter_map(|(what, value)| Some((*what, value.as_deref()?)));
        for (what, value) in wanted() {
            let change = held(&self.now).change(what, value)?;
            self.set(change)?;
        }
        let safer = held(&self.now).safer()?;
        safer.into_iter().try_for_each(|change| self.set(Some(change)))?;
        let now = held(&self.now);
        // Last, because each change can undo one before it.
        wanted().try_for_each(|(what, value)| now.follows(what, value))?;
        now.note_model();
        Ok(())
    }

    fn set(&self, change: Option<(&'static str, Value)>) -> Res<()> {
        let Some((method, params)) = change else { return Ok(()) };
        let done = self
            .link
            .call(method, params.clone(), QUICK)
            .map_err(|failed| format!("{} Nothing was sent.", self.provider.why(failed, "change that")))?;
        held(&self.now).changed(&params, &done);
        Ok(())
    }

    /// Gives the agent words of a person, as a turn of its own. An error says that the agent does not have them, or
    /// that nobody knows.
    pub fn say(&self, text: &str, pictures: &[Sent], key: &str) -> Res<()> {
        offered(text, || self.wait(LISTS, |now| !now.commands.is_empty()).commands.clone())?;
        if let Some(words) = self.compact(text) {
            if !words.is_empty() || !pictures.is_empty() {
                return Err("Kiro takes nothing after /compact, so nothing was sent.".into());
            }
            let params = json!({"sessionId": self.id()});
            let done = self.link.call(COMPACTS, params, SLOW).map_err(|failed| self.not_taken(failed))?;
            if done["success"] != true {
                return Err("Kiro did not compact the conversation.".into());
            }
            held(&self.now).notes.push(Note::Read(key.into()));
            return Ok(());
        }
        let number = {
            let mut now = held(&self.now);
            if now.own {
                self.give(now.end());
            }
            now.begin();
            self.prompt(&mut now, text, pictures, key, false)?
        };
        // Its first sign, or that it refuses.
        let mut now = self.wait(QUICK, |now| now.gone || !now.waits(number));
        match now.failed.take() {
            _ if now.gone && now.waits(number) => Err(UNSURE.into()),
            Some((failed, failure)) if failed == number => Err(self.provider.why(failure, "take this").into()),
            _ => {
                now.prompts.entry(number).and_modify(|prompt| prompt.watched = false);
                Ok(())
            }
        }
    }

    fn prompt(&self, now: &mut Now, text: &str, pictures: &[Sent], key: &str, steers: bool) -> Res<u64> {
        let (params, mut number) = (words(now, text, pictures), 0);
        let sent = self.link.ask("session/prompt", params, |id| {
            number = id;
            now.prompts.insert(id, Prompt { waits: Some((key.into(), text.into())), steers, watched: !steers });
        });
        if let Err(failed) = sent {
            now.prompts.remove(&number);
            now.settled();
            now.end();
            return Err(format!("Nothing was sent: {}", self.provider.why(failed, "take this")).into());
        }
        // The answer to the prompt is its end now.
        now.own = false;
        Ok(number)
    }

    /// False when the turn is over, so the words need one of their own.
    pub fn steer(&self, text: &str, pictures: &[Sent], key: &str) -> Res<bool> {
        let mut now = held(&self.now);
        if now.turn.is_none() {
            return Ok(false);
        }
        offered(text, || now.commands.clone())?;
        if now.compacts && command(text).is_some_and(|(name, _)| name == COMPACT) {
            return Err("Kiro compacts only between two turns. Send /compact after this one.".into());
        }
        match now.steers {
            Steers::No => Err(format!("{} takes nothing into a running turn.", self.provider.name).into()),
            Steers::Prompts => self.prompt(&mut now, text, pictures, key, true).map(|_| true),
            Steers::Injects => {
                let params = words(&now, text, pictures);
                drop(now);
                let taken =
                    self.link.call("_session/steering", params, QUICK).map_err(|failed| self.not_taken(failed))?;
                match taken["outcome"].as_str() {
                    Some("injected") => {
                        held(&self.now).notes.push(Note::Read(key.into()));
                        Ok(true)
                    }
                    Some("promptRequired") => Ok(false),
                    _ => Err(UNSURE.into()),
                }
            }
            Steers::Asks | Steers::Interjects if !pictures.is_empty() => Err(format!(
                "{} takes no pictures into a running turn. Send this without them, or after the turn.",
                self.provider.name
            )
            .into()),
            Steers::Interjects => {
                let params = json!({"sessionId": now.id, "text": text, "interjectionId": key});
                drop(now);
                let taken =
                    self.link.call("_x.ai/interject", params, QUICK).map_err(|failed| self.not_taken(failed))?;
                if taken["result"]["status"] != "queued" {
                    return Err(UNSURE.into());
                }
                held(&self.now).steered(key, key);
                Ok(true)
            }
            Steers::Asks => {
                let params = json!({"sessionId": now.id, "message": text});
                drop(now);
                let taken = self.link.call("_session/steer", params, QUICK);
                let taken = taken.map_err(|failed| self.not_taken(failed))?;
                if taken["queued"] != true {
                    return Err("Kiro did not take this into the running turn, so nothing was sent.".into());
                }
                held(&self.now).steered(taken["messageId"].as_str().unwrap_or_default(), key);
                Ok(true)
            }
        }
    }

    /// The words after `/compact`, where the agent takes it as a request of its own.
    fn compact<'a>(&self, text: &'a str) -> Option<&'a str> {
        let compacts = held(&self.now).compacts;
        command(text).filter(|(name, _)| compacts && *name == COMPACT).map(|(_, words)| words)
    }

    fn not_taken(&self, failed: Failed) -> String {
        match failed {
            Failed::Gone | Failed::Silent => UNSURE.into(),
            failed => self.provider.why(failed, "take this"),
        }
    }

    fn not_told(&self, failed: Failed, what: &str) -> String {
        let name = self.provider.name;
        match failed {
            Failed::Refused(..) => format!("This {name} cannot {what}. Update it, then try again."),
            Failed::Silent | Failed::Gone => format!("{name} did not answer. Try again in a moment."),
        }
    }

    pub fn free(&self) -> bool {
        held(&self.now).free
    }

    pub fn takes_pictures(&self) -> bool {
        held(&self.now).images
    }

    pub fn copies(&self) -> bool {
        held(&self.now).copies
    }

    pub fn models(&self) -> Vec<Model> {
        held(&self.now).models()
    }

    pub fn modes(&self) -> Modes {
        held(&self.now).modes()
    }

    pub fn notes(&self) -> Vec<Note> {
        std::mem::take(&mut held(&self.now).notes)
    }

    /// For a session that was only there to ask. Not every program can delete one.
    pub fn forget(&self) {
        let _ = self.link.call("session/delete", json!({"sessionId": self.id()}), Duration::from_secs(2));
        self.link.close();
    }
}

impl Line for Session {
    fn id(&self) -> String {
        held(&self.now).id.clone()
    }

    fn run(&self) -> (&Path, &str) {
        (&self.data, &self.key)
    }

    fn live(&self) -> LiveSession {
        let mut now = held(&self.now);
        now.quiets();
        let (busy, joins, asks) = (now.turn.is_some(), now.steers != Steers::No, now.asks());
        LiveSession {
            agent: self.provider.agent,
            session: now.id.clone(),
            cwd: self.cwd.clone(),
            busy: Some(busy),
            started_at: Some(self.started_at),
            needs_you: asks.map(|question| {
                if question {
                    "It needs you before it can continue.".into()
                } else {
                    "It needs your permission to continue.".into()
                }
            }),
            can_send: true,
            blocked: None,
            joins,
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
            now.settled();
            self.link.tell("session/cancel", json!({"sessionId": now.id}));
            self.give(now.withdraw());
        }
        // Nothing answers the end of a turn that the agent began by itself, so it only falls silent.
        let begun = Instant::now();
        loop {
            let mut now = held(&self.now);
            // One that it began after that goes on.
            if !now.own || !runs(&now) || begun.elapsed() > STOPS {
                break;
            }
            if now.sign.max(begun).elapsed() > SILENT {
                now.end();
            }
            drop(now);
            std::thread::sleep(Duration::from_millis(50));
        }
        if runs(&self.wait(STOPS.saturating_sub(begun.elapsed()), |now| !runs(now))) {
            held(&self.now).notes.push(Note::Log(crate::What::Forced, String::new()));
            // The session goes on from what the agent wrote down.
            if !self.link.close() {
                return Err(format!("{} does not end. End its program yourself.", self.provider.name).into());
            }
        }
        Ok(true)
    }

    fn permit(&self, id: &str, answer: &Answer) -> Res<()> {
        let given = held(&self.now).permitted(id, answer);
        let given = given.ok_or("This was answered already, or it is no longer asked.")?;
        self.link.answer(&given.request, given.result);
        Ok(())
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
        now.turn.is_none() && !now.serves() && now.last.elapsed() > IDLE
    }

    fn gives_up(&self, limit: Duration) {
        if held(&self.now).gives_up(limit) {
            self.link.close();
            drop(self.wait(REASON, |now| now.gone)); // Until its last rows are read.
        }
    }

    fn behind(&self) -> Vec<String> {
        let now = held(&self.now);
        let running = now.behind.values().filter(|task| task.state == State::Runs);
        running.take(20).map(|task| few_words(&task.name)).collect()
    }

    fn tasks(&self) -> Res<Vec<Task>> {
        if self.provider.agent != Agent::Grok {
            return Ok(held(&self.now).behind.values().cloned().collect());
        }
        let listed = self.link.call("_x.ai/task/list", json!({"sessionId": self.id()}), QUICK);
        let listed = listed.map_err(|failed| self.not_told(failed, "say what it runs"))?;
        Ok(listed["result"]["tasks"].as_array().into_iter().flatten().filter_map(of_grok).collect())
    }

    fn end_task(&self, id: &str) -> Res<()> {
        let asked = json!({"sessionId": self.id(), "taskId": id});
        self.link.call("_x.ai/task/kill", asked, QUICK).map_err(|failed| self.not_told(failed, "end this"))?;
        let begun = Instant::now();
        // It answers before the command is over.
        while self.tasks()?.iter().any(|task| task.id == id && task.state == State::Runs) {
            if begun.elapsed() > STOPS {
                return Err(format!("{} did not end this. Ask it to.", self.provider.name).into());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    }

    fn gone(&self) -> bool {
        held(&self.now).gone
    }

    fn close(&self) -> bool {
        held(&self.now).closes = true;
        self.link.close()
    }
}

pub fn hand_over(session: &Session, text: &str, pictures: &[Sent], followup: &Claimed, choice: &Choice) -> Res<()> {
    if followup.now && session.steer(text, pictures, &followup.key)? {
        return Ok(());
    }
    session.choose(choice)?;
    session.say(text, pictures, &followup.key)
}

/// As the real 2.0.25 names them.
fn of_grok(row: &Value) -> Option<Task> {
    let text = |name: &str| row[name].as_str().unwrap_or_default();
    let time = |name: &str| row[name]["secs_since_epoch"].as_i64();
    let id = row["task_id"].as_str()?;
    let mut task = Task::new(id, text("description"), text("command"), time("start_time").unwrap_or_else(now));
    task.text = Some(text("output").into());
    if row["completed"] == true || row["end_time"].is_object() {
        task.over(time("end_time").unwrap_or_else(now), row["exit_code"].as_i64());
        if row["explicitly_killed"] == true {
            (task.state, task.code) = (State::Stopped, None);
        }
    }
    Some(task)
}

fn words(now: &Now, text: &str, pictures: &[Sent]) -> Value {
    let mut prompt = vec![json!({"type": "text", "text": text})];
    prompt.extend(pictures.iter().map(|(kind, data)| json!({"type": "image", "mimeType": kind, "data": data})));
    json!({"sessionId": now.id, "prompt": prompt})
}
