//! GitHub Copilot sessions inside VS Code, through VS Code's own Agent Host Protocol: a JSON-RPC conversation over a
//! WebSocket to the editor. The editor publishes where to connect and a token in its user data folder.

mod begin;
mod fork;
mod live;
mod size;
#[cfg(test)]
mod tests;

pub use begin::{OFF, models_here, start};
pub use fork::{Keep, Said, fork};
pub use live::listen;
pub use size::sizes;

use crate::local::{LIMIT, Limited, Timed, Until, connect, gone};
use crate::{Agent, LiveSession, Res, Sent};
use agentmind::live::{now, seconds};
use agentmind::models::{self, Choice, Model, is_id};
use agentmind::modes::{self, Modes};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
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

/// Where one running editor or agent host listens. The token is a secret and is never written anywhere.
struct Endpoint {
    path: Option<String>,
    address: Option<String>,
    token: String,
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
        let Ok(file) = std::fs::read(&path).map(|bytes| serde_json::from_slice::<Value>(&bytes).unwrap_or_default()) else { continue };
        if file["schemaVersion"] != 2 {
            continue;
        }
        let endpoint = &file["endpoint"];
        let address = endpoint["host"].as_str().zip(endpoint["port"].as_u64()).map(|(host, port)| format!("{host}:{port}"));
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
    ask(user_data, Instant::now() + LIMIT, |host| (!host.is_err_and(|e| gone(&*e))).then_some(())).next().is_some()
}

/// The Copilot sessions every running editor lists, with what they are doing. An error when none of those that run answers.
/// Those in `finished`, with their folders, come too when the editor still has them.
// shortcut: the sessions of one that does not answer count as finished while another one answers.
pub fn sessions(user_data: &Path, finished: &[(String, String)]) -> Res<Vec<LiveSession>> {
    let (hosts, finished) = (endpoints(user_data).len(), finished.to_vec());
    let answers: Vec<_> = ask(user_data, Instant::now() + LIMIT, move |host| match host {
        Ok(mut host) => Some(host.sessions(&finished).ok()),
        Err(e) => Some(gone(&*e).then(Vec::new)),
    })
    .collect();
    if hosts > 0 && !answers.iter().flatten().any(|listed| !listed.is_empty()) && answers.iter().flatten().count() < hosts {
        return Err("VS Code does not answer.".into());
    }
    let live = answers.into_iter().flatten().flatten().map(|(item, session, _)| {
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
    });
    Ok(live.collect())
}

/// Asks every host at the same time and gives the answers as they come. They share one limit, so one that hangs neither
/// uses up the time of another nor makes the round longer.
fn ask<T: Send + 'static>(user_data: &Path, ends: Instant, question: impl Fn(Res<Host>) -> Option<T> + Clone + Send + 'static) -> impl Iterator<Item = T> {
    let (tell, told) = channel();
    for endpoint in endpoints(user_data) {
        let (tell, question) = (tell.clone(), question.clone());
        std::thread::spawn(move || tell.send(question(Host::connect(&endpoint, ends))?).ok());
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
        plain.then(|| crate::Command { name: name.into(), about: about["description"].as_str().unwrap_or_default().into() })
    };
    listed.take(1).flat_map(|listed| listed["items"].as_array().into_iter().flatten().filter_map(command).collect::<Vec<_>>()).collect()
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

/// The models that the editor with this session offers for it.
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
        Some(host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } })).ok()?["snapshot"]["state"].take())
    });
    let state = state.take(1).next().ok_or("Open this session in VS Code to choose another mode.")?;
    let (values, levels) = (&state["config"]["values"], state["config"]["schema"]["properties"][APPROVES]["enum"].as_array());
    let id = if values[APPROVES] == ALL { modes::offered(Agent::Copilot).pop().map(|mode| mode.id) } else { values[MODE].as_str().map(String::from) };
    let Some(now) = id.and_then(|id| modes::known(Agent::Copilot, &id)) else { return Ok(Modes::default()) };
    // An organization can take that level away.
    let frees = values[APPROVES].is_string() && levels.is_none_or(|levels| levels.iter().any(|level| level == ALL));
    let all = modes::offered(Agent::Copilot).into_iter().filter(|mode| frees || !mode.is_unchecked()).collect();
    Ok(Modes { now: Some(now), all, note: if frees { String::new() } else { "VS Code does not offer Allow all here.".into() } })
}

/// The last turn of the chat ended with an error that VS Code can repeat, such as used-up credit. Until somebody does
/// that, it starts nothing that waits there, so nothing was sent.
#[derive(Debug)]
pub struct Failed;

impl std::error::Error for Failed {}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("The last turn ended with an error.")
    }
}

/// The editor would quietly keep its model instead of one that it does not know.
fn fits(models: &[Model], choice: &Choice) -> Res<()> {
    let fits = |model: &Model| choice.model.as_ref().is_none_or(|id| model.id == *id) && choice.effort.as_ref().is_none_or(|effort| model.efforts.contains(effort));
    if models.iter().any(fits) { Ok(()) } else { Err("VS Code does not offer the chosen model or effort any more, so nothing was sent.".into()) }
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
#[expect(clippy::too_many_arguments, reason = "all that a message can have")]
pub fn send(user_data: &Path, session: &str, key: &str, text: &str, now: bool, go_on: bool, pictures: &[Sent], choice: &Choice) -> Res<()> {
    modes::check(Agent::Copilot, choice.mode.as_deref())?;
    let (wanted, id, words, choice) = (session.to_string(), format!("agentmind-{key}"), text.to_string(), choice.clone());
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
        if choice.model.is_some() && let Err(e) = host.models().and_then(|models| fits(&models, &choice)) {
            return Some(Err(e.to_string()));
        }
        // Two hosts can list the same session.
        if first.swap(true, Ordering::SeqCst) {
            return None;
        }
        if let Some(mode) = &choice.mode && let Err(e) = host.set(&chat, &setting(mode, &state["config"]["values"])) {
            return Some(Err(e.to_string()));
        }
        let mut message = message(&words, &pictures, &choice);
        // Without its name, the chat would lose the custom agent that the person chose.
        let agent = if state["activeTurn"].is_null() { &last["message"]["agent"] } else { &state["activeTurn"]["message"]["agent"] };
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
        Some(Ok(false)) => Err(Failed.into()),
        Some(Err(why)) => Err(why.into()),
        None if !sent.load(Ordering::SeqCst) => Err("VS Code is not running this session now. Open it there to send a follow-up.".into()),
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
    let mut last = Err("VS Code is not running this session now. Stop it there.".to_string());
    // Two hosts can list the same session, and only one of them runs it.
    for answer in ask(user_data, Instant::now() + LIMIT, stop) {
        last = answer;
        if last == Ok(true) {
            break;
        }
    }
    Ok(last?)
}

/// Answers what the session asks before it uses a tool, only this once.
pub fn permit(user_data: &Path, session: &str, id: &str, yes: bool) -> Res<()> {
    let (wanted, id) = (session.to_string(), id.to_string());
    let answer = move |host: Res<Host>| {
        let mut host = host.ok()?;
        let chat = host.chat(&wanted)?;
        let mut answer = || -> Res<()> {
            let view = json!({ "channel": chat, "view": { "turns": 1 } });
            let waits = |state: &Value| {
                let calls = state["activeTurn"]["responseParts"].as_array().into_iter().flatten().map(|part| &part["toolCall"]);
                let asks = |call: &&Value| {
                    let text = |name: &str| call[name].as_str().unwrap_or_default();
                    let asked = live::wants(text("toolCallId"), text("toolName"), call);
                    call["status"] == "pending-confirmation" && asked.id == id && asked.open
                };
                calls.into_iter().find(asks).cloned()
            };
            let state = host.call("subscribe", view.clone())?["snapshot"]["state"].take();
            let call = waits(&state).ok_or(crate::ANSWERED)?;
            let mut action = json!({ "type": "chat/toolCallConfirmed", "turnId": state["activeTurn"]["id"], "toolCallId": call["toolCallId"], "approved": yes });
            let said = if yes { ("confirmed", "user-action") } else { ("reason", "denied") };
            action[said.0] = said.1.into();
            if let Some(option) = live::option(&call, if yes { "approve" } else { "deny" }).filter(|option| !option.is_null()) {
                action["selectedOptionId"] = option;
            }
            host.call("dispatchAction", json!({ "channel": chat, "clientSeq": 1, "action": action }))?;
            // It answers also when it refused, so the chat itself has to show it.
            let state = host.call("subscribe", view)?["snapshot"]["state"].take();
            if waits(&state).is_some() { Err("VS Code did not take it. Answer there.".into()) } else { Ok(()) }
        };
        Some(answer().map_err(|e| e.to_string()))
    };
    let mut last = Err("VS Code is not running this session now. Answer there.".to_string());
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
        let state = host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } })).ok()?["snapshot"]["state"].take();
        let waits = state["queuedMessages"].as_array().is_some_and(|all| all.iter().any(|message| message["id"] == *id));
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

/// One JSON-RPC conversation over a WebSocket, after the handshake. Codex's server speaks the same way.
pub struct Host {
    /// For what goes wrong.
    app: &'static str,
    /// Its address or the path of its socket.
    name: String,
    pub stream: BufReader<Box<dyn Stream>>,
    next_id: u64,
}

pub trait Stream: Read + Write + Send + Until {}
impl<T: Read + Write + Send + Until> Stream for T {}

impl Host {
    fn connect(endpoint: &Endpoint, ends: Instant) -> Res<Self> {
        let (name, stream): (_, Box<dyn Stream>) = match (&endpoint.address, &endpoint.path) {
            (Some(address), _) => (address, Box::new(connect(address, ends)?)),
            (None, Some(path)) => (path, Box::new(Timed::new(socket(path)?, ends)?)),
            (None, None) => return Err("the endpoint names no address".into()),
        };
        // The token goes in the query, as the editor requires.
        let mut host = Self::open("VS Code", name.clone(), stream, &format!("/?tkn={}", endpoint.token))?;
        // The host takes a second connection with the same id for the first one that comes back.
        static CLIENTS: AtomicU32 = AtomicU32::new(0);
        let client = format!("agentmind-{}-{}", std::process::id(), CLIENTS.fetch_add(1, Ordering::Relaxed));
        let params = json!({
            "channel": "ahp-root://", "protocolVersions": VERSIONS, "clientId": client,
            "clientInfo": { "name": "AgentMind", "version": env!("CARGO_PKG_VERSION") }, "initialSubscriptions": []
        });
        host.call("initialize", params)?;
        Ok(host)
    }

    /// The WebSocket opening handshake. The key only has to be 16 bytes: it guards against caches, which a connection on
    /// this computer does not pass.
    pub fn open(app: &'static str, name: String, stream: Box<dyn Stream>, path: &str) -> Res<Self> {
        let mut host = Self { app, name, stream: BufReader::new(stream), next_id: 0 };
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: YWdlbnRtaW5kLWNsaWVudA==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        host.stream.get_mut().write_all(request.as_bytes())?;
        let mut line = String::new();
        let mut head = host.stream.by_ref().take(1 << 16);
        head.read_line(&mut line)?;
        if !line.contains(" 101 ") {
            return Err(format!("{app} refused the connection: {}", line.trim()).into());
        }
        while line != "\r\n" {
            line.clear();
            if head.read_line(&mut line)? == 0 {
                return Err(format!("{app} closed the connection").into());
            }
        }
        Ok(host)
    }

    /// The chat of a session that `sessions` found, or that is open.
    fn chat(&mut self, session: &str) -> Option<String> {
        let known = held(&IDS).iter().find(|(key, id)| key[0] == self.name && *id == session).map(|(key, _)| key[1].clone());
        known.or_else(|| self.sessions(&[]).ok()?.into_iter().find(|(_, id, _)| id == session).map(|(_, _, chat)| chat))
    }

    /// The session that has a chat.
    fn owner(&mut self, chat: &str) -> Option<String> {
        let listed = self.call("listSessions", json!({ "channel": "ahp-root://", "limit": 500 })).ok()?;
        let has = |item: &&Value| fork::chats(item).iter().any(|(known, _)| known == chat);
        listed["items"].as_array()?.iter().find(has)?["resource"].as_str().map(String::from)
    }

    /// Changes the settings of a chat, as `setting` gives them.
    fn set(&mut self, chat: &str, setting: &Value) -> Res<()> {
        let action = json!({ "type": "chat/configChanged", "config": setting });
        let _ = self.ask("dispatchAction", json!({ "channel": chat, "clientSeq": 1, "action": action }));
        let now = self.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } })).unwrap_or_default();
        if took(&now["snapshot"]["state"]["config"]["values"], setting) { Ok(()) } else { Err("VS Code did not change the mode, so nothing was sent.".into()) }
    }

    /// The models for Copilot, as the editor describes them.
    fn offers(&mut self) -> Res<Vec<Value>> {
        let root = self.call("subscribe", json!({ "channel": "ahp-root://" }))?;
        let agents = root["snapshot"]["state"]["agents"].as_array().ok_or("VS Code did not list its models in a form AgentMind can read.")?;
        let copilot = agents.iter().find(|agent| agent["provider"] == "copilotcli");
        Ok(copilot.and_then(|agent| agent["models"].as_array()).cloned().unwrap_or_default())
    }

    /// What it offers for Copilot, in its own order.
    fn models(&mut self) -> Res<Vec<Model>> {
        let model = |row: &Value| {
            let id = row["id"].as_str().filter(|id| is_id(id) && row["policyState"] != "disabled")?;
            let effort = &row["configSchema"]["properties"][EFFORT];
            let efforts: Vec<String> = effort["enum"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|id| is_id(id)).map(String::from).collect();
            let usual = effort["default"].as_str().filter(|usual| efforts.iter().any(|known| known == usual)).map(String::from);
            Some(Model { id: id.into(), name: models::name(id), efforts, effort: usual })
        };
        Ok(self.offers()?.iter().filter_map(model).collect())
    }

    /// The open Copilot sessions: what the host says about each, Copilot's own id for it and its chat. The host lists
    /// every session it ever had, so an idle one counts as open for a day, like in OpenCode. Those in `finished` are
    /// looked for among the older ones of the same folder.
    fn sessions(&mut self, finished: &[(String, String)]) -> Res<Vec<(Value, String, String)>> {
        let listed = self.call("listSessions", json!({ "channel": "ahp-root://", "limit": 500 }))?;
        let clock = rusqlite::Connection::open_in_memory()?;
        let mut recent = clock.prepare("SELECT coalesce(unixepoch(?1) > unixepoch() - 86400, 0)")?;
        let mut found = Vec::new();
        for item in listed["items"].as_array().into_iter().flatten().filter(|item| item["provider"] == "copilotcli") {
            let folder = item["workingDirectories"][0].as_str().map(file_path).unwrap_or_default();
            let wanted = |id: &str| finished.iter().any(|(session, cwd)| Path::new(cwd) == Path::new(&folder) && (id.is_empty() || session == id));
            let new: bool = recent.query_row([item["modifiedAt"].as_str()], |r| r.get(0))?;
            for (chat, status) in fork::chats(item) {
                let open = status & IN_PROGRESS != 0 || new;
                if !(open || wanted("")) || (status | item["status"].as_u64().unwrap_or(0)) & ARCHIVED != 0 {
                    continue;
                }
                let key = [self.name.clone(), chat.clone()];
                // Empty for an old one without an answer, which has no id.
                let known = held(&IDS).get(&key).cloned().filter(|id| !open || !id.is_empty());
                let id = known.or_else(|| {
                    let read = self.call("subscribe", json!({ "channel": chat })).ok()?;
                    fork::own_id(self, &read).or_else(|| (!open).then(String::new))
                });
                let Some(id) = id else { continue };
                held(&IDS).insert(key, id.clone());
                if !id.is_empty() && (open || wanted(&id)) {
                    let mut item = item.clone();
                    item["status"] = status.into();
                    found.push((item, id, chat));
                }
            }
        }
        Ok(found)
    }

    pub fn call(&mut self, method: &str, params: Value) -> Res<Value> {
        let answer = self.ask(method, params)?;
        self.result(method, answer)
    }

    /// What a request gave, or why it was refused.
    pub fn result(&self, method: &str, mut answer: Value) -> Res<Value> {
        match answer.get("error") {
            Some(error) => Err(format!("{} refused {method}: {}", self.app, error["message"].as_str().unwrap_or("no reason given")).into()),
            None => Ok(answer["result"].take()),
        }
    }

    /// One JSON-RPC request and its answer. What else arrives in between is left aside, also a question of the other side,
    /// which counts its own ids.
    pub fn ask(&mut self, method: &str, params: Value) -> Res<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string())?;
        loop {
            let message = self.read()?;
            if message["id"] == id && message["method"].is_null() {
                return Ok(message);
            }
        }
    }

    /// Sends one text frame. A client masks every frame; the mask need not be hard to guess.
    pub fn write(&mut self, text: &str) -> std::io::Result<()> {
        let mask = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos()) ^ self.next_id as u32).to_le_bytes();
        let mut frame = vec![0x81];
        match text.len() {
            n if n < 126 => frame.push(0x80 | n as u8),
            n if n < 1 << 16 => frame.extend([0x80 | 126].into_iter().chain((n as u16).to_be_bytes())),
            n => frame.extend([0x80 | 127].into_iter().chain((n as u64).to_be_bytes())),
        }
        frame.extend(mask);
        frame.extend(text.bytes().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream.get_mut().write_all(&frame)
    }

    /// Reads the next text message, answering pings and joining a message the host split into pieces.
    pub fn read(&mut self) -> Res<Value> {
        let mut text = Vec::new();
        loop {
            if let Some(message) = self.next(&mut text)? {
                return Ok(message);
            }
        }
    }

    /// One piece of what the host sends. `text` keeps a message until its last piece is there.
    pub fn next(&mut self, text: &mut Vec<u8>) -> Res<Option<Value>> {
        let mut head = [0; 2];
        self.stream.read_exact(&mut head)?;
        let (fin, opcode, masked) = (head[0] & 0x80 != 0, head[0] & 0x0f, head[1] & 0x80 != 0);
        let length = match head[1] & 0x7f {
            126 => {
                let mut n = [0; 2];
                self.stream.read_exact(&mut n)?;
                u16::from_be_bytes(n) as usize
            }
            127 => {
                let mut n = [0; 8];
                self.stream.read_exact(&mut n)?;
                u64::from_be_bytes(n) as usize
            }
            n => n as usize,
        };
        if length > LARGEST - text.len() {
            return Err(format!("{} sent more than fits in memory", self.app).into());
        }
        let mut mask = [0; 4];
        if masked {
            self.stream.read_exact(&mut mask)?;
        }
        let mut payload = vec![0; length];
        self.stream.read_exact(&mut payload)?;
        if masked {
            payload.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
        }
        match opcode {
            0x8 => return Err(format!("{} closed the connection", self.app).into()),
            0x9 => {
                let mut pong = vec![0x8a, 0x80 | payload.len() as u8, 0, 0, 0, 0];
                pong.extend(&payload);
                self.stream.get_mut().write_all(&pong)?;
            }
            0x1 | 0x0 => {
                text.extend(payload);
                if fin {
                    return Ok(Some(serde_json::from_slice(&std::mem::take(text))?));
                }
            }
            _ => {}
        }
        Ok(None)
    }
}

#[cfg(unix)]
fn socket(path: &str) -> std::io::Result<impl Limited + use<>> {
    std::os::unix::net::UnixStream::connect(path)
}

/// A named pipe, which Windows opens like a file.
#[cfg(windows)]
fn socket(path: &str) -> std::io::Result<impl Limited + use<>> {
    std::fs::OpenOptions::new().read(true).write(true).open(path)
}
