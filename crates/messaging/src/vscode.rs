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

use crate::local::{LIMIT, gone};
use crate::{Agent, Error, LiveSession, Res, Sent, Words};
use agentmind::live::{Answer, now, seconds};
use agentmind::models::{Choice, Model};
use agentmind::modes::{self, Modes};
pub use host::{Host, Listed};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

/// The largest message that is read. A chat comes in one piece and can be long.
const LARGEST: usize = 64 << 20;
/// The protocol versions this client speaks, most preferred first. The editor picks one or refuses.
const VERSIONS: [&str; 3] = ["1.1.0", "1.0.0", "0.1.0"];
/// Session status bits, from the protocol.
const IN_PROGRESS: u64 = 8;
const INPUT_NEEDED: u64 = 24;
const ARCHIVED: u64 = 64;

/// The sessions that each editor listed last, by where it listens.
static LAST: Mutex<BTreeMap<String, Vec<LiveSession>>> = Mutex::new(BTreeMap::new());

/// Where one running editor or agent host listens. The token is a secret and is never written anywhere.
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

/// Every endpoint the editor published, from `agent-host/local-endpoint/entries/*.json`. A stale entry fails to
/// connect, which costs nothing more than a refused connection.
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

/// Whether a transcript is from VS Code. The terminal's own sessions lie in the same place, and VS Code does not go on
/// with them. Copilot names the program in a file of its own beside it.
pub fn wrote(transcript: &Path) -> bool {
    let about = std::fs::read_to_string(transcript.with_file_name("workspace.yaml")).unwrap_or_default();
    about.lines().any(|line| line.strip_prefix("client_name:").is_some_and(|name| name.trim() == "vscode-agent-host"))
}

/// Whether an editor runs that can take a follow-up, also one that does not answer now.
pub fn runs(user_data: &Path) -> bool {
    ask(user_data, Instant::now() + LIMIT, |host| (!host.is_err_and(|e| gone(&e))).then_some(())).next().is_some()
}

/// The Copilot sessions every running editor lists, with what they are doing. An error when none of those that run answers.
/// Of one that is silent while another answers, those that it listed last are still open, and nobody knows what they do.
/// Those in `finished`, with their folders, come too when the editor still has them.
pub fn sessions(user_data: &Path, finished: &[(String, String)]) -> Res<Vec<LiveSession>> {
    let (hosts, finished) = (endpoints(user_data), finished.to_vec());
    let all = finished.is_empty();
    let answers: BTreeMap<String, Vec<LiveSession>> =
        ask_each(user_data, Instant::now() + LIMIT, move |host| match host {
            Ok(mut host) => host.sessions(&finished).ok(),
            Err(e) => gone(&e).then(Vec::new),
        })
        .map(|(place, listed)| (place, listed.into_iter().map(live).collect()))
        .collect();
    if answers.values().all(Vec::is_empty) && answers.len() < hosts.len() {
        return Err("VS Code does not answer.".into());
    }
    let mut last = held(&LAST);
    let silent = hosts.iter().map(Endpoint::place).filter(|place| !answers.contains_key(place));
    let silent: Vec<_> = silent.filter_map(|place| last.get(&place)).flatten().cloned().collect();
    if all {
        // Else some of them are finished.
        last.extend(answers.clone());
    }
    let mut found: Vec<_> = answers.into_values().flatten().collect();
    for session in silent {
        if found.iter().all(|known| known.session != session.session) {
            found.push(LiveSession { busy: None, joins: false, ..session });
        }
    }
    Ok(found)
}

fn live(Listed { item, id: session, .. }: Listed) -> LiveSession {
    let status = item["status"].as_u64().unwrap_or(0);
    LiveSession {
        agent: Agent::Copilot,
        session,
        cwd: item["workingDirectories"][0].as_str().map(file_path).unwrap_or_default(),
        busy: Some(status & IN_PROGRESS != 0),
        started_at: None,
        needs_you: (status & INPUT_NEEDED == INPUT_NEEDED).then(|| "It needs you before it can continue.".into()),
        can_send: true,
        blocked: None,
        joins: true,
    }
}

/// Asks every host at the same time and gives the answers as they come. They share one limit, so one that hangs neither
/// uses up the time of another nor makes the round longer.
fn ask<T: Send + 'static>(
    user_data: &Path,
    ends: Instant,
    question: impl Fn(Res<Host>) -> Option<T> + Clone + Send + 'static,
) -> impl Iterator<Item = T> {
    ask_each(user_data, ends, question).map(|(_, answer)| answer)
}

/// The same, with the place of the host that each answer is from.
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

/// What the editor offers after a `/` in the session's chat. It runs a follow-up that begins with one like a typed one.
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
/// Where a chat keeps how the agent works.
const MODE: &str = "mode";
/// Where it keeps what the agent may do without a question. AgentMind changes that only for "Allow all" and back.
const APPROVES: &str = "autoApprove";
const ALL: &str = "autoApprove";

/// A mode in the words of the editor, for a chat with these `values`.
fn setting(mode: &str, values: &Value) -> Value {
    match mode {
        _ if modes::unchecked(mode) => json!({ APPROVES: ALL }),
        _ if values[APPROVES] == ALL => json!({ MODE: mode, APPROVES: "default" }),
        _ => json!({ MODE: mode }),
    }
}

/// Whether a chat with these `values` has taken over a `setting`. The editor answers also when it refused.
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

/// The modes of a session's chat. An editor that has none does not say which it is in.
pub fn modes(user_data: &Path, session: &str) -> Res<Modes> {
    let wanted = session.to_string();
    let state = ask(user_data, Instant::now() + LIMIT, move |host| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        Some(
            host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } })).ok()?["snapshot"]["state"]
                .take(),
        )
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

/// Queues a follow-up in the session's chat. The editor sends it as a new turn when the current one finishes, and at once
/// when the session is idle. With `now` the running turn reads it. The same `key` replaces a message that still waits there.
/// `go_on` says that the person wants a failed turn repeated, which then goes first. A chosen model belongs to the
/// message, and the editor changes the one of the chat with the turn that it begins. A chosen mode changes the chat first.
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
        let state = match host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } })) {
            Ok(mut answer) => answer["snapshot"]["state"].take(),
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

/// Ends the turn with this name in the session's chat. VS Code would stop whatever runs there, so it is asked for the name
/// of that first. False when it was over before.
pub fn stop(user_data: &Path, session: &str, turn: &str) -> Res<bool> {
    let (wanted, turn) = (session.to_string(), turn.to_string());
    let stop = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        let mut stop = || -> Res<bool> {
            let got = host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } }))?;
            let runs = &got["snapshot"]["state"]["activeTurn"];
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

/// Whether the turn with this name still runs in the session's chat. None does without VS Code.
pub fn runs_turn(user_data: &Path, session: &str, turn: &str) -> Res<bool> {
    let (session, turn) = (session.to_string(), turn.to_string());
    let hosts = endpoints(user_data).len();
    let runs = move |host: Res<Host>| {
        let mut host = match host {
            Err(why) if gone(&why) => return Some(None),
            host => host.ok()?,
        };
        let chat = host.chat(&session)?;
        let got = host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } })).ok()?;
        Some(Some(got["snapshot"]["state"]["activeTurn"]["id"] == *turn))
    };
    let answers: Vec<Option<bool>> = ask(user_data, Instant::now() + LIMIT, runs).collect();
    match answers.iter().flatten().max() {
        None if answers.len() < hosts => Err("VS Code does not answer.".into()),
        runs => Ok(runs == Some(&true)),
    }
}

/// Answers what the session asks before it uses a tool.
pub fn permit(user_data: &Path, session: &str, id: &str, answer: &Answer) -> Res<()> {
    let (wanted, id, said) = (session.to_string(), id.to_string(), answer.clone());
    let answer = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        let mut answer = || -> Res<()> {
            let view = json!({ "channel": chat, "view": { "turns": 1 } });
            let waits = |state: &Value| {
                let parts = state["activeTurn"]["responseParts"].as_array().into_iter().flatten();
                let asks =
                    |part: &Value| live::asks(part).filter(|asked| asked.id == id && asked.takes(&said)).is_some();
                parts.into_iter().find(|part| asks(part)).cloned()
            };
            let state = host.call("subscribe", view.clone())?["snapshot"]["state"].take();
            let part = waits(&state).ok_or(crate::ANSWERED)?;
            let action = live::answering(&part, &state["activeTurn"]["id"], &said).ok_or(crate::ANSWERED)?;
            host.call("dispatchAction", json!({ "channel": chat, "clientSeq": 1, "action": action }))?;
            // It answers also when it refused, so the chat itself has to show it.
            let state = host.call("subscribe", view)?["snapshot"]["state"].take();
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

/// Whether a follow-up waits in the session's chat, or is what it works on now.
fn has(user_data: &Path, session: &str, key: &str, text: &str) -> bool {
    let (wanted, id, words) = (session.to_string(), format!("agentmind-{key}"), text.to_string());
    let look = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        let state =
            host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } })).ok()?["snapshot"]["state"]
                .take();
        let waits =
            state["queuedMessages"].as_array().is_some_and(|all| all.iter().any(|message| message["id"] == *id));
        (waits || state["activeTurn"]["message"]["text"] == *words).then_some(())
    };
    ask(user_data, Instant::now() + LIMIT, look).next().is_some()
}

/// The host that has the session, and its chat.
fn find(user_data: &Path, session: &str) -> Option<(Host, String)> {
    let wanted = session.to_string();
    let find = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        Some((host, chat))
    };
    ask(user_data, Instant::now() + LIMIT, find).next()
}

/// The id Copilot files the transcript under. The editor gives a session an id of its own and names Copilot's only
/// in the chat, beside what each answer used, so there is none before the model has answered once.
fn copilot_id(chat: &Value) -> Option<String> {
    let state = &chat["snapshot"]["state"];
    let turns = state["turns"].as_array().into_iter().flatten().chain([&state["activeTurn"]]);
    turns.rev().find_map(|turn| used_by(&turn["usage"]))
}

/// The same id in what one answer used.
fn used_by(usage: &Value) -> Option<String> {
    usage["_meta"]["vscode.modelCall"]["sdkSessionId"].as_str().filter(|id| crate::is_id(id)).map(String::from)
}

/// A `file:` URI as a path.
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

/// Copilot's id for each chat of each host. Reading a chat to find it is slow and the id stays, so it is done once.
static IDS: Mutex<BTreeMap<[String; 2], String>> = Mutex::new(BTreeMap::new());

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}
