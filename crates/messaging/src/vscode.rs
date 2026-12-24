//! GitHub Copilot sessions inside VS Code, through VS Code's own Agent Host Protocol: a JSON-RPC conversation over a
//! WebSocket to the editor. The editor publishes where to connect and a token in its user data folder.

use crate::{Agent, LiveSession, Res};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);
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

/// The Copilot sessions every running editor lists, with what they are doing.
pub fn sessions(user_data: &Path) -> Vec<LiveSession> {
    let listed = |endpoint| Host::connect(endpoint)?.sessions();
    let all = endpoints(user_data).iter().filter_map(|endpoint| listed(endpoint).ok()).flatten().collect::<Vec<_>>();
    let live = all.into_iter().map(|(item, session, _)| {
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
        }
    });
    live.collect()
}

/// Queues a follow-up in the session's chat. `kind: queued` means the editor sends it as a new turn when the
/// current one finishes, and at once when the session is idle.
pub fn send(user_data: &Path, session: &str, text: &str) -> Res<()> {
    let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos(); // A used id would replace that message.
    for endpoint in endpoints(user_data) {
        let Ok(mut host) = Host::connect(&endpoint) else { continue };
        let Some((_, _, chat)) = host.sessions()?.into_iter().find(|(_, found, _)| found == session) else { continue };
        // Subscribing proves the chat exists: an action to an unknown channel is quietly dropped.
        host.call("subscribe", json!({ "channel": chat }))?;
        let action = json!({
            "type": "chat/pendingMessageSet", "kind": "queued", "id": format!("agentmind-{id}"),
            "message": { "text": text, "origin": { "kind": "user" } }
        });
        host.call("dispatchAction", json!({ "channel": chat, "clientSeq": 1, "action": action }))?;
        return Ok(());
    }
    Err("VS Code is not running this session now. Open it there to send a follow-up.".into())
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

/// One connection to an agent host, after the handshake.
struct Host {
    stream: BufReader<Box<dyn Stream>>,
    next_id: u64,
}

trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

impl Host {
    fn connect(endpoint: &Endpoint) -> Res<Self> {
        let stream: Box<dyn Stream> = match (&endpoint.address, &endpoint.path) {
            (Some(address), _) => {
                let address = std::net::ToSocketAddrs::to_socket_addrs(address.as_str())?.next().ok_or("the endpoint names no address")?;
                let tcp = TcpStream::connect_timeout(&address, LIMIT)?;
                tcp.set_read_timeout(Some(LIMIT))?;
                Box::new(tcp)
            }
            (None, Some(path)) => socket(path)?,
            (None, None) => return Err("the endpoint names no address".into()),
        };
        let mut host = Self { stream: BufReader::new(stream), next_id: 0 };
        host.handshake(&endpoint.token)?;
        let params = json!({
            "channel": "ahp-root://", "protocolVersions": VERSIONS, "clientId": format!("agentmind-{}", std::process::id()),
            "clientInfo": { "name": "AgentMind", "version": env!("CARGO_PKG_VERSION") }, "initialSubscriptions": []
        });
        host.call("initialize", params)?;
        Ok(host)
    }

    /// The WebSocket opening handshake. The token goes in the query, as the editor requires. The key only has to be
    /// 16 bytes: it guards against caches, which a connection on this computer does not pass.
    fn handshake(&mut self, token: &str) -> Res<()> {
        let request = format!(
            "GET /?tkn={token} HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: YWdlbnRtaW5kLWNsaWVudA==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        self.stream.get_mut().write_all(request.as_bytes())?;
        let mut line = String::new();
        self.stream.read_line(&mut line)?;
        if !line.contains(" 101 ") {
            return Err(format!("VS Code refused the connection: {}", line.trim()).into());
        }
        while line != "\r\n" {
            line.clear();
            if self.stream.read_line(&mut line)? == 0 {
                return Err("VS Code closed the connection".into());
            }
        }
        Ok(())
    }

    /// The open Copilot sessions: what the host says about each, Copilot's own id for it and its chat. The host lists
    /// every session it ever had, so an idle one counts as open for a day, like in OpenCode.
    fn sessions(&mut self) -> Res<Vec<(Value, String, String)>> {
        /// Copilot's id for each chat. Reading a chat to find it is slow and the id stays, so it is done once.
        static IDS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
        let listed = self.call("listSessions", json!({ "channel": "ahp-root://", "limit": 500 }))?;
        let clock = rusqlite::Connection::open_in_memory()?;
        let mut recent = clock.prepare("SELECT coalesce(unixepoch(?1) > unixepoch() - 86400, 0)")?;
        let mut found = Vec::new();
        for item in listed["items"].as_array().into_iter().flatten().filter(|item| item["provider"] == "copilotcli") {
            let status = item["status"].as_u64().unwrap_or(0);
            let open = status & IN_PROGRESS != 0 || recent.query_row([item["modifiedAt"].as_str()], |r| r.get(0))?;
            let chat = item["defaultChat"].as_str().or(item["chats"][0]["resource"].as_str());
            let Some(chat) = chat.filter(|_| open && status & ARCHIVED == 0) else { continue };
            let known = IDS.lock().unwrap_or_else(|e| e.into_inner()).get(chat).cloned();
            let id = known.or_else(|| copilot_id(&self.call("subscribe", json!({ "channel": chat })).ok()?));
            if let Some(id) = id {
                IDS.lock().unwrap_or_else(|e| e.into_inner()).insert(chat.into(), id.clone());
                found.push((item.clone(), id, chat.into()));
            }
        }
        Ok(found)
    }

    /// One JSON-RPC request and its answer. Notifications that arrive in between are left aside.
    fn call(&mut self, method: &str, params: Value) -> Res<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string())?;
        loop {
            let message = self.read()?;
            if message["id"] != id {
                continue;
            }
            if let Some(error) = message.get("error") {
                return Err(format!("VS Code refused {method}: {}", error["message"].as_str().unwrap_or("no reason given")).into());
            }
            return Ok(message["result"].clone());
        }
    }

    /// Sends one text frame. A client masks every frame; the mask need not be hard to guess.
    fn write(&mut self, text: &str) -> std::io::Result<()> {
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
    fn read(&mut self) -> Res<Value> {
        let mut text = Vec::new();
        loop {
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
            if length > 64 << 20 {
                return Err("VS Code sent more than fits in memory".into());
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
                0x8 => return Err("VS Code closed the connection".into()),
                0x9 => {
                    let mut pong = vec![0x8a, 0x80 | payload.len() as u8, 0, 0, 0, 0];
                    pong.extend(&payload);
                    self.stream.get_mut().write_all(&pong)?;
                }
                0x1 | 0x0 => {
                    text.extend(payload);
                    if fin {
                        return Ok(serde_json::from_slice(&text)?);
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(unix)]
fn socket(path: &str) -> Res<Box<dyn Stream>> {
    let stream = std::os::unix::net::UnixStream::connect(path)?;
    stream.set_read_timeout(Some(LIMIT))?;
    Ok(Box::new(stream))
}

/// A named pipe, which Windows opens like a file.
#[cfg(windows)]
fn socket(path: &str) -> Res<Box<dyn Stream>> {
    Ok(Box::new(std::fs::OpenOptions::new().read(true).write(true).open(path)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Arc;

    #[test]
    fn folders_come_out_of_file_uris() {
        assert_eq!(file_path("file:///Users/me/my%20shop"), "/Users/me/my shop");
        assert_eq!(file_path("file:///c%3A/work/shop"), "c:/work/shop");
        assert_eq!(file_path("file:///c:/work"), "c:/work");
        assert_eq!(file_path("file:///a%é/100%"), "/a%é/100%");
    }

    /// A stand-in agent host: it checks the token, lists made-up sessions and records every action.
    fn host(calls: Arc<Mutex<Vec<Value>>>) -> u16 {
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
                    stream.get_mut().write_all(&frame).unwrap();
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
                            // The fifth has no answer yet.
                            let used = json!([{ "usage": { "_meta": { "vscode.modelCall": { "sdkSessionId": format!("sdk-{}", &chat[10..]) } } } }, {}]);
                            let turns = if chat == "ahp-chat:/5" { json!([]) } else { used };
                            json!({ "id": id, "result": { "snapshot": { "state": { "turns": turns } } } })
                        }
                        _ => json!({ "id": id, "result": { "serverSeq": 1 } }),
                    };
                    write(&mut stream, &answer.to_string());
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
        let port = host(calls.clone());
        let entry = |port: u16| {
            json!({ "schemaVersion": 2, "type": "editor", "connectionToken": "quokka-77", "endpoint": { "type": "tcp", "host": "127.0.0.1", "port": port } })
        };
        std::fs::write(entries.join("live.json"), entry(port).to_string()).unwrap();
        // An editor that has quit leaves its entry behind.
        std::fs::write(entries.join("stale.json"), entry(1).to_string()).unwrap();
        std::fs::write(entries.join("old.json"), json!({ "schemaVersion": 1, "endpoint": { "type": "tcp", "host": "127.0.0.1", "port": port } }).to_string()).unwrap();

        let mut got: Vec<_> = sessions(&dir).into_iter().map(|s| (s.session, s.cwd, s.busy, s.needs_you.is_some())).collect();
        got.sort();
        assert_eq!(got, [
            ("sdk-1".into(), "/Users/me/my shop".into(), Some(false), false),
            ("sdk-2".into(), "/Users/me/my shop".into(), Some(true), true),
        ]);

        send(&dir, "sdk-1", "hello").unwrap();
        assert!(send(&dir, "nope", "hello").unwrap_err().to_string().contains("not running"));
        std::fs::remove_dir_all(&dir).unwrap();

        let calls = calls.lock().unwrap();
        assert!(calls.iter().all(|c| c["jsonrpc"] == "2.0"));
        let actions: Vec<_> = calls.iter().filter(|c| c["method"] == "dispatchAction").collect();
        assert_eq!(actions.len(), 1, "only the known session gets it");
        assert_eq!(actions[0]["params"]["channel"], "ahp-chat:/1");
        let action = &actions[0]["params"]["action"];
        assert_eq!((action["type"].as_str(), action["kind"].as_str()), (Some("chat/pendingMessageSet"), Some("queued")));
        assert!(action["id"].as_str().unwrap().starts_with("agentmind-"));
        assert_eq!((action["message"]["text"].as_str(), action["message"]["origin"]["kind"].as_str()), (Some("hello"), Some("user")));
        let before = calls.iter().position(|c| c["method"] == "subscribe" && c["params"]["channel"] == "ahp-chat:/1").unwrap();
        assert!(before < calls.iter().position(|c| c["method"] == "dispatchAction").unwrap());
    }
}
