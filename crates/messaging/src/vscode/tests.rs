use super::*;
use crate::local::Until;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

fn send(folder: &Path, session: &str, key: &str, text: &str, now: bool, pictures: &[Sent], choice: &Choice) -> Res<()> {
    super::send(folder, session, &Words { key, text, now, pictures, choice }, false)
}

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
                        // A new session. This editor lets nobody go on by itself.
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

#[test]
fn sessions_are_listed_and_follow_ups_queued_through_the_editor() {
    let dir = std::env::temp_dir().join(format!("agentmind-vscode-{}", std::process::id()));
    let entries = dir.join("agent-host").join("local-endpoint").join("entries");
    std::fs::create_dir_all(&entries).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let port = host("sdk", calls.clone());
    let entry = |port: u16| json!({ "schemaVersion": 2, "type": "editor", "connectionToken": "quokka-77", "endpoint": { "type": "tcp", "host": "127.0.0.1", "port": port } });
    std::fs::write(entries.join("live.json"), entry(port).to_string()).unwrap();
    // An editor that has quit leaves its entry behind.
    std::fs::write(entries.join("stale.json"), entry(1).to_string()).unwrap();
    std::fs::write(
        entries.join("old.json"),
        json!({ "schemaVersion": 1, "endpoint": { "type": "tcp", "host": "127.0.0.1", "port": port } }).to_string(),
    )
    .unwrap();

    let mut got: Vec<_> =
        sessions(&dir, &[]).unwrap().into_iter().map(|s| (s.session, s.cwd, s.busy, s.needs_you.is_some())).collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("sdk-1".into(), "/Users/me/my shop".into(), Some(false), false),
            ("sdk-2".into(), "/Users/me/my shop".into(), Some(true), true),
        ]
    );
    // The sixth is old, and the third was archived.
    let finished = |cwd: &str| {
        let wanted: Vec<_> = ["sdk-3", "sdk-6"].iter().map(|id| (id.to_string(), cwd.to_string())).collect();
        sessions(&dir, &wanted)
            .unwrap()
            .into_iter()
            .map(|s| s.session)
            .filter(|id| !["sdk-1", "sdk-2"].contains(&id.as_str()))
            .collect::<Vec<_>>()
    };
    assert_eq!([finished("/other"), finished("/Users/me/my shop")], [vec![], vec!["sdk-6".to_string()]]);
    assert!(runs(&dir));

    let offered: Vec<_> = commands(&dir, "sdk-1").into_iter().map(|c| (c.name, c.about)).collect();
    assert_eq!(offered, [("compact".into(), "Shorten".into()), ("notes".into(), String::new())]);
    send(&dir, "sdk-1", "k1", "hello", false, &[], &Choice::default()).unwrap();
    assert!(
        send(&dir, "nope", "k2", "hello", false, &[], &Choice::default())
            .unwrap_err()
            .to_string()
            .contains("not running")
    );
    send(&dir, "sdk-2", "k3", "stop there", true, &[], &Choice::default()).unwrap();
    send(&dir, "sdk-6", "k4", "go on", false, &[("image/png", "b25l".into())], &Choice::default()).unwrap();
    // A choice goes with the message, and only one that the editor offers.
    let offered: Vec<_> =
        models(&dir, "sdk-1").unwrap().into_iter().map(|m| (m.id, m.name, m.efforts.len(), m.effort)).collect();
    assert_eq!(
        offered,
        [("gpt-6-sol".into(), "GPT 6 Sol".into(), 2, Some("low".into())), ("glm-6".into(), "GLM 6".into(), 0, None)]
    );
    assert!(models(&dir, "nope").is_err());
    assert_eq!(
        sizes(&dir, ["sdk-1", "nope"].map(|id| (id.into(), String::new())).to_vec()),
        [("sdk-1".into(), 90_000)]
    );
    send(&dir, "sdk-6", "k5", "think", false, &[], &Choice::new(Some("gpt-6-sol"), Some("high"))).unwrap();
    for odd in [Choice::new(Some("off"), None), Choice::new(Some("glm-6"), Some("high"))] {
        assert!(
            send(&dir, "sdk-6", "k6", "never", false, &[], &odd).unwrap_err().to_string().contains("nothing was sent")
        );
    }
    // Only the turn that was meant.
    calls.lock().unwrap().push(json!({ "jsonrpc": "2.0" }));
    assert_eq!([stop(&dir, "sdk-1", "before").unwrap(), stop(&dir, "sdk-1", "t").unwrap()], [false, true]);
    assert!(stop(&dir, "nope", "t").is_err());
    std::fs::remove_dir_all(&dir).unwrap();

    let mut calls = calls.lock().unwrap();
    let after = calls.iter().position(|c| c["method"].is_null()).unwrap();
    let stops: Vec<_> =
        calls.drain(after..).filter(|c| c["method"] == "dispatchAction").map(|c| c["params"].clone()).collect();
    assert_eq!(stops.len(), 1);
    assert_eq!(
        (&stops[0]["channel"], &stops[0]["action"]["type"], &stops[0]["action"]["turnId"]),
        (&json!("ahp-chat:/1"), &json!("chat/turnCancelled"), &json!("t"))
    );
    assert!(calls.iter().all(|c| c["jsonrpc"] == "2.0"));
    let actions: Vec<_> = calls.iter().filter(|c| c["method"] == "dispatchAction").collect();
    assert_eq!(actions.len(), 4, "only the known sessions get it");
    assert_eq!(
        actions[3]["params"]["action"]["message"]["model"],
        json!({ "id": "gpt-6-sol", "config": { "thinkingLevel": "high" } })
    );
    assert_eq!(actions[2]["params"]["channel"], "ahp-chat:/6");
    let picture = json!([{ "type": "embeddedResource", "label": "Picture", "displayKind": "image", "contentType": "image/png", "data": "b25l" }]);
    assert_eq!(
        actions.iter().map(|a| &a["params"]["action"]["message"]["attachments"]).collect::<Vec<_>>(),
        [&Value::Null, &Value::Null, &picture, &Value::Null]
    );
    assert_eq!(
        (&actions[1]["params"]["channel"], &actions[1]["params"]["action"]["kind"]),
        (&json!("ahp-chat:/2"), &json!("steering"))
    );
    assert_eq!(actions[0]["params"]["channel"], "ahp-chat:/1");
    let action = &actions[0]["params"]["action"];
    assert_eq!((action["type"].as_str(), action["kind"].as_str()), (Some("chat/pendingMessageSet"), Some("queued")));
    assert_eq!(action["id"], "agentmind-k1");
    let message = json!({ "text": "hello", "origin": { "kind": "user" }, "agent": { "uri": "made-up:/reviewer" } });
    assert_eq!(action["message"], message, "the person's own agent stays");
    let before =
        calls.iter().position(|c| c["method"] == "subscribe" && c["params"]["channel"] == "ahp-chat:/1").unwrap();
    assert!(before < calls.iter().position(|c| c["method"] == "dispatchAction").unwrap());
}

#[test]
fn a_chat_changes_its_mode_before_it_gets_the_text() {
    let dir = std::env::temp_dir().join(format!("agentmind-vscode-mode-{}", std::process::id()));
    let entries = dir.join("agent-host").join("local-endpoint").join("entries");
    std::fs::create_dir_all(&entries).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": host("sdk", calls.clone()) });
    std::fs::write(
        entries.join("sdk.json"),
        json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string(),
    )
    .unwrap();
    let now = || modes(&dir, "sdk-1").map(|modes| (modes.now.unwrap().name, modes.all.len())).unwrap();
    assert_eq!(now(), ("Interactive".into(), 4));
    let with = |id: &str| {
        send(&dir, "sdk-1", "k", id, false, &[], &Choice { mode: Some(id.into()), ..Choice::default() })
            .map_err(|e| e.to_string())
    };
    with("plan").unwrap();
    assert_eq!(now(), ("Plan".into(), 4));
    with("allow-all").unwrap();
    assert_eq!(now(), ("Allow all".into(), 4));
    with("plan").unwrap();
    assert_eq!(now(), ("Plan".into(), 4), "the checks are back");
    assert!(
        with("autopilot").unwrap_err().contains("did not change the mode")
            && with("full-access").unwrap_err().contains("does not offer")
    );
    std::fs::remove_dir_all(&dir).unwrap();
    let calls = calls.lock().unwrap();
    let actions: Vec<_> =
        calls.iter().filter(|c| c["method"] == "dispatchAction").map(|c| &c["params"]["action"]).collect();
    assert_eq!(actions.len(), 7, "no words go in another mode");
    assert_eq!(
        (&actions[2]["config"], &actions[4]["config"]),
        (&json!({ "autoApprove": "autoApprove" }), &json!({ "mode": "plan", "autoApprove": "default" }))
    );
    assert_eq!(
        (actions[0], &actions[1]["message"]["text"]),
        (&json!({ "type": "chat/configChanged", "config": { "mode": "plan" } }), &json!("plan"))
    );
}

#[test]
fn a_page_follows_its_chat_and_leaves_it() {
    use agentmind::live::{Did, Turn, now};
    let dir = std::env::temp_dir().join(format!("agentmind-vscode-live-{}", std::process::id()));
    let entries = dir.join("agent-host").join("local-endpoint").join("entries");
    std::fs::create_dir_all(&entries).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": host("live", calls.clone()) });
    std::fs::write(
        entries.join("live.json"),
        json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string(),
    )
    .unwrap();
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
    let left = || {
        calls
            .lock()
            .unwrap()
            .iter()
            .any(|c: &Value| c["method"] == "unsubscribe" && c["params"]["channel"] == "ahp-chat:/1")
    };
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
        std::fs::write(
            file.unwrap().path(),
            json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string(),
        )
        .unwrap();
    }
    let mut found: Vec<_> = sessions(&dir, &[]).unwrap().into_iter().map(|s| s.session).collect();
    found.sort();
    assert_eq!(found, ["one-1", "one-2", "two-1", "two-2"]);
    send(&dir, "two-1", "k", "hello", false, &[], &Choice::default()).unwrap();
    let got = logs.map(|(_, calls)| calls.lock().unwrap().iter().filter(|c| c["method"] == "dispatchAction").count());
    assert_eq!(got, [0, 0, 1]);
    let error = send(&dir, "two-1", "k", "lost", false, &[], &Choice::default()).unwrap_err().to_string();
    assert!(error.contains("may have arrived"), "{error}");
    send(&dir, "two-1", "k", "lost there", false, &[], &Choice::default()).unwrap(); // The chat shows it.
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_turn_that_failed_holds_up_the_queue_until_the_person_lets_it_go_on() {
    let dir = std::env::temp_dir().join(format!("agentmind-vscode-failed-{}", std::process::id()));
    let entries = dir.join("agent-host").join("local-endpoint").join("entries");
    std::fs::create_dir_all(&entries).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": host("broke", calls.clone()) });
    std::fs::write(
        entries.join("a.json"),
        json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string(),
    )
    .unwrap();
    let store = agentmind::store::Store::open(Path::new(":memory:")).unwrap();
    let homes =
        crate::Homes { data: dir.join("no"), codex: dir.join("no"), opencode: dir.join("no"), vscode: dir.clone() };
    let actions = || {
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c["method"] == "dispatchAction")
            .map(|c| c["params"]["action"].clone())
            .collect::<Vec<_>>()
    };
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
        std::fs::write(
            entries.join(format!("{n}.json")),
            json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string(),
        )
        .unwrap();
    }
    let began = Instant::now();
    send(&dir, "sdk-1", "k", "hello", false, &[], &Choice::default()).unwrap();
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
    let mut host = Host {
        app: "VS Code",
        name: String::new(),
        stream: BufReader::new(Box::new(std::io::Cursor::new(frames))),
        next_id: 0,
    };
    assert!(host.read().unwrap_err().to_string().contains("more than fits"));
}

#[test]
fn a_task_starts_in_the_folder_itself_and_its_first_answer_names_it() {
    let dir = std::env::temp_dir().join(format!("agentmind-vscode-start-{}", std::process::id()));
    let entries = dir.join("agent-host").join("local-endpoint").join("entries");
    std::fs::create_dir_all(&entries).unwrap();
    let begin = |text: &str, choice: &Choice| {
        start(&dir, Path::new("/Users/me/my shop"), text, &[("image/png", "b25l".into())], choice)
            .map_err(|e| e.to_string())
    };
    assert_eq!(begin("hello", &Choice::default()).unwrap_err(), OFF);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": host("sdk", calls.clone()) });
    std::fs::write(
        entries.join("a.json"),
        json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string(),
    )
    .unwrap();
    assert_eq!(models_here(&dir).unwrap().len(), 2);
    let with = |mode: &str| Choice { mode: Some(mode.into()), ..Choice::new(Some("gpt-6-sol"), Some("high")) };
    assert_eq!(begin("hello", &with("plan")).unwrap(), "sdk-new");
    assert!(begin("hello", &with("autopilot")).unwrap_err().contains("did not start"));
    assert!(begin("hello", &Choice::new(Some("glm-6"), Some("high"))).unwrap_err().contains("nothing was sent"));
    assert_eq!(begin("broken", &Choice::default()).unwrap_err(), "Copilot stopped with an error: No credit");
    std::fs::remove_dir_all(&dir).unwrap();
    let calls = calls.lock().unwrap();
    let made: Vec<_> = calls.iter().filter(|c| c["method"] == "createSession").map(|c| &c["params"]).collect();
    assert_eq!(
        (made.len(), &made[0]["workingDirectories"][0], &made[0]["config"]),
        (3, &json!("file:///Users/me/my%20shop"), &json!({ "isolation": "folder", "mode": "plan" }))
    );
    let sent: Vec<_> =
        calls.iter().filter(|c| c["method"] == "dispatchAction").map(|c| &c["params"]["action"]).collect();
    assert_eq!((sent.len(), &sent[0]["kind"]), (2, &json!("queued")), "no words go in another mode");
    assert_eq!(
        (&sent[0]["message"]["model"]["config"], &sent[0]["message"]["attachments"][0]["data"]),
        (&json!({ "thinkingLevel": "high" }), &json!("b25l"))
    );
}

#[test]
fn a_copy_ends_at_a_turn_and_goes_on_with_other_words() {
    let dir = std::env::temp_dir().join(format!("agentmind-vscode-cut-{}", std::process::id()));
    let entries = dir.join("agent-host").join("local-endpoint").join("entries");
    std::fs::create_dir_all(&entries).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": host("cut", calls.clone()) });
    std::fs::write(
        entries.join("a.json"),
        json!({ "schemaVersion": 2, "connectionToken": "quokka-77", "endpoint": endpoint }).to_string(),
    )
    .unwrap();
    let copy = |keep: Keep, text: &str| {
        fork(&dir, "cut-1", Path::new("/shop"), keep, text, &[], &Choice::default()).map_err(|e| e.to_string())
    };
    let said = |at: &'static str, words: Option<&'static str>| Said { at, words };
    let listed = || {
        sessions(&dir, &[])
            .unwrap()
            .into_iter()
            .map(|s| (s.session, s.busy))
            .filter(|(id, _)| !["cut-2", "cut-5"].contains(&id.as_str()))
            .collect::<Vec<_>>()
    };

    // One that failed has no name of its own yet, so it is not taken for the old one.
    assert_eq!(
        copy(Keep::With(said("2026-01-02T03:04:02.000Z", None)), "broken").unwrap_err(),
        "Copilot stopped with an error: No credit"
    );
    assert_eq!(listed(), [("cut-1".to_string(), Some(false))]);
    assert_eq!(copy(Keep::Before(said("2026-01-02T03:04:05.030Z", Some("two"))), "three").unwrap(), "sdk-new");
    assert_eq!(listed(), [("cut-1".to_string(), Some(false)), ("sdk-new".to_string(), Some(true))]);
    assert!(
        fork(&dir, "nope", Path::new("/shop"), Keep::All, "three", &[], &Choice::default())
            .unwrap_err()
            .to_string()
            .contains("Open this session")
    );
    std::fs::remove_dir_all(&dir).unwrap();

    let calls = calls.lock().unwrap();
    let made: Vec<_> = calls.iter().filter(|c| c["method"] == "createChat").map(|c| &c["params"]).collect();
    assert_eq!(
        (made.len(), &made[1]["channel"], &made[1]["source"]),
        (2, &json!("ahp-session:/1"), &json!({ "kind": "fork", "chat": "ahp-chat:/1", "turnId": "a" }))
    );
    let sent = calls.iter().rfind(|c| c["method"] == "dispatchAction").unwrap();
    assert_eq!(
        (&sent["params"]["channel"], &sent["params"]["action"]["message"]["text"]),
        (&made[1]["chat"], &json!("three"))
    );
}
