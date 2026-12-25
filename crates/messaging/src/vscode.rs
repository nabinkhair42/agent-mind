//! GitHub Copilot sessions inside VS Code, through VS Code's own Agent Host Protocol: a JSON-RPC conversation over a
//! WebSocket to the editor. The editor publishes where to connect and a token in its user data folder.

mod live;

pub use live::listen;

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
/// Where a chat keeps how the agent works. What it may do without a question is another value, `autoApprove`, and stays.
const MODE: &str = "mode";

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
    let now = state["config"]["values"][MODE].as_str().and_then(|id| modes::known(Agent::Copilot, id));
    Ok(Modes { all: if now.is_some() { modes::offered(Agent::Copilot) } else { Vec::new() }, now })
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

/// Queues a follow-up in the session's chat. The editor sends it as a new turn when the current one finishes, and at once
/// when the session is idle. With `now` the running turn reads it. The same `key` replaces a message that still waits there.
/// `go_on` says that the person wants a failed turn repeated, which then goes first. A chosen model belongs to the
/// message, and the editor changes the one of the chat with the turn that it begins. A chosen mode changes the chat first.
#[allow(clippy::too_many_arguments)]
pub fn send(user_data: &Path, session: &str, key: &str, text: &str, now: bool, go_on: bool, pictures: &[Sent], choice: &Choice) -> Res<()> {
    modes::check(Agent::Copilot, choice.mode.as_deref())?;
    let (wanted, id, words, choice) = (session.to_string(), format!("agentmind-{key}"), text.to_string(), choice.clone());
    let attached: Vec<Value> = pictures.iter().map(|(mime, data)| json!({ "type": "embeddedResource", "label": "Picture", "displayKind": "image", "contentType": mime, "data": data })).collect();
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
        // The editor would quietly keep its model instead of one that it does not know.
        if let Some(id) = &choice.model {
            let models = match host.models() {
                Ok(models) => models,
                Err(e) => return Some(Err(e.to_string())),
            };
            let fits = |model: &Model| model.id == *id && choice.effort.as_ref().is_none_or(|effort| model.efforts.contains(effort));
            if !models.iter().any(fits) {
                return Some(Err("VS Code does not offer the chosen model or effort any more, so nothing was sent.".into()));
            }
        }
        // Two hosts can list the same session.
        if first.swap(true, Ordering::SeqCst) {
            return None;
        }
        if let Some(mode) = &choice.mode {
            let action = json!({ "type": "chat/configChanged", "config": { MODE: mode } });
            let _ = host.ask("dispatchAction", json!({ "channel": chat, "clientSeq": 1, "action": action }));
            // It answers also when it refused, so the chat itself has to show it.
            let now = host.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } })).unwrap_or_default();
            if now["snapshot"]["state"]["config"]["values"][MODE] != mode.as_str() {
                return Some(Err("VS Code did not change the mode, so nothing was sent.".into()));
            }
        }
        let mut message = json!({ "text": words, "origin": { "kind": "user" } });
        if !attached.is_empty() {
            message["attachments"] = attached.clone().into();
        }
        // Without its name, the chat would lose the custom agent that the person chose.
        let agent = if state["activeTurn"].is_null() { &last["message"]["agent"] } else { &state["activeTurn"]["message"]["agent"] };
        if !agent.is_null() {
            message["agent"] = agent.clone();
        }
        if let Some(id) = &choice.model {
            message["model"] = json!({ "id": id });
            if let Some(effort) = &choice.effort {
                message["model"]["config"] = json!({ EFFORT: effort });
            }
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
/// in the chat, beside what each answer used, so there is none before the first answer.
fn copilot_id(chat: &Value) -> Option<String> {
    let turns = chat["snapshot"]["state"]["turns"].as_array()?;
    let id = turns.iter().rev().find_map(|turn| turn["usage"]["_meta"]["vscode.modelCall"]["sdkSessionId"].as_str())?;
    Some(id.to_string())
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

    /// What it offers for Copilot, in its own order.
    fn models(&mut self) -> Res<Vec<Model>> {
        let root = self.call("subscribe", json!({ "channel": "ahp-root://" }))?;
        let agents = root["snapshot"]["state"]["agents"].as_array().ok_or("VS Code did not list its models in a form AgentMind can read.")?;
        let copilot = agents.iter().find(|agent| agent["provider"] == "copilotcli");
        let model = |row: &Value| {
            let id = row["id"].as_str().filter(|id| is_id(id) && row["policyState"] != "disabled")?;
            let effort = &row["configSchema"]["properties"][EFFORT];
            let efforts: Vec<String> = effort["enum"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|id| is_id(id)).map(String::from).collect();
            let usual = effort["default"].as_str().filter(|usual| efforts.iter().any(|known| known == usual)).map(String::from);
            Some(Model { id: id.into(), name: models::name(id), efforts, effort: usual })
        };
        Ok(copilot.and_then(|agent| agent["models"].as_array()).into_iter().flatten().filter_map(model).collect())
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
            let status = item["status"].as_u64().unwrap_or(0);
            let open = status & IN_PROGRESS != 0 || recent.query_row([item["modifiedAt"].as_str()], |r| r.get(0))?;
            let folder = item["workingDirectories"][0].as_str().map(file_path).unwrap_or_default();
            let wanted = |id: &str| finished.iter().any(|(session, cwd)| Path::new(cwd) == Path::new(&folder) && (id.is_empty() || session == id));
            let chat = item["defaultChat"].as_str().or(item["chats"][0]["resource"].as_str());
            let Some(chat) = chat.filter(|_| (open || wanted("")) && status & ARCHIVED == 0) else { continue };
            let key = [self.name.clone(), chat.into()];
            // Empty for an old one without an answer, which has no id.
            let known = held(&IDS).get(&key).cloned().filter(|id| !open || !id.is_empty());
            let id = known.or_else(|| {
                let read = self.call("subscribe", json!({ "channel": chat })).ok()?;
                copilot_id(&read).or_else(|| (!open).then(String::new))
            });
            let Some(id) = id else { continue };
            held(&IDS).insert(key, id.clone());
            if !id.is_empty() && (open || wanted(&id)) {
                found.push((item.clone(), id, chat.into()));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn folders_come_out_of_file_uris() {
        assert_eq!(file_path("file:///Users/me/my%20shop"), "/Users/me/my shop");
        assert_eq!(file_path("file:///c%3A/work/shop"), "c:/work/shop");
        assert_eq!(file_path("file:///c:/work"), "c:/work");
        assert_eq!(file_path("file:///a%é/100%"), "/a%é/100%");
    }

    /// A stand-in agent host: it checks the token, lists made-up sessions and records every action. Copilot's ids start
    /// with `name`. Without one, the host refuses its list.
    fn host(name: &'static str, calls: Arc<Mutex<Vec<Value>>>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let clock = rusqlite::Connection::open_in_memory().unwrap();
        let now: String = clock.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ')", [], |r| r.get(0)).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                assert!(line.starts_with("GET /?tkn=quokka-77 "), "the editor lets nobody in without its token");
                while line != "\r\n" {
                    line.clear();
                    stream.read_line(&mut line).unwrap();
                    if let Some(key) = line.strip_prefix("Sec-WebSocket-Key: ") {
                        assert_eq!(data_encoding::BASE64.decode(key.trim().as_bytes()).unwrap().len(), 16, "the editor refuses any other length");
                    }
                }
                stream.get_mut().write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n").unwrap();
                let write = |stream: &mut BufReader<TcpStream>, text: &str| {
                    let mut frame = vec![0x81, 126];
                    frame.extend((text.len() as u16).to_be_bytes());
                    frame.extend(text.as_bytes());
                    let _ = stream.get_mut().write_all(&frame); // Whoever left is noticed at the next read.
                };
                loop {
                    let mut head = [0; 2];
                    if stream.read_exact(&mut head).is_err() || head[0] & 0x0f == 0x8 {
                        break;
                    }
                    let text = head[0] & 0x0f == 0x1; // Anything else is the client's pong.
                    let length = match head[1] & 0x7f {
                        126 => {
                            let mut n = [0; 2];
                            stream.read_exact(&mut n).unwrap();
                            u16::from_be_bytes(n) as usize
                        }
                        n => n as usize,
                    };
                    let mut mask = [0; 4];
                    stream.read_exact(&mut mask).unwrap();
                    let mut payload = vec![0; length];
                    stream.read_exact(&mut payload).unwrap();
                    payload.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
                    if !text {
                        continue;
                    }
                    let request: Value = serde_json::from_slice(&payload).unwrap();
                    calls.lock().unwrap().push(request.clone());
                    let id = request["id"].clone();
                    // A ping and a notification first: the client must take both in its stride.
                    stream.get_mut().write_all(&[0x89, 2, b'h', b'i']).unwrap();
                    write(&mut stream, &json!({ "jsonrpc": "2.0", "method": "event", "params": {} }).to_string());
                    let answer = match request["method"].as_str().unwrap() {
                        "initialize" => json!({ "id": id, "result": { "protocolVersion": "1.1.0" } }),
                        "listSessions" if name.is_empty() => json!({ "id": id, "error": { "message": "busy" } }),
                        "listSessions" => {
                            let row = |n: u8, provider: &str, status: u8, at: &str| {
                                json!({ "resource": format!("ahp-session:/{n}"), "provider": provider, "status": status, "modifiedAt": at,
                                        "workingDirectories": ["file:///Users/me/my%20shop"], "defaultChat": format!("ahp-chat:/{n}") })
                            };
                            let old = "2026-01-02T03:04:05.000Z";
                            let rows = [
                                row(1, "copilotcli", 1, &now), row(2, "copilotcli", 24, old), row(3, "copilotcli", 65, &now),
                                row(4, "claude", 1, &now), row(5, "copilotcli", 8, &now), row(6, "copilotcli", 1, old),
                            ];
                            json!({ "id": id, "result": { "items": rows } })
                        }
                        "subscribe" => {
                            let chat = request["params"]["channel"].as_str().unwrap();
                            if chat == "ahp-root://" {
                                let effort = json!({ "properties": { EFFORT: { "enum": ["low", "high"], "default": "low" } } });
                                let models = json!([
                                    { "id": "gpt-6-sol", "configSchema": effort }, { "id": "glm-6" }, { "id": "off", "policyState": "disabled" }
                                ]);
                                let agents = json!([{ "provider": "claude", "models": [{ "id": "other" }] }, { "provider": "copilotcli", "models": models }]);
                                write(&mut stream, &json!({ "id": id, "result": { "snapshot": { "state": { "agents": agents } } } }).to_string());
                                continue;
                            }
                            // The fifth has no answer yet.
                            let used = json!([{ "usage": { "_meta": { "vscode.modelCall": { "sdkSessionId": format!("{name}-{}", &chat[10..]) } } } }, {}]);
                            let mut state = json!({ "turns": if chat == "ahp-chat:/5" { json!([]) } else { used } });
                            if name == "live" {
                                state["activeTurn"] = live::tests::turn();
                            } else if request["params"]["view"] == json!({ "turns": 1 }) {
                                let end = json!([{ "kind": "markdown" }, { "kind": "error", "resumable": name == "broke" }]);
                                let message = json!({ "text": "before", "agent": { "uri": "made-up:/reviewer" } });
                                state = json!({ "turns": [{ "id": "t9", "message": message, "responseParts": end }], "queuedMessages": [], "activeTurn": (name == "sdk").then(live::tests::turn) });
                                // What it took although nobody heard so.
                                let calls = calls.lock().unwrap();
                                let taken = calls.iter().map(|c| &c["params"]["action"]).find(|a| a["message"]["text"] == "lost there");
                                state["queuedMessages"].as_array_mut().unwrap().extend(taken.cloned());
                                // This editor lets nobody go on by itself.
                                let changed = calls.iter().rev().filter_map(|c| c["params"]["action"]["config"]["mode"].as_str()).find(|mode| *mode != "autopilot");
                                if name == "sdk" {
                                    state["config"] = json!({ "values": { "mode": changed.unwrap_or("interactive"), "autoApprove": "default" } });
                                }
                            }
                            json!({ "id": id, "result": { "snapshot": { "state": state } } })
                        }
                        "unsubscribe" => continue, // It has no answer.
                        "completions" => {
                            assert_eq!(request["params"], json!({ "channel": "ahp-chat:/1", "kind": "userMessage", "text": "/", "offset": 1 }));
                            let item = |text: &str, meta: Value| json!({ "insertText": text, "attachment": { "type": "simple", "_meta": meta } });
                            json!({ "id": id, "result": { "items": [
                                item("/compact ", json!({ "description": "Shorten" })), item("/mcp list ", json!({})),
                                item("/yolo ", json!({ "action": { "applyConfig": {} } })), item("/notes ", json!({ "isSkill": true })),
                            ] } })
                        }
                        "dispatchAction" if request["params"]["action"]["message"]["text"].as_str().is_some_and(|text| text.starts_with("lost")) => break,
                        _ => json!({ "id": id, "result": { "serverSeq": 1 } }),
                    };
                    write(&mut stream, &answer.to_string());
                    if name == "live" && !request["params"]["view"].is_null() {
                        for (chat, action) in [("ahp-chat:/9", json!({ "type": "chat/turnComplete" }))].into_iter().chain(live::tests::actions().into_iter().map(|a| ("ahp-chat:/1", a))) {
                            write(&mut stream, &json!({ "method": "action", "params": { "channel": chat, "action": action } }).to_string());
                        }
                        // In the silence after that it only asks whether somebody is there.
                        let _ = stream.get_mut().write_all(&[0x89, 0]);
                    }
                }
            }
        });
        port
    }

    #[test]
    fn sessions_are_listed_and_follow_ups_queued_through_the_editor() {
        let dir = std::env::temp_dir().join(format!("agentmind-vscode-{}", std::process::id()));
        let entries = dir.join("agent-host").join("local-endpoint").join("entries");
        std::fs::create_dir_all(&entries).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let port = host("sdk", calls.clone());
        let entry = |port: u16| {
            json!({ "schemaVersion": 2, "type": "editor", "connectionToken": "quokka-77", "endpoint": { "type": "tcp", "host": "127.0.0.1", "port": port } })
        };
        std::fs::write(entries.join("live.json"), entry(port).to_string()).unwrap();
        // An editor that has quit leaves its entry behind.
        std::fs::write(entries.join("stale.json"), entry(1).to_string()).unwrap();
        std::fs::write(entries.join("old.json"), json!({ "schemaVersion": 1, "endpoint": { "type": "tcp", "host": "127.0.0.1", "port": port } }).to_string()).unwrap();

        let mut got: Vec<_> = sessions(&dir, &[]).unwrap().into_iter().map(|s| (s.session, s.cwd, s.busy, s.needs_you.is_some())).collect();
        got.sort();
        assert_eq!(got, [
            ("sdk-1".into(), "/Users/me/my shop".into(), Some(false), false),
            ("sdk-2".into(), "/Users/me/my shop".into(), Some(true), true),
        ]);
        // The sixth is old, and the third was archived.
        let finished = |cwd: &str| {
            let wanted: Vec<_> = ["sdk-3", "sdk-6"].iter().map(|id| (id.to_string(), cwd.to_string())).collect();
            sessions(&dir, &wanted).unwrap().into_iter().map(|s| s.session).filter(|id| !["sdk-1", "sdk-2"].contains(&id.as_str())).collect::<Vec<_>>()
        };
        assert_eq!([finished("/other"), finished("/Users/me/my shop")], [vec![], vec!["sdk-6".to_string()]]);
        assert!(runs(&dir));

        let offered: Vec<_> = commands(&dir, "sdk-1").into_iter().map(|c| (c.name, c.about)).collect();
        assert_eq!(offered, [("compact".into(), "Shorten".into()), ("notes".into(), String::new())]);
        send(&dir, "sdk-1", "k1", "hello", false, false, &[], &Choice::default()).unwrap();
        assert!(send(&dir, "nope", "k2", "hello", false, false, &[], &Choice::default()).unwrap_err().to_string().contains("not running"));
        send(&dir, "sdk-2", "k3", "stop there", true, false, &[], &Choice::default()).unwrap();
        send(&dir, "sdk-6", "k4", "go on", false, false, &[("image/png", "b25l".into())], &Choice::default()).unwrap();
        // A choice goes with the message, and only one that the editor offers.
        let offered: Vec<_> = models(&dir, "sdk-1").unwrap().into_iter().map(|m| (m.id, m.name, m.efforts.len(), m.effort)).collect();
        assert_eq!(offered, [("gpt-6-sol".into(), "GPT 6 Sol".into(), 2, Some("low".into())), ("glm-6".into(), "GLM 6".into(), 0, None)]);
        assert!(models(&dir, "nope").is_err());
        send(&dir, "sdk-6", "k5", "think", false, false, &[], &Choice::new(Some("gpt-6-sol"), Some("high"))).unwrap();
        for odd in [Choice::new(Some("off"), None), Choice::new(Some("glm-6"), Some("high"))] {
            assert!(send(&dir, "sdk-6", "k6", "never", false, false, &[], &odd).unwrap_err().to_string().contains("nothing was sent"));
        }
        // Only the turn that was meant.
        calls.lock().unwrap().push(json!({ "jsonrpc": "2.0" }));
        assert_eq!([stop(&dir, "sdk-1", "before").unwrap(), stop(&dir, "sdk-1", "t").unwrap()], [false, true]);
        assert!(stop(&dir, "nope", "t").is_err());
        std::fs::remove_dir_all(&dir).unwrap();

        let mut calls = calls.lock().unwrap();
        let after = calls.iter().position(|c| c["method"].is_null()).unwrap();
        let stops: Vec<_> = calls.drain(after..).filter(|c| c["method"] == "dispatchAction").map(|c| c["params"].clone()).collect();
        assert_eq!(stops.len(), 1);
        assert_eq!((&stops[0]["channel"], &stops[0]["action"]["type"], &stops[0]["action"]["turnId"]), (&json!("ahp-chat:/1"), &json!("chat/turnCancelled"), &json!("t")));
        assert!(calls.iter().all(|c| c["jsonrpc"] == "2.0"));
        let actions: Vec<_> = calls.iter().filter(|c| c["method"] == "dispatchAction").collect();
        assert_eq!(actions.len(), 4, "only the known sessions get it");
        assert_eq!(actions[3]["params"]["action"]["message"]["model"], json!({ "id": "gpt-6-sol", "config": { "thinkingLevel": "high" } }));
        assert_eq!(actions[2]["params"]["channel"], "ahp-chat:/6");
        let picture = json!([{ "type": "embeddedResource", "label": "Picture", "displayKind": "image", "contentType": "image/png", "data": "b25l" }]);
        assert_eq!(actions.iter().map(|a| &a["params"]["action"]["message"]["attachments"]).collect::<Vec<_>>(), [&Value::Null, &Value::Null, &picture, &Value::Null]);
        assert_eq!((&actions[1]["params"]["channel"], &actions[1]["params"]["action"]["kind"]), (&json!("ahp-chat:/2"), &json!("steering")));
        assert_eq!(actions[0]["params"]["channel"], "ahp-chat:/1");
        let action = &actions[0]["params"]["action"];
        assert_eq!((action["type"].as_str(), action["kind"].as_str()), (Some("chat/pendingMessageSet"), Some("queued")));
        assert_eq!(action["id"], "agentmind-k1");
        let message = json!({ "text": "hello", "origin": { "kind": "user" }, "agent": { "uri": "made-up:/reviewer" } });
        assert_eq!(action["message"], message, "the person's own agent stays");
        let before = calls.iter().position(|c| c["method"] == "subscribe" && c["params"]["channel"] == "ahp-chat:/1").unwrap();
        assert!(before < calls.iter().position(|c| c["method"] == "dispatchAction").unwrap());
    }

    #[test]
    fn a_chat_changes_its_mode_before_it_gets_the_text() {
        let dir = std::env::temp_dir().join(format!("agentmind-vscode-mode-{}", std::process::id()));
        let entries = dir.join("agent-host").join("local-endpoint").join("entries");
        std::fs::create_dir_all(&entries).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": host("sdk", calls.clone()) });
        std::fs::write(entries.join("sdk.json"), json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string()).unwrap();
        let now = || modes(&dir, "sdk-1").map(|modes| (modes.now.unwrap().name, modes.all.len())).unwrap();
        assert_eq!(now(), ("Interactive".into(), 3));
        let with = |id: &str| send(&dir, "sdk-1", "k", id, false, false, &[], &Choice { mode: Some(id.into()), ..Choice::default() }).map_err(|e| e.to_string());
        with("plan").unwrap();
        assert_eq!(now(), ("Plan".into(), 3));
        assert!(with("autopilot").unwrap_err().contains("did not change the mode") && with("allow-all").unwrap_err().contains("does not offer"));
        std::fs::remove_dir_all(&dir).unwrap();
        let calls = calls.lock().unwrap();
        let actions: Vec<_> = calls.iter().filter(|c| c["method"] == "dispatchAction").map(|c| &c["params"]["action"]).collect();
        assert_eq!(actions.len(), 3, "no words go in another mode");
        assert_eq!((actions[0], &actions[1]["message"]["text"]), (&json!({ "type": "chat/configChanged", "config": { "mode": "plan" } }), &json!("plan")));
    }

    #[test]
    fn a_page_follows_its_chat_and_leaves_it() {
        use agentmind::live::{Did, Turn, now};
        let dir = std::env::temp_dir().join(format!("agentmind-vscode-live-{}", std::process::id()));
        let entries = dir.join("agent-host").join("local-endpoint").join("entries");
        std::fs::create_dir_all(&entries).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": host("live", calls.clone()) });
        std::fs::write(entries.join("live.json"), json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string()).unwrap();
        assert!(!listen(&dir, "nope", &mut |_| true).unwrap(), "it has no such chat");
        let (mut turn, mut first, mut silent) = (Turn::default(), None, 0);
        // The host goes on without a word when everything was told, and the page closes in that silence.
        let left = listen(&dir, "live-1", &mut |did| {
            silent += did.is_none() as u32;
            if let Some((did, at)) = did {
                first.get_or_insert(did.clone());
                turn.take(did, at);
            }
            silent < 2 || !turn.live(now()).steps.iter().any(|now| now.step.more == "Three so")
        });
        assert!(left.unwrap());
        let live = turn.live(now());
        assert_eq!((first, live.since), (Some(Did::Rested), Some(1767323045)));
        assert!(live.words.is_empty(), "what was said to its end before is in the transcript");
        let left = || calls.lock().unwrap().iter().any(|c: &Value| c["method"] == "unsubscribe" && c["params"]["channel"] == "ahp-chat:/1");
        let began = Instant::now();
        while !left() {
            assert!(began.elapsed() < LIMIT, "it never left the chat");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let calls = calls.lock().unwrap();
        let mut clients: Vec<_> = calls.iter().filter_map(|c| c["params"]["clientId"].as_str()).collect();
        let count = clients.len();
        clients.sort();
        clients.dedup();
        assert_eq!(clients.len(), count, "each connection is a client of its own");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_follow_up_finds_its_host_among_others() {
        let dir = std::env::temp_dir().join(format!("agentmind-vscode-hosts-{}", std::process::id()));
        let entries = dir.join("agent-host").join("local-endpoint").join("entries");
        std::fs::create_dir_all(&entries).unwrap();
        for name in ["a.json", "b.json", "c.json"] {
            std::fs::write(entries.join(name), "").unwrap();
        }
        // In the order they are asked. The first refuses its list, and the others use the same names for their chats.
        let logs = ["", "one", "two"].map(|name| (name, Arc::new(Mutex::new(Vec::new()))));
        for ((name, calls), file) in logs.iter().zip(std::fs::read_dir(&entries).unwrap()) {
            let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": host(name, calls.clone()) });
            std::fs::write(file.unwrap().path(), json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string()).unwrap();
        }
        let mut found: Vec<_> = sessions(&dir, &[]).unwrap().into_iter().map(|s| s.session).collect();
        found.sort();
        assert_eq!(found, ["one-1", "one-2", "two-1", "two-2"]);
        send(&dir, "two-1", "k", "hello", false, false, &[], &Choice::default()).unwrap();
        let got = logs.map(|(_, calls)| calls.lock().unwrap().iter().filter(|c| c["method"] == "dispatchAction").count());
        assert_eq!(got, [0, 0, 1]);
        let error = send(&dir, "two-1", "k", "lost", false, false, &[], &Choice::default()).unwrap_err().to_string();
        assert!(error.contains("may have arrived"), "{error}");
        send(&dir, "two-1", "k", "lost there", false, false, &[], &Choice::default()).unwrap(); // The chat shows it.
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_turn_that_failed_holds_up_the_queue_until_the_person_lets_it_go_on() {
        let dir = std::env::temp_dir().join(format!("agentmind-vscode-failed-{}", std::process::id()));
        let entries = dir.join("agent-host").join("local-endpoint").join("entries");
        std::fs::create_dir_all(&entries).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": host("broke", calls.clone()) });
        std::fs::write(entries.join("a.json"), json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string()).unwrap();
        let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
        let homes = crate::Homes { data: dir.join("no"), codex: dir.join("no"), opencode: dir.join("no"), vscode: dir.clone() };
        let actions = || calls.lock().unwrap().iter().filter(|c| c["method"] == "dispatchAction").map(|c| c["params"]["action"].clone()).collect::<Vec<_>>();
        let deliver = || crate::deliver(&store, &homes, Agent::Copilot).unwrap();
        crate::enqueue(&store, "broke-1", "one").unwrap();
        assert_eq!([deliver(), deliver()], [0, 0]);
        assert!(actions().is_empty(), "it would only wait there");
        let row = crate::queued(&store, "broke-1").unwrap().remove(0);
        assert_eq!((row.status.as_str(), row.given, row.sending), ("waiting", None, false));
        assert!(agentmind::turns::paused(&store.conn).unwrap().contains_key("broke-1"));
        crate::go_on(&store, "broke-1").unwrap();
        assert_eq!(deliver(), 1);
        assert_eq!(actions()[0]["message"]["text"], "one");
        assert_eq!(actions()[1], json!({ "type": "chat/turnResume", "turnId": "t9" }));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hosts_that_hang_share_one_limit_and_hide_no_other() {
        let dir = std::env::temp_dir().join(format!("agentmind-vscode-hang-{}", std::process::id()));
        let entries = dir.join("agent-host").join("local-endpoint").join("entries");
        std::fs::create_dir_all(&entries).unwrap();
        // They take a connection and say nothing.
        let hanging: Vec<_> = (0..4).map(|_| TcpListener::bind("127.0.0.1:0").unwrap()).collect();
        let ports = hanging.iter().map(|h| h.local_addr().unwrap().port()).chain([host("sdk", Arc::default())]);
        for (n, port) in ports.enumerate() {
            let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": port });
            std::fs::write(entries.join(format!("{n}.json")), json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string()).unwrap();
        }
        let began = Instant::now();
        send(&dir, "sdk-1", "k", "hello", false, false, &[], &Choice::default()).unwrap();
        assert!(began.elapsed() < LIMIT, "the host that answers is enough");
        let (began, limit) = (Instant::now(), std::time::Duration::from_secs(2));
        assert_eq!(ask(&dir, began + limit, |host| host.ok()?.sessions(&[]).ok()).flatten().count(), 2);
        let took = began.elapsed();
        assert!(took >= limit && took < 2 * limit, "one limit for all of them: {took:?}");
        std::fs::remove_file(entries.join("4.json")).unwrap();
        assert!(sessions(&dir, &[]).is_err(), "nobody says what the sessions do");
        drop(hanging);
        assert_eq!(sessions(&dir, &[]).unwrap(), [], "all of them have quit");
        assert!(!runs(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    impl Until for std::io::Cursor<Vec<u8>> {
        fn until(&mut self, _: Instant) {}
    }

    #[test]
    fn a_message_in_pieces_has_a_limit_too() {
        // One byte, and then a piece that is as large as one message can be.
        let frames = [&[0x01, 1, b'x', 0x00, 127][..], &(LARGEST as u64).to_be_bytes()].concat();
        let mut host = Host { app: "VS Code", name: String::new(), stream: BufReader::new(Box::new(std::io::Cursor::new(frames))), next_id: 0 };
        assert!(host.read().unwrap_err().to_string().contains("more than fits"));
    }
}
