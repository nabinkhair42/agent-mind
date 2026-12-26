//! The line to one editor that runs, and the questions it answers.

use super::{ARCHIVED, EFFORT, Endpoint, IDS, IN_PROGRESS, LARGEST, VERSIONS, file_path, fork, held, took};
use crate::Res;
use crate::local::{Limited, Timed, Until, connect};
use agentmind::models::{self, Model, is_id};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

/// One open Copilot session.
pub struct Listed {
    /// What the host says about it.
    pub item: Value,
    /// Copilot's own id for it.
    pub id: String,
    pub chat: String,
}

/// One JSON-RPC conversation over a WebSocket, after the handshake. Codex's server speaks the same way.
pub struct Host {
    /// For what goes wrong.
    pub(super) app: &'static str,
    /// Its address or the path of its socket.
    pub(super) name: String,
    pub stream: BufReader<Box<dyn Stream>>,
    pub(super) next_id: u64,
}

pub trait Stream: Read + Write + Send + Until {}

impl<T: Read + Write + Send + Until> Stream for T {}

impl Host {
    pub(super) fn connect(endpoint: &Endpoint, ends: Instant) -> Res<Self> {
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
    pub(super) fn chat(&mut self, session: &str) -> Option<String> {
        let known =
            held(&IDS).iter().find(|(key, id)| key[0] == self.name && *id == session).map(|(key, _)| key[1].clone());
        known.or_else(|| self.sessions(&[]).ok()?.into_iter().find(|open| open.id == session).map(|open| open.chat))
    }

    /// The session that has a chat.
    pub(super) fn owner(&mut self, chat: &str) -> Option<String> {
        let listed = self.call("listSessions", json!({ "channel": "ahp-root://", "limit": 500 })).ok()?;
        let has = |item: &&Value| fork::chats(item).iter().any(|(known, _)| known == chat);
        listed["items"].as_array()?.iter().find(has)?["resource"].as_str().map(String::from)
    }

    /// Changes the settings of a chat, as `setting` gives them.
    pub(super) fn set(&mut self, chat: &str, setting: &Value) -> Res<()> {
        let action = json!({ "type": "chat/configChanged", "config": setting });
        let _ = self.ask("dispatchAction", json!({ "channel": chat, "clientSeq": 1, "action": action }));
        let now = self.call("subscribe", json!({ "channel": chat, "view": { "turns": 1 } })).unwrap_or_default();
        if took(&now["snapshot"]["state"]["config"]["values"], setting) {
            Ok(())
        } else {
            Err("VS Code did not change the mode, so nothing was sent.".into())
        }
    }

    /// The models for Copilot, as the editor describes them.
    pub(super) fn offers(&mut self) -> Res<Vec<Value>> {
        let root = self.call("subscribe", json!({ "channel": "ahp-root://" }))?;
        let agents = root["snapshot"]["state"]["agents"]
            .as_array()
            .ok_or("VS Code did not list its models in a form AgentMind can read.")?;
        let copilot = agents.iter().find(|agent| agent["provider"] == "copilotcli");
        Ok(copilot.and_then(|agent| agent["models"].as_array()).cloned().unwrap_or_default())
    }

    /// What it offers for Copilot, in its own order.
    pub(super) fn models(&mut self) -> Res<Vec<Model>> {
        let model = |row: &Value| {
            let id = row["id"].as_str().filter(|id| is_id(id) && row["policyState"] != "disabled")?;
            let effort = &row["configSchema"]["properties"][EFFORT];
            let efforts: Vec<String> = effort["enum"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|id| is_id(id))
                .map(String::from)
                .collect();
            let usual =
                effort["default"].as_str().filter(|usual| efforts.iter().any(|known| known == usual)).map(String::from);
            Some(Model { id: id.into(), name: models::name(id), efforts, effort: usual })
        };
        Ok(self.offers()?.iter().filter_map(model).collect())
    }

    /// The open Copilot sessions. The host lists
    /// every session it ever had, so an idle one counts as open for a day, like in OpenCode. Those in `finished` are
    /// looked for among the older ones of the same folder.
    pub(super) fn sessions(&mut self, finished: &[(String, String)]) -> Res<Vec<Listed>> {
        let listed = self.call("listSessions", json!({ "channel": "ahp-root://", "limit": 500 }))?;
        let clock = rusqlite::Connection::open_in_memory()?;
        let mut recent = clock.prepare("SELECT coalesce(unixepoch(?1) > unixepoch() - 86400, 0)")?;
        let mut found = Vec::new();
        for item in listed["items"].as_array().into_iter().flatten().filter(|item| item["provider"] == "copilotcli") {
            let folder = item["workingDirectories"][0].as_str().map(file_path).unwrap_or_default();
            let wanted = |id: &str| {
                finished
                    .iter()
                    .any(|(session, cwd)| Path::new(cwd) == Path::new(&folder) && (id.is_empty() || session == id))
            };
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
                    found.push(Listed { item, id, chat });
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
            Some(error) => Err(format!(
                "{} refused {method}: {}",
                self.app,
                error["message"].as_str().unwrap_or("no reason given")
            )
            .into()),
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
        let mask = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos())
            ^ self.next_id as u32)
            .to_le_bytes();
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
