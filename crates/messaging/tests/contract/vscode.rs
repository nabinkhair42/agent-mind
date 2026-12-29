//! A stand-in for the agent host of VS Code 1.151, a program of its own: it has one chat with Copilot, and a word in a
//! message says what it does with it. Its actions are in the form of `src/vscode/tests/host.rs`.

use crate::servers::{ends_with, note, now, time};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::exit;
use std::sync::{Arc, Mutex};
use std::{env, fs};

pub const ID: &str = "sdk-1";
const CHAT: &str = "ahp-chat:/1";

struct Host {
    root: PathBuf,
    streams: Vec<TcpStream>,
    folder: Value,
    state: Value,
    turns: u32,
}

pub fn vscode() {
    let root = PathBuf::from(env::var("FAKE").unwrap());
    ends_with(&root);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    // As after a start of VS Code: the chat is there, and nothing runs.
    let kept = fs::read(root.join("chat.json")).map(|bytes| serde_json::from_slice(&bytes).unwrap());
    let kept: Value = kept.unwrap_or(json!([null, {}]));
    let host = Host {
        root: root.clone(),
        streams: Vec::new(),
        folder: kept[0].clone(),
        state: kept[1].clone(),
        turns: now() as u32,
    };
    let host = Arc::new(Mutex::new(host));
    let entries = root.join("vscode/agent-host/local-endpoint/entries");
    fs::create_dir_all(&entries).unwrap();
    let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": listener.local_addr().unwrap().port() });
    let entry = json!({ "schemaVersion": 2, "connectionToken": "made-up", "endpoint": endpoint });
    fs::write(entries.join("new"), entry.to_string()).unwrap();
    fs::rename(entries.join("new"), entries.join("a.json")).unwrap();
    for stream in listener.incoming().flatten() {
        let host = host.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            while line != "\r\n" {
                line.clear();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
            }
            let mut stream = reader.get_ref().try_clone().unwrap();
            stream.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n").unwrap();
            host.lock().unwrap().streams.push(stream);
            let me = reader.get_ref().peer_addr().unwrap();
            while let Some(asked) = read(&mut reader) {
                host.lock().unwrap().hears(&me, &asked);
            }
            host.lock().unwrap().streams.retain(|stream| stream.peer_addr().is_ok_and(|other| other != me));
        });
    }
}

/// None when the other side left.
fn read(stream: &mut BufReader<TcpStream>) -> Option<Value> {
    let mut head = [0; 2];
    stream.read_exact(&mut head).ok()?;
    let length = match head[1] & 0x7f {
        126 => {
            let mut length = [0; 2];
            stream.read_exact(&mut length).ok()?;
            u16::from_be_bytes(length) as usize
        }
        length => length as usize,
    };
    let (mut mask, mut text) = ([0; 4], vec![0; length]);
    stream.read_exact(&mut mask).ok()?;
    stream.read_exact(&mut text).ok()?;
    text.iter_mut().enumerate().for_each(|(ix, byte)| *byte ^= mask[ix % 4]);
    serde_json::from_slice(&text).ok()
}

fn write(stream: &mut TcpStream, row: &Value) {
    let text = row.to_string();
    let mut frame = vec![0x81, 127];
    frame.extend((text.len() as u64).to_be_bytes());
    frame.extend(text.as_bytes());
    let _ = stream.write_all(&frame); // Whoever left is noticed at the next read.
}

impl Host {
    fn hears(&mut self, who: &std::net::SocketAddr, asked: &Value) {
        let params = &asked["params"];
        let channel = params["channel"].as_str().unwrap_or_default();
        let known = channel == CHAT && !self.folder.is_null();
        let result = match asked["method"].as_str().unwrap() {
            "initialize" => json!({ "protocolVersion": "1.1.0" }),
            "listSessions" => json!({ "items": self.listed() }),
            "createSession" => {
                self.folder = params["workingDirectories"][0].clone();
                let mut values = json!({ "mode": "interactive", "autoApprove": "default" });
                values.as_object_mut().unwrap().extend(params["config"].as_object().unwrap().clone());
                self.state =
                    json!({ "turns": [], "activeTurn": null, "queuedMessages": [], "config": { "values": values } });
                json!({})
            }
            "subscribe" if channel == "ahp-root://" => {
                let models = json!([{ "id": "small" }, { "id": "big" }]);
                json!({ "snapshot": { "state": { "agents": [{ "provider": "copilotcli", "models": models }] } } })
            }
            "subscribe" if known => json!({ "snapshot": { "state": self.state } }),
            "subscribe" if channel == "ahp-terminal:/1" => {
                let content = json!([{ "type": "command", "commandLine": "npm run dev", "output": "It serves\n", "isComplete": false }]);
                json!({ "snapshot": { "state": { "title": "Serve", "content": content } } })
            }
            "subscribe" => {
                let config = &self.state["config"];
                json!({ "snapshot": { "state": { "defaultChat": CHAT, "config": config } } })
            }
            "vscode/stopBackgroundWork" => {
                let work = self.state["backgroundWork"].take();
                self.tell(json!({ "type": "chat/backgroundWorkRemoved", "id": params["id"] }));
                json!({ "stopped": work[0]["id"] == params["id"] })
            }
            "unsubscribe" => return, // It has no answer.
            "completions" => json!({ "items": [] }),
            "dispatchAction" => json!({ "serverSeq": 1 }),
            other => panic!("{other}"),
        };
        let mine = self.streams.iter_mut().find(|stream| stream.peer_addr().is_ok_and(|addr| addr == *who));
        write(mine.unwrap(), &json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result }));
        if asked["method"] == "dispatchAction" && known {
            self.takes(&params["action"]);
        }
        fs::write(self.root.join("chat.json"), json!([self.folder, self.rests()]).to_string()).unwrap();
    }

    fn rests(&self) -> Value {
        let mut state = self.state.clone();
        if !state["activeTurn"].is_null() {
            state["activeTurn"] = Value::Null;
        }
        state
    }

    fn listed(&self) -> Vec<Value> {
        let parts = self.state["activeTurn"]["responseParts"].as_array().cloned().unwrap_or_default();
        let asks = |part: &Value| {
            part["toolCall"]["status"] == "pending-confirmation"
                || part["kind"] == "inputRequest" && part["response"].is_null()
        };
        let status = if parts.iter().any(asks) {
            24
        } else if self.state["activeTurn"].is_null() {
            1
        } else {
            8
        };
        let row = json!({ "resource": "ahp-session:/1", "provider": "copilotcli", "status": status, "modifiedAt": time(), "workingDirectories": [self.folder], "defaultChat": CHAT });
        (!self.folder.is_null()).then_some(row).into_iter().collect()
    }

    fn tell(&mut self, action: Value) {
        let row = json!({ "jsonrpc": "2.0", "method": "action", "params": { "channel": CHAT, "action": action } });
        self.streams.iter_mut().for_each(|stream| write(stream, &row));
    }

    fn write(&self, kind: &str, data: Value) {
        let folder = self.root.join("home/.copilot/session-state").join(ID);
        fs::create_dir_all(&folder).unwrap();
        if !folder.join("workspace.yaml").exists() {
            fs::write(folder.join("workspace.yaml"), "client_name: vscode-agent-host\n").unwrap();
            let folder = self.root.join("shop");
            self.write("session.start", json!({ "sessionId": ID, "context": { "cwd": folder } }));
        }
        note(&folder.join("events.jsonl"), &json!({ "type": kind, "timestamp": time(), "data": data }));
    }

    fn part(&mut self, part: Value) {
        self.state["activeTurn"]["responseParts"].as_array_mut().unwrap().push(part);
    }

    fn call(&mut self) -> &mut Value {
        let parts = self.state["activeTurn"]["responseParts"].as_array_mut().unwrap();
        &mut parts.iter_mut().rfind(|part| part["kind"] == "toolCall").unwrap()["toolCall"]
    }

    fn uses(&mut self, command: &str, asks: bool) {
        let status = if asks { "pending-confirmation" } else { "running" };
        let call = json!({ "toolCallId": "c1", "toolName": "bash", "toolInput": command, "status": status });
        self.part(json!({ "kind": "toolCall", "toolCall": call }));
        self.tell(json!({ "type": "chat/toolCallStart", "toolCallId": "c1", "toolName": "bash" }));
        let confirmed = if asks { Value::Null } else { "setting".into() };
        self.tell(
            json!({ "type": "chat/toolCallReady", "toolCallId": "c1", "toolInput": command, "confirmed": confirmed }),
        );
        let arguments = json!({ "command": command });
        self.write("tool.execution_start", json!({ "toolCallId": "c1", "toolName": "bash", "arguments": arguments }));
    }

    fn over(&mut self, error: Option<&str>) {
        self.call()["status"] = "completed".into();
        let result = json!({ "success": error.is_none(), "error": { "message": error } });
        self.tell(json!({ "type": "chat/toolCallComplete", "toolCallId": "c1", "result": result }));
        self.write("tool.execution_complete", json!({ "toolCallId": "c1", "success": error.is_none() }));
    }

    fn says(&mut self) {
        let part = json!({ "kind": "markdown", "id": "m1", "content": "Made up." });
        self.part(part.clone());
        self.tell(json!({ "type": "chat/responsePart", "part": part }));
        let usage = json!({ "_meta": { "vscode.modelCall": { "sdkSessionId": ID } } });
        self.state["activeTurn"]["usage"] = usage.clone();
        self.tell(json!({ "type": "chat/usage", "usage": usage }));
        self.write("assistant.message", json!({ "content": "Made up." }));
        self.ends("chat/turnComplete", None);
    }

    fn ends(&mut self, how: &str, error: Option<Value>) {
        let mut turn = self.state["activeTurn"].take();
        let id = turn["id"].clone();
        if let Some(part) = &error {
            turn["responseParts"].as_array_mut().unwrap().push(part.clone());
        }
        self.state["turns"].as_array_mut().unwrap().push(turn);
        self.tell(json!({ "type": how, "turnId": id, "part": error }));
        let waits = self.state["queuedMessages"].as_array_mut().unwrap();
        if !waits.is_empty() {
            let next = waits.remove(0);
            self.begins(&next["message"]);
        }
    }

    fn takes(&mut self, action: &Value) {
        match action["type"].as_str().unwrap() {
            "chat/configChanged" => {
                let new = action["config"].as_object().unwrap().clone();
                self.state["config"]["values"].as_object_mut().unwrap().extend(new);
            }
            "chat/pendingMessageSet" if self.state["activeTurn"].is_null() => self.begins(&action["message"]),
            "chat/pendingMessageSet" if action["kind"] == "steering" => self.reads(&action["message"]),
            "chat/pendingMessageSet" => self.state["queuedMessages"].as_array_mut().unwrap().push(action.clone()),
            "chat/turnCancelled" if self.state["activeTurn"]["id"] == action["turnId"] => {
                self.write("abort", json!({ "reason": "user_initiated" }));
                self.ends("chat/turnCancelled", None);
            }
            "chat/toolCallConfirmed" => {
                let yes = action["approved"] == true;
                note(&self.root.join("decided"), &json!(if yes { "allow" } else { "deny" }));
                self.tell(action.clone());
                self.over((!yes).then_some("The user denied this."));
                self.says();
            }
            "chat/inputCompleted" => {
                note(&self.root.join("decided"), &action["answers"]["way"]["value"]["value"]);
                let parts = self.state["activeTurn"]["responseParts"].as_array_mut().unwrap();
                parts.last_mut().unwrap()["response"] = "accept".into();
                self.tell(action.clone());
                self.says();
            }
            other => panic!("{other}"),
        }
    }

    fn reads(&self, message: &Value) {
        let (values, model) = (&self.state["config"]["values"], &message["model"]["id"]);
        let mode = if values["autoApprove"] == "autoApprove" { &values["autoApprove"] } else { &values["mode"] };
        note(&self.root.join("with"), &json!({ "text": message["text"], "model": model, "mode": mode }));
        self.write("user.message", json!({ "content": message["text"] }));
    }

    fn begins(&mut self, message: &Value) {
        self.turns += 1;
        let (id, at) = (format!("t{}", self.turns), time());
        self.state["activeTurn"] = json!({ "id": id, "startedAt": at, "message": message, "responseParts": [] });
        self.tell(json!({ "type": "chat/turnStarted", "turnId": id, "startedAt": at, "message": message }));
        self.reads(message);
        match message["text"].as_str().unwrap() {
            "crash" => exit(1),
            "waits" | "hush" => {}
            "runs" => self.uses("npm test", false),
            "ask" => self.uses("ls", true),
            "form" => {
                let options = json!([{ "id": "fast", "label": "fast" }, { "id": "safe", "label": "safe" }]);
                let question = json!({ "id": "way", "kind": "single-select", "message": "How?", "options": options, "allowFreeformInput": true });
                let request = json!({ "id": "r1", "questions": [question] });
                self.part(json!({ "kind": "inputRequest", "request": request }));
                self.tell(json!({ "type": "chat/inputRequested", "request": request }));
            }
            "blocked" => {
                self.uses("git push", false);
                self.over(Some("A rule does not allow this."));
                self.says();
            }
            text @ ("fails" | "limit") => {
                let (kind, why) =
                    if text == "limit" { ("quota", "No credit") } else { ("query", "Error 400: made up") };
                self.write("session.error", json!({ "errorType": kind, "message": why }));
                let part = json!({ "kind": "error", "resumable": false, "error": { "message": why } });
                self.ends("chat/error", Some(part));
            }
            "behind" => {
                let work = json!({ "kind": "shell", "id": "sh_1", "label": "Serve", "startedAt": time(), "command": "npm run dev", "terminal": "ahp-terminal:/1", "_meta": { "vscode.stopBackgroundWork": true } });
                self.state["backgroundWork"] = json!([work]);
                self.tell(json!({ "type": "chat/backgroundWorkSet", "work": work }));
                self.says();
            }
            _ => self.says(),
        }
    }
}
