//! GitHub Copilot sessions inside VS Code, through VS Code's own Agent Host Protocol: a JSON-RPC conversation over a
//! WebSocket to the editor. The editor publishes where to connect and a token in its user data folder.

mod begin;
mod fork;
mod host;
mod live;
mod size;
#[cfg(test)]
mod tests;

pub use begin::{OFF, models_here, start};
pub use fork::{Keep, Said, fork};
pub use live::listen;
pub use size::sizes;

use crate::local::{LIMIT, Until as _, gone};
use crate::{Agent, Error, LiveSession, Res, Sent, Words};
use agentmind::background::Task;
use agentmind::live::{Answer, now, seconds};
use agentmind::models::{Choice, Model};
use agentmind::modes::{self, Modes};
use agentmind::store::held;
pub use host::{Host, Listed};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// For what all sessions of one host run in the background.
const NAMES: Duration = Duration::from_secs(2);
/// A chat comes in one piece and can be long.
const LARGEST: usize = 64 << 20;
/// The most preferred first. The editor picks one or refuses.
const VERSIONS: [&str; 3] = ["1.1.0", "1.0.0", "0.1.0"];
/// From the protocol.
const IN_PROGRESS: u64 = 8;
const INPUT_NEEDED: u64 = 24;
const ARCHIVED: u64 = 64;

/// By where each editor listens.
static LAST: Mutex<BTreeMap<String, Vec<LiveSession>>> = Mutex::new(BTreeMap::new());

/// The token is a secret and is never written anywhere.
struct Endpoint {
    path: Option<String>,
    address: Option<String>,
    token: String,
}

impl Endpoint {
    fn place(&self) -> String {
        self.path.clone().or(self.address.clone()).unwrap_or_default()
    }
}

/// A stale entry fails to connect, which costs nothing more than a refused connection.
fn endpoints(user_data: &Path) -> Vec<Endpoint> {
    let entries = user_data.join("agent-host").join("local-endpoint").join("entries");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(entries).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Ok(file) = std::fs::read(&path).map(|bytes| serde_json::from_slice::<Value>(&bytes).unwrap_or_default())
        else {
            continue;
        };
        if file["schemaVersion"] != 2 {
            continue;
        }
        let endpoint = &file["endpoint"];
        let address =
            endpoint["host"].as_str().zip(endpoint["port"].as_u64()).map(|(host, port)| format!("{host}:{port}"));
        found.push(Endpoint {
            path: endpoint["path"].as_str().map(str::to_string).filter(|_| endpoint["type"] == "socket"),
            address: address.filter(|_| endpoint["type"] == "tcp"),
            token: file["connectionToken"].as_str().unwrap_or_default().to_string(),
        });
    }
    found
}

/// The terminal's own sessions lie in the same place, and VS Code does not go on with them. Copilot names the program
/// in a file of its own beside the transcript.
pub fn wrote(transcript: &Path) -> bool {
    let about = std::fs::read_to_string(transcript.with_file_name("workspace.yaml")).unwrap_or_default();
    about.lines().any(|line| line.strip_prefix("client_name:").is_some_and(|name| name.trim() == "vscode-agent-host"))
}

/// Also one that does not answer now.
pub fn runs(user_data: &Path) -> bool {
    ask(user_data, Instant::now() + LIMIT, |host| (!host.is_err_and(|e| gone(&e))).then_some(())).next().is_some()
}

/// An error when none of the editors that run answers. Of one that is silent while another answers, those that it
/// listed last are still open, and nobody knows what they do. Those in `finished`, with their folders, come too when
/// the editor still has them.
pub fn sessions(user_data: &Path, finished: &[(String, String)]) -> Res<Vec<LiveSession>> {
    Ok(listed(user_data, finished, false)?.into_iter().map(|(live, _)| live).collect())
}

/// Each with the names of what it runs in the background.
pub fn with_behind(user_data: &Path) -> Res<Vec<(LiveSession, Vec<String>)>> {
    let mut all = listed(user_data, &[], true)?;
    // Two hosts can list the same session, and only one of them runs it.
    let named: Vec<_> = all.iter().filter(|(_, names)| !names.is_empty()).cloned().collect();
    for (live, names) in all.iter_mut().filter(|(_, names)| names.is_empty()) {
        let there = named.iter().find(|(known, _)| known.session == live.session);
        names.extend(there.into_iter().flat_map(|(_, names)| names.clone()));
    }
    Ok(all)
}

/// `named` asks for the names, which are empty without it.
fn listed(user_data: &Path, finished: &[(String, String)], named: bool) -> Res<Vec<(LiveSession, Vec<String>)>> {
    let (hosts, finished) = (endpoints(user_data), finished.to_vec());
    let (all, ends) = (finished.is_empty(), Instant::now() + LIMIT);
    let answers: BTreeMap<String, Vec<(LiveSession, Vec<String>)>> = ask_each(user_data, ends, move |host| {
        let mut host = match host {
            Err(e) => return gone(&e).then(Vec::new),
            host => host.ok()?,
        };
        let listed = host.sessions(&finished).ok()?;
        // A host that says what its sessions do, and then nothing more, still counts as one that answers.
        host.stream.get_mut().until((Instant::now() + NAMES).min(ends - NAMES / 2));
        let with = |one: Listed| {
            let names = if named { host.behind(&one).unwrap_or_default() } else { Vec::new() };
            (live(one), names)
        };
        Some(listed.into_iter().map(with).collect())
    })
    .collect();
    if answers.values().all(Vec::is_empty) && answers.len() < hosts.len() {
        return Err("VS Code does not answer.".into());
    }
    let mut last = held(&LAST);
    let silent = hosts.iter().map(Endpoint::place).filter(|place| !answers.contains_key(place));
    let silent: Vec<_> = silent.filter_map(|place| last.get(&place)).flatten().cloned().collect();
    if all {
        // Else some of them are finished.
        let only = |all: &Vec<(LiveSession, _)>| all.iter().map(|(live, _)| live.clone()).collect();
        last.extend(answers.iter().map(|(place, all)| (place.clone(), only(all))));
    }
    let mut found: Vec<_> = answers.into_values().flatten().collect();
    for session in silent {
        if found.iter().all(|(known, _)| known.session != session.session) {
            found.push((LiveSession { busy: None, joins: false, ..session }, Vec::new()));
        }
    }
    Ok(found)
}

fn live(Listed { item, id: session, .. }: Listed) -> LiveSession {
    let status = item["status"].as_u64().unwrap_or(0);
    let cwd = item["workingDirectories"][0].as_str().map(file_path).unwrap_or_default();
    LiveSession {
        busy: Some(status & IN_PROGRESS != 0),
        needs_you: (status & INPUT_NEEDED == INPUT_NEEDED).then(|| "It needs you before it can continue.".into()),
        joins: true,
        ..LiveSession::free(Agent::Copilot, session, cwd)
    }
}

/// They share one limit, so one that hangs neither uses up the time of another nor makes the round longer.
fn ask<T: Send + 'static>(
    user_data: &Path,
    ends: Instant,
    question: impl Fn(Res<Host>) -> Option<T> + Clone + Send + 'static,
) -> impl Iterator<Item = T> {
    ask_each(user_data, ends, question).map(|(_, answer)| answer)
}

/// With the place of the host that each answer is from.
fn ask_each<T: Send + 'static>(
    user_data: &Path,
    ends: Instant,
    question: impl Fn(Res<Host>) -> Option<T> + Clone + Send + 'static,
) -> impl Iterator<Item = (String, T)> {
    let (tell, told) = channel();
    for endpoint in endpoints(user_data) {
        let (tell, question) = (tell.clone(), question.clone());
        std::thread::spawn(move || tell.send((endpoint.place(), question(Host::connect(&endpoint, ends))?)).ok());
    }
    std::iter::from_fn(move || told.recv_timeout(ends.saturating_duration_since(Instant::now())).ok())
}

/// The editor runs a follow-up that begins with one like a typed one.
pub fn commands(user_data: &Path, session: &str) -> Vec<crate::Command> {
    let wanted = session.to_string();
    let listed = ask(user_data, Instant::now() + LIMIT, move |host| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        host.call("completions", json!({ "channel": chat, "kind": "userMessage", "text": "/", "offset": 1 })).ok()
    });
    let command = |item: &Value| {
        let (name, about) = (item["insertText"].as_str()?.trim().strip_prefix('/')?, &item["attachment"]["_meta"]);
        // The editor itself carries out those with an action, such as another permission mode. They would do nothing here.
        let plain = about["action"].is_null() && !name.contains(char::is_whitespace);
        plain.then(|| crate::Command {
            name: name.into(),
            about: about["description"].as_str().unwrap_or_default().into(),
        })
    };
    listed
        .take(1)
        .flat_map(|listed| listed["items"].as_array().into_iter().flatten().filter_map(command).collect::<Vec<_>>())
        .collect()
}

/// Where a model keeps how hard it thinks (VS Code 1.151).
const EFFORT: &str = "thinkingLevel";
/// How the agent works.
const MODE: &str = "mode";
/// What the agent may do without a question. AgentMind changes that only for "Allow all" and back.
const APPROVES: &str = "autoApprove";
const ALL: &str = "autoApprove";

fn setting(mode: &str, values: &Value) -> Value {
    match mode {
        _ if modes::unchecked(mode) => json!({ APPROVES: ALL }),
        _ if values[APPROVES] == ALL => json!({ MODE: mode, APPROVES: "default" }),
        _ => json!({ MODE: mode }),
    }
}

/// The editor answers also when it refused.
fn took(values: &Value, setting: &Value) -> bool {
    setting.as_object().into_iter().flatten().all(|(name, wanted)| values[name] == *wanted)
}

pub fn models(user_data: &Path, session: &str) -> Res<Vec<Model>> {
    let wanted = session.to_string();
    let listed = ask(user_data, Instant::now() + LIMIT, move |host| {
        let mut host = host.ok()?;
        host.chat(&wanted)?;
        Some(host.models().map_err(|e| e.to_string()))
    });
    Ok(listed.take(1).next().ok_or("Open this session in VS Code to choose another model.")??)
}

/// None of an editor that does not say which one the chat is in.
pub fn modes(user_data: &Path, session: &str) -> Res<Modes> {
    let wanted = session.to_string();
    let state = ask(user_data, Instant::now() + LIMIT, move |host| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        host.state(&chat).ok()
    });
    let state = state.take(1).next().ok_or("Open this session in VS Code to choose another mode.")?;
    let (values, levels) =
        (&state["config"]["values"], state["config"]["schema"]["properties"][APPROVES]["enum"].as_array());
    let id = if values[APPROVES] == ALL {
        modes::offered(Agent::Copilot).pop().map(|mode| mode.id)
    } else {
        values[MODE].as_str().map(String::from)
    };
    let Some(now) = id.and_then(|id| modes::known(Agent::Copilot, &id)) else { return Ok(Modes::default()) };
    // An organization can take that level away.
    let frees = values[APPROVES].is_string() && levels.is_none_or(|levels| levels.iter().any(|level| level == ALL));
    let all = modes::offered(Agent::Copilot).into_iter().filter(|mode| frees || !mode.is_unchecked()).collect();
    Ok(Modes {
        now: Some(now),
        all,
        note: if frees { String::new() } else { "VS Code does not offer Allow all here.".into() },
        ..Modes::default()
    })
}

/// The editor would quietly keep its model instead of one that it does not know.
fn fits(models: &[Model], choice: &Choice) -> Res<()> {
    let fits = |model: &Model| {
        choice.model.as_ref().is_none_or(|id| model.id == *id)
            && choice.effort.as_ref().is_none_or(|effort| model.efforts.contains(effort))
    };
    if models.iter().any(fits) {
        Ok(())
    } else {
        Err("VS Code does not offer the chosen model or effort any more, so nothing was sent.".into())
    }
}

fn message(text: &str, pictures: &[Sent], choice: &Choice) -> Value {
    let mut message = json!({ "text": text, "origin": { "kind": "user" } });
    if !pictures.is_empty() {
        message["attachments"] = pictures.iter().map(|(mime, data)| json!({ "type": "embeddedResource", "label": "Picture", "displayKind": "image", "contentType": mime, "data": data })).collect();
    }
    if let Some(id) = &choice.model {
        message["model"] = json!({ "id": id });
        if let Some(effort) = &choice.effort {
            message["model"]["config"] = json!({ EFFORT: effort });
        }
    }
    message
}

/// The editor sends it as a new turn when the current one finishes, and at once when the session is idle. With `now`
/// the running turn reads it. The same `key` replaces a message that still waits there. `go_on` says that the person
/// wants a failed turn repeated, which then goes first. A chosen model belongs to the message, and a chosen mode
/// changes the chat first.
pub fn send(user_data: &Path, session: &str, words: &Words, go_on: bool) -> Res<()> {
    let Words { key, text, now, pictures, choice } = *words;
    modes::check(Agent::Copilot, choice.mode.as_deref())?;
    let (wanted, id, words, choice) =
        (session.to_string(), format!("agentmind-{key}"), text.to_string(), choice.clone());
    let pictures = pictures.to_vec();
    let sent = Arc::new(AtomicBool::new(false));
    let first = sent.clone();
    // All of it on the thread of the question: on Windows nothing else ends a host that takes a request and stays silent.
    let hand_over = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        // This also proves that the chat exists: an action to an unknown channel is quietly dropped.
        let state = match host.state(&chat) {
            Ok(state) => state,
            Err(e) => return Some(Err(e.to_string())),
        };
        let last = state["turns"].as_array().and_then(|turns| turns.last()).unwrap_or(&Value::Null);
        let end = last["responseParts"].as_array().and_then(|parts| parts.last()).unwrap_or(&Value::Null);
        let failed = state["activeTurn"].is_null() && end["kind"] == "error" && end["resumable"] == true;
        if failed && !go_on {
            return Some(Ok(false));
        }
        if choice.model.is_some()
            && let Err(e) = host.models().and_then(|models| fits(&models, &choice))
        {
            return Some(Err(e.to_string()));
        }
        // Two hosts can list the same session.
        if first.swap(true, Ordering::SeqCst) {
            return None;
        }
        if let Some(mode) = &choice.mode
            && let Err(e) = host.set(&chat, &setting(mode, &state["config"]["values"]))
        {
            return Some(Err(e.to_string()));
        }
        let mut message = message(&words, &pictures, &choice);
        // Without its name, the chat would lose the custom agent that the person chose.
        let agent = if state["activeTurn"].is_null() {
            &last["message"]["agent"]
        } else {
            &state["activeTurn"]["message"]["agent"]
        };
        if !agent.is_null() {
            message["agent"] = agent.clone();
        }
        let kind = if now { "steering" } else { "queued" };
        let action = json!({ "type": "chat/pendingMessageSet", "kind": kind, "id": id, "message": message });
        let answer = host.ask("dispatchAction", json!({ "channel": chat, "clientSeq": 2, "action": action })).ok()?;
        if let Err(e) = host.result("dispatchAction", answer) {
            return Some(Err(e.to_string()));
        }
        if failed {
            let again = json!({ "type": "chat/turnResume", "turnId": last["id"] });
            let _ = host.ask("dispatchAction", json!({ "channel": chat, "clientSeq": 3, "action": again }));
        }
        Some(Ok(true))
    };
    match ask(user_data, Instant::now() + LIMIT, hand_over).next() {
        Some(Ok(true)) => Ok(()),
        Some(Ok(false)) => Err(Error::LastTurnFailed),
        Some(Err(why)) => Err(why.into()),
        None if !sent.load(Ordering::SeqCst) => {
            Err("VS Code did not open this session in time, so nothing was sent. Open it there, then send this again."
                .into())
        }
        None if has(user_data, session, key, text) => Ok(()),
        None => Err("VS Code did not answer in time, so this may have arrived. Check before you try again.".into()),
    }
}

/// VS Code would stop whatever runs there, so it is asked for the name of that first. False when the turn was over
/// before.
pub fn stop(user_data: &Path, session: &str, turn: &str) -> Res<bool> {
    let (wanted, turn) = (session.to_string(), turn.to_string());
    let stop = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        let mut stop = || -> Res<bool> {
            let state = host.state(&chat)?;
            let runs = &state["activeTurn"];
            if runs["id"] != *turn {
                return Ok(false);
            }
            let took = runs["startedAt"].as_str().and_then(seconds).map_or(0, |began| (now() - began).max(0) * 1000);
            let action = json!({ "type": "chat/turnCancelled", "turnId": turn, "duration": took });
            host.call("dispatchAction", json!({ "channel": chat, "clientSeq": 1, "action": action })).map(|_| true)
        };
        Some(stop().map_err(|e| e.to_string()))
    };
    let mut last = Err("VS Code does not answer for this session. Stop it there.".to_string());
    // Two hosts can list the same session, and only one of them runs it.
    for answer in ask(user_data, Instant::now() + LIMIT, stop) {
        last = answer;
        if last == Ok(true) {
            break;
        }
    }
    Ok(last?)
}

/// None runs without VS Code.
pub fn runs_turn(user_data: &Path, session: &str, turn: &str) -> Res<bool> {
    let (session, turn) = (session.to_string(), turn.to_string());
    let hosts = endpoints(user_data).len();
    let runs = move |host: Res<Host>| {
        let mut host = match host {
            Err(why) if gone(&why) => return Some(None),
            host => host.ok()?,
        };
        let chat = host.chat(&session)?;
        Some(Some(host.state(&chat).ok()?["activeTurn"]["id"] == *turn))
    };
    let answers: Vec<Option<bool>> = ask(user_data, Instant::now() + LIMIT, runs).collect();
    match answers.iter().flatten().max() {
        None if answers.len() < hosts => Err("VS Code does not answer.".into()),
        runs => Ok(runs == Some(&true)),
    }
}

pub fn permit(user_data: &Path, session: &str, id: &str, answer: &Answer) -> Res<()> {
    let (wanted, id, said) = (session.to_string(), id.to_string(), answer.clone());
    let answer = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        let mut answer = || -> Res<()> {
            let waits = |state: &Value| {
                let parts = state["activeTurn"]["responseParts"].as_array().into_iter().flatten();
                let asks =
                    |part: &Value| live::asks(part).filter(|asked| asked.id == id && asked.takes(&said)).is_some();
                parts.into_iter().find(|part| asks(part)).cloned()
            };
            let state = host.state(&chat)?;
            let part = waits(&state).ok_or(crate::ANSWERED)?;
            let action = live::answering(&part, &state["activeTurn"]["id"], &said).ok_or(crate::ANSWERED)?;
            host.call("dispatchAction", json!({ "channel": chat, "clientSeq": 1, "action": action }))?;
            // It answers also when it refused, so the chat itself has to show it.
            let state = host.state(&chat)?;
            if waits(&state).is_some() { Err("VS Code did not take it. Answer there.".into()) } else { Ok(()) }
        };
        Some(answer().map_err(|e| e.to_string()))
    };
    let mut last = Err("VS Code does not answer for this session. Answer there.".to_string());
    // Two hosts can list the same session, and only one of them runs it.
    for answer in ask(user_data, Instant::now() + LIMIT, answer) {
        last = answer;
        if last.is_ok() {
            break;
        }
    }
    Ok(last?)
}

const STOP_WORK: &str = "vscode.stopBackgroundWork";

fn work(state: &Value) -> impl Iterator<Item = &Value> {
    state["backgroundWork"].as_array().into_iter().flatten().filter(|work| work["kind"] == "shell")
}

fn task(work: &Value) -> Task {
    let text = |name: &str| work[name].as_str().unwrap_or_default();
    let began = work["startedAt"].as_str().and_then(seconds).unwrap_or_default();
    let mut task = Task::new(text("id"), text("label"), text("command"), began);
    if work["_meta"][STOP_WORK] != true {
        task.stays = "VS Code cannot end this from outside. End it there.".into();
    }
    task
}

/// Only those that run. Each has what it printed when its id is in `open`.
pub fn behind(user_data: &Path, session: &str, open: &[String]) -> Res<Vec<Task>> {
    let (wanted, open) = (session.to_string(), open.to_vec());
    let look = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        let state = host.state(&chat).ok()?;
        let mut all = Vec::new();
        for work in work(&state) {
            let mut task = task(work);
            if let Some(terminal) = work["terminal"].as_str().filter(|_| open.contains(&task.id)) {
                let seen = host.call("subscribe", json!({ "channel": terminal })).unwrap_or_default();
                let parts = seen["snapshot"]["state"]["content"].as_array().into_iter().flatten();
                parts.for_each(|part| {
                    task.prints(part["output"].as_str().or(part["value"].as_str()).unwrap_or_default());
                });
            }
            all.push(task);
        }
        Some(all)
    };
    // Two hosts can list the same session, and only one of them runs it.
    let answers: Vec<_> = ask(user_data, Instant::now() + LIMIT, look).collect();
    Ok(answers.into_iter().max_by_key(Vec::len).ok_or("VS Code does not answer for this session. Look there.")?)
}

pub fn end_task(user_data: &Path, session: &str, id: &str) -> Res<()> {
    let (wanted, id) = (session.to_string(), id.to_string());
    let end = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        let mut end = || -> Res<bool> {
            if !work(&host.state(&chat)?).any(|work| work["id"] == *id) {
                return Ok(false);
            }
            host.call("vscode/stopBackgroundWork", json!({ "channel": chat, "chat": chat, "id": id }))?;
            let runs = work(&host.state(&chat)?).any(|work| work["id"] == *id);
            if runs { Err("VS Code did not end this. End it there.".into()) } else { Ok(true) }
        };
        Some(end().map_err(|e| e.to_string()))
    };
    let mut last = Err("VS Code does not answer for this session. End it there.".to_string());
    for answer in ask(user_data, Instant::now() + LIMIT, end) {
        last = answer;
        if last == Ok(true) {
            break;
        }
    }
    Ok(last.map(drop)?)
}

/// It waits there, or is what the chat works on now.
fn has(user_data: &Path, session: &str, key: &str, text: &str) -> bool {
    let (wanted, id, words) = (session.to_string(), format!("agentmind-{key}"), text.to_string());
    let look = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        let state = host.state(&chat).ok()?;
        let waits =
            state["queuedMessages"].as_array().is_some_and(|all| all.iter().any(|message| message["id"] == *id));
        (waits || state["activeTurn"]["message"]["text"] == *words).then_some(())
    };
    ask(user_data, Instant::now() + LIMIT, look).next().is_some()
}

fn find(user_data: &Path, session: &str) -> Option<(Host, String)> {
    let wanted = session.to_string();
    let find = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        Some((host, chat))
    };
    ask(user_data, Instant::now() + LIMIT, find).next()
}

/// The transcript lies under this id. The editor gives a session an id of its own and names Copilot's only in the chat,
/// beside what each answer used, so there is none before the model has answered once.
fn copilot_id(chat: &Value) -> Option<String> {
    let state = &chat["snapshot"]["state"];
    let turns = state["turns"].as_array().into_iter().flatten().chain([&state["activeTurn"]]);
    turns.rev().find_map(|turn| used_by(&turn["usage"]))
}

fn used_by(usage: &Value) -> Option<String> {
    usage["_meta"]["vscode.modelCall"]["sdkSessionId"].as_str().filter(|id| crate::is_id(id)).map(String::from)
}

fn file_path(uri: &str) -> String {
    let path = uri.strip_prefix("file://").unwrap_or(uri);
    let (mut out, mut i) = (Vec::with_capacity(path.len()), 0);
    while let Some(&byte) = path.as_bytes().get(i) {
        let coded = path.get(i + 1..i + 3).filter(|_| byte == b'%').and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(coded.unwrap_or(byte));
        i += if coded.is_some() { 3 } else { 1 };
    }
    let path = String::from_utf8_lossy(&out).into_owned();
    // `file:///c:/work` names a Windows folder.
    path.strip_prefix('/').filter(|rest| rest.as_bytes().get(1) == Some(&b':')).map_or(path.clone(), str::to_string)
}

/// By host and chat. Reading a chat to find Copilot's id is slow and the id stays, so it is done once.
static IDS: Mutex<BTreeMap<[String; 2], String>> = Mutex::new(BTreeMap::new());
