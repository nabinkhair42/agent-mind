use super::*;
use std::io::{BufRead, Read, Write};
use std::net::TcpStream;

/// Copilot's ids start with `name`. Without one, the host refuses its list.
pub fn host(name: &'static str, calls: Arc<Mutex<Vec<Value>>>) -> u16 {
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
                    assert_eq!(
                        data_encoding::BASE64.decode(key.trim().as_bytes()).unwrap().len(),
                        16,
                        "the editor refuses any other length"
                    );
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
                        let mut first = row(1, "copilotcli", 1, &now);
                        let calls = calls.lock().unwrap();
                        let copies = calls.iter().filter(|c| c["method"] == "createChat").map(|c| json!({ "resource": c["params"]["chat"], "origin": c["params"]["source"], "status": 8 }));
                        first["chats"] =
                            [json!({ "resource": "ahp-chat:/1", "status": 1 })].into_iter().chain(copies).collect();
                        let rows = [
                            first,
                            row(2, "copilotcli", 24, old),
                            row(3, "copilotcli", 65, &now),
                            row(4, "claude", 1, &now),
                            row(5, "copilotcli", 8, &now),
                            row(6, "copilotcli", 1, old),
                        ];
                        json!({ "id": id, "result": { "items": rows } })
                    }
                    "subscribe" => {
                        let chat = request["params"]["channel"].as_str().unwrap();
                        if chat == "ahp-root://" {
                            let effort =
                                json!({ "properties": { EFFORT: { "enum": ["low", "high"], "default": "low" } } });
                            let models = json!([
                                { "id": "gpt-6-sol", "configSchema": effort }, { "id": "glm-6", "maxContextWindow": 90_000 }, { "id": "off", "policyState": "disabled" }
                            ]);
                            let agents = json!([{ "provider": "claude", "models": [{ "id": "other" }] }, { "provider": "copilotcli", "models": models }]);
                            write(
                                &mut stream,
                                &json!({ "id": id, "result": { "snapshot": { "state": { "agents": agents } } } })
                                    .to_string(),
                            );
                            continue;
                        }
                        if name == "cut" {
                            let calls = calls.lock().unwrap();
                            let copy = calls
                                .iter()
                                .find(|c| c["method"] == "createChat" && c["params"]["chat"] == chat)
                                .map(|c| c["params"]["source"].clone());
                            let turn = |id: &str, at: u8, text: &str, by: &str| {
                                let used = json!({ "_meta": { "vscode.modelCall": { "sdkSessionId": by } } });
                                json!({ "id": id, "startedAt": format!("2026-01-02T03:04:0{at}.000Z"), "message": { "text": text }, "usage": used })
                            };
                            let old = format!("cut-{}", if copy.is_some() { "1" } else { &chat[10..] });
                            let mut turns = vec![turn("a", 1, "one", &old), turn("b", 5, "two", &old)];
                            // This editor does not find the second turn, and copies everything.
                            turns.truncate(if copy.as_ref().is_some_and(|copy| copy["turnId"] == "a") { 1 } else { 2 });
                            let words = calls
                                .iter()
                                .find(|c| c["method"] == "dispatchAction" && c["params"]["channel"] == chat)
                                .map(|c| &c["params"]["action"]["message"]["text"]);
                            turns.extend(
                                words.filter(|words| *words != "broken").map(|_| turn("c", 9, "three", "sdk-new")),
                            );
                            let state = json!({ "turns": turns, "origin": copy });
                            write(
                                &mut stream,
                                &json!({ "id": id, "result": { "snapshot": { "state": state } } }).to_string(),
                            );
                            continue;
                        }
                        if chat.starts_with("ahp-session:/") {
                            let asked = calls
                                .lock()
                                .unwrap()
                                .iter()
                                .rev()
                                .find(|c| c["method"] == "createSession")
                                .unwrap()["params"]["config"]
                                .clone();
                            let mode =
                                asked["mode"].as_str().filter(|mode| *mode != "autopilot").unwrap_or("interactive");
                            let state = json!({ "defaultChat": "ahp-chat:/new", "config": { "values": { "isolation": asked["isolation"], "mode": mode } } });
                            write(
                                &mut stream,
                                &json!({ "id": id, "result": { "snapshot": { "state": state } } }).to_string(),
                            );
                            continue;
                        }
                        if name == "mute" && !request["params"]["view"].is_null() {
                            continue;
                        }
                        // The fifth has no answer yet.
                        let used = json!([{ "usage": { "_meta": { "vscode.modelCall": { "sdkSessionId": format!("{name}-{}", &chat[10..]) } } } }, {}]);
                        let mut state = json!({ "turns": if chat == "ahp-chat:/5" { json!([]) } else { used } });
                        if name == "live" {
                            state["activeTurn"] = live::tests::turn();
                        } else if request["params"]["view"] == json!({ "turns": 1 }) {
                            let end =
                                json!([{ "kind": "markdown" }, { "kind": "error", "resumable": name == "broke" }]);
                            let message = json!({ "text": "before", "agent": { "uri": "made-up:/reviewer" } });
                            state = json!({ "turns": [{ "id": "t9", "message": message, "responseParts": end }], "queuedMessages": [], "activeTurn": (name == "sdk").then(live::tests::turn) });
                            // What it took although nobody heard so.
                            let calls = calls.lock().unwrap();
                            let taken = calls
                                .iter()
                                .map(|c| &c["params"]["action"])
                                .find(|a| a["message"]["text"] == "lost there");
                            state["queuedMessages"].as_array_mut().unwrap().extend(taken.cloned());
                            // This editor lets nobody go on by itself.
                            let changed = calls
                                .iter()
                                .rev()
                                .filter_map(|c| c["params"]["action"]["config"]["mode"].as_str())
                                .find(|mode| *mode != "autopilot");
                            let level = calls
                                .iter()
                                .rev()
                                .find_map(|c| c["params"]["action"]["config"]["autoApprove"].as_str());
                            if chat == "ahp-chat:/2" {
                                state["backgroundWork"] = json!([{ "kind": "shell", "id": "w", "label": "Serve" }]);
                            }
                            if name == "sdk" {
                                state["config"] = json!({ "values": { "mode": changed.unwrap_or("interactive"), "autoApprove": level.unwrap_or("default") } });
                            }
                        }
                        json!({ "id": id, "result": { "snapshot": { "state": state } } })
                    }
                    "unsubscribe" => continue, // It has no answer.
                    "completions" => {
                        assert_eq!(
                            request["params"],
                            json!({ "channel": "ahp-chat:/1", "kind": "userMessage", "text": "/", "offset": 1 })
                        );
                        let item = |text: &str, meta: Value| json!({ "insertText": text, "attachment": { "type": "simple", "_meta": meta } });
                        json!({ "id": id, "result": { "items": [
                            item("/compact ", json!({ "description": "Shorten" })), item("/mcp list ", json!({})),
                            item("/yolo ", json!({ "action": { "applyConfig": {} } })), item("/notes ", json!({ "isSkill": true })),
                        ] } })
                    }
                    "dispatchAction"
                        if request["params"]["action"]["message"]["text"]
                            .as_str()
                            .is_some_and(|text| text.starts_with("lost")) =>
                    {
                        break;
                    }
                    _ => json!({ "id": id, "result": { "serverSeq": 1 } }),
                };
                write(&mut stream, &answer.to_string());
                let chat = request["params"]["channel"].as_str().unwrap_or_default();
                if (chat == "ahp-chat:/new" || name == "cut") && request["method"] == "dispatchAction" {
                    let told = |chat: &str, action: Value| {
                        json!({ "method": "action", "params": { "channel": chat, "action": action } }).to_string()
                    };
                    let used = |id: &str| json!({ "type": "chat/usage", "usage": { "_meta": { "vscode.modelCall": { "sdkSessionId": id } } } });
                    write(&mut stream, &told("ahp-chat:/1", used("another")));
                    match request["params"]["action"]["message"]["text"].as_str().unwrap() {
                        "broken" => write(
                            &mut stream,
                            &told(
                                chat,
                                json!({ "type": "chat/error", "part": { "error": { "message": "No credit" } } }),
                            ),
                        ),
                        _ => write(&mut stream, &told(chat, used("sdk-new"))),
                    }
                }
                if name == "live" && !request["params"]["view"].is_null() {
                    for (chat, action) in [("ahp-chat:/9", json!({ "type": "chat/turnComplete" }))]
                        .into_iter()
                        .chain(live::tests::actions().into_iter().map(|a| ("ahp-chat:/1", a)))
                    {
                        write(
                            &mut stream,
                            &json!({ "method": "action", "params": { "channel": chat, "action": action } }).to_string(),
                        );
                    }
                    // In the silence after that it only asks whether somebody is there.
                    let _ = stream.get_mut().write_all(&[0x89, 0]);
                }
            }
        }
    });
    port
}
