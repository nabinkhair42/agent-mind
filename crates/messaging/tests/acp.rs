//! Runs tasks, follow-ups, a stop and a permission over the Agent Client Protocol against stand-ins for `cursor-agent`,
//! `agy`, `kiro-cli`, `grok` and `copilot`: copies of this program.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

use agentmind::ingest::{Ingester, transcripts};
use agentmind::live::{Did, Permission};
use agentmind::models::Choice;
use agentmind::modes::Mode;
use agentmind::store::Store;
use agentmind::team::Peer;
use agentmind::{steps, usage};
use agentmind_messaging::{
    Agent, Homes, KEPT, again, can_start, commands, copies, deliver, end_ours, enqueue, enqueue_command, enqueue_from,
    enqueue_with, fork, go_on, listen, live_sessions, models, permit, queued, send_now, session_modes, start,
    start_from, stop, task_models, task_modes, tell,
};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use std::{env, fs};

fn main() {
    let me = env::current_exe().unwrap();
    let args: Vec<String> = env::args().skip(1).collect();
    match me.file_stem().unwrap().to_str().unwrap() {
        "shell" => print!("{}", root().join("bin").display()),
        name @ ("cursor-agent" | "agy" | "kiro-cli" | "grok" | "copilot") => agent(name, &args),
        _ if args.iter().any(|a| a == "--list") => println!("sessions_run_over_the_protocol: test"),
        _ => sessions_run_over_the_protocol(),
    }
}

fn root() -> PathBuf {
    env::var("FAKE").unwrap().into()
}

fn note(name: &str, what: &str) {
    fs::File::options()
        .append(true)
        .create(true)
        .open(root().join(name))
        .unwrap()
        .write_all(format!("{what}\n").as_bytes())
        .unwrap();
}

fn say(message: Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{message}").unwrap();
    out.flush().unwrap();
}

fn agent(name: &str, args: &[String]) {
    let args = args.join(" ");
    match (name, args.as_str()) {
        ("copilot", "--version") => return println!("GitHub Copilot CLI 1.0.130."),
        (_, "--version") => return println!("{name} 3.1.0"),
        ("agy", "conversations list --limit 0") => {
            return print!("{}", fs::read_to_string(root().join("listed")).unwrap());
        }
        ("agy", "acp --dangerously-skip-permissions") => note(name, "runs free"),
        ("cursor-agent" | "agy", "acp")
        | ("kiro-cli", "acp --agent-engine=v3")
        | ("grok", "--no-auto-update agent stdio")
        | ("copilot", "--acp --stdio") => note(name, "runs"),
        other => panic!("{other:?}"),
    }
    let (first, modes) = match name {
        "cursor-agent" => ("made-cursor", ["agent", "plan"]),
        "agy" => ("made-agy", ["default", "plan"]),
        "kiro-cli" => ("sess_kiro", ["vibe", "autonomous"]),
        "grok" => ("made-grok", ["none", "none"]),
        _ => ("made-copilot", ["https://x.test/session-modes#agent", "https://x.test/session-modes#autopilot"]),
    };
    let session = std::cell::Cell::new(first);
    // Antigravity has the older form here.
    let all_allowed = std::cell::Cell::new(false);
    let options = |mode: &str, model: &str| {
        let all = |values: [&str; 2]| values.map(|value| json!({ "value": value, "name": value }));
        // Grok Build names no modes.
        let mode = json!({ "id": "mode", "category": if name == "grok" { "other" } else { "mode" }, "type": "select", "currentValue": mode, "options": all(modes) });
        json!({ "configOptions": [
            mode,
            { "id": "model", "category": "model", "type": "select", "currentValue": model, "options": all(["small", "big"]) },
            { "id": if name == "copilot" { "allow_all" } else { "other" }, "type": "select", "currentValue": if all_allowed.get() { "on" } else { "off" }, "options": all(["on", "off"]) },
        ] })
    };
    let older = json!({ "modes": { "currentModeId": modes[0], "availableModes": modes.map(|id| json!({ "id": id, "name": id })) },
        "models": { "currentModelId": "small", "availableModels": [{ "modelId": "small", "name": "Small" }, { "modelId": "big", "name": "Big" }] } });
    let opened = |old: bool| if name == "agy" { older.clone() } else { options(modes[old as usize], "small") };
    let update = |update: Value| {
        say(
            json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": session.get(), "update": update } }),
        )
    };
    let says = |text: &str| {
        update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } }))
    };
    let mut signed_in = name != "grok";
    let (mut now, mut turn) = ((modes[0].to_string(), "small".to_string()), Value::Null);
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let got: Value = serde_json::from_str(&line).unwrap();
        let (id, params) = (&got["id"], &got["params"]);
        let answer = |result: Value| say(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
        let refuse = |code: i64, why: &str| {
            say(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": why } }))
        };
        match got["method"].as_str().unwrap_or_default() {
            "initialize" => {
                println!("not JSON");
                let can = if name == "agy" { json!({ "fork": {} }) } else { json!({}) };
                let ways =
                    if name == "grok" { json!([{ "id": "grok.com" }, { "id": "cached_token" }]) } else { json!([]) };
                answer(
                    json!({ "protocolVersion": 1, "authMethods": ways, "agentInfo": { "version": "1.0.130" }, "agentCapabilities": { "loadSession": true, "promptCapabilities": { "image": true }, "sessionCapabilities": can } }),
                );
            }
            _ if root().join("signed-out").exists() => refuse(-32000, "Authentication required"),
            "authenticate" => {
                note(name, &format!("signs in {}", params["methodId"].as_str().unwrap()));
                signed_in = true;
                answer(json!({}));
            }
            _ if !signed_in => refuse(-32000, "Authentication required"),
            "session/new" => {
                note(name, &format!("preset {}", params["_meta"]["kiro"]["policyPreset"]));
                let mut result = opened(false);
                result["sessionId"] = session.get().into();
                answer(result);
                update(
                    json!({ "sessionUpdate": "available_commands_update", "availableCommands": [{ "name": "review", "description": "Looks" }, { "name": "yolo", "description": "Frees" }] }),
                );
            }
            "session/fork" => {
                note(name, &format!("fork {}", params["sessionId"].as_str().unwrap()));
                session.set("made-copy");
                let mut result = opened(true);
                result["sessionId"] = "made-copy".into();
                answer(result);
            }
            "session/load" => {
                note(name, &format!("load {}", params["sessionId"].as_str().unwrap()));
                note(name, &format!("preset {}", params["_meta"]["kiro"]["policyPreset"]));
                now.0 = modes[1].into();
                says("Said long ago");
                answer(opened(true));
            }
            "session/set_config_option" => {
                note(
                    name,
                    &format!("set {} {}", params["configId"].as_str().unwrap(), params["value"].as_str().unwrap()),
                );
                if params["configId"] == "allow_all" {
                    all_allowed.set(params["value"] == "on");
                    answer(options(&now.0, &now.1));
                    continue;
                }
                let part = if params["configId"] == "mode" { &mut now.0 } else { &mut now.1 };
                *part = params["value"].as_str().unwrap().into();
                answer(options(&now.0, &now.1));
            }
            method @ ("session/set_mode" | "session/set_model") => {
                note(name, &format!("{method} {}", params["modeId"].as_str().or(params["modelId"].as_str()).unwrap()));
                answer(json!({}));
            }
            "session/prompt" => {
                let text = params["prompt"][0]["text"].as_str().unwrap();
                note(name, &format!("prompt {text}"));
                match text {
                    "refuse" => refuse(-32602, "made up"),
                    "die" => std::process::exit(1),
                    "wait" => {
                        turn = id.clone();
                        update(
                            json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "Hm" } }),
                        );
                    }
                    "ask" => {
                        turn = id.clone();
                        update(
                            json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "List", "kind": "execute", "status": "pending", "rawInput": { "command": "ls -la" } }),
                        );
                        let options = json!([{ "optionId": "all", "name": "Always", "kind": "allow_always" }, { "optionId": "yes", "name": "Yes", "kind": "allow_once" }, { "optionId": "no", "name": "No", "kind": "reject_once" }]);
                        say(
                            json!({ "jsonrpc": "2.0", "id": 0, "method": "session/request_permission", "params": { "sessionId": session.get(), "toolCall": { "toolCallId": "t1" }, "options": options } }),
                        );
                    }
                    _ => {
                        update(json!({ "sessionUpdate": "usage_update", "used": 1200, "size": 200000 }));
                        says("Do");
                        says("ne");
                        answer(json!({ "stopReason": "end_turn" }));
                    }
                }
            }
            "session/cancel" => {
                say(json!({ "jsonrpc": "2.0", "id": turn.take(), "result": { "stopReason": "cancelled" } }))
            }
            "_session/steer" => {
                note(name, &format!("steer {}", params["message"].as_str().unwrap()));
                update(
                    json!({ "sessionUpdate": "session_info_update", "_meta": { "kiro": { "kind": "steering_injected", "messageId": "m1" } } }),
                );
                answer(json!({ "queued": true, "messageId": "m1" }));
            }
            // The answer to a permission.
            "" => {
                note(name, &format!("chosen {}", got["result"]["outcome"]["optionId"].as_str().unwrap_or("nothing")));
                update(
                    json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed", "content": [{ "type": "content", "content": { "type": "text", "text": "cart.rs" } }] }),
                );
                says("Listed");
                say(json!({ "jsonrpc": "2.0", "id": turn.take(), "result": { "stopReason": "end_turn" } }));
            }
            other => refuse(-32601, other),
        }
    }
}

/// What a page of the session hears.
fn hear(homes: &Homes, agent: Agent, session: &str) -> Receiver<Did> {
    let ((tell, told), homes, session) = (channel(), homes.clone(), session.to_string());
    std::thread::spawn(move || {
        drop(listen(&homes, agent, &session, &mut |did| did.is_none_or(|(did, _)| tell.send(did).is_ok())))
    });
    told
}

fn wait_for<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let begun = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(begun.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// One test in a program of its own, because it changes this process's environment.
fn sessions_run_over_the_protocol() {
    let root = env::temp_dir().join(format!("agentmind-acp-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (bin, project) = (root.join("bin"), root.join("project"));
    for dir in [&bin, &project] {
        fs::create_dir_all(dir).unwrap();
    }
    for name in ["shell", "cursor-agent", "agy", "kiro-cli", "grok", "copilot"] {
        fs::copy(env::current_exe().unwrap(), bin.join(format!("{name}{}", env::consts::EXE_SUFFIX))).unwrap();
    }
    // SAFETY: this is the only test in this program and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        env::set_var("FAKE", &root);
        // So a missing program can never lead to a real agent.
        env::set_var("SHELL", bin.join("shell"));
        env::set_var("PATH", &bin);
        env::set_var("LOCALAPPDATA", &root);
        env::remove_var("XAI_API_KEY");
    }
    let got = |name: &str| {
        fs::read_to_string(root.join(name)).unwrap_or_default().lines().map(String::from).collect::<Vec<_>>()
    };
    let homes = Homes {
        data: root.clone(),
        codex: root.join("codex"),
        opencode: root.join("opencode"),
        vscode: root.join("vscode"),
    };
    let mut store = Store::open(&root.join("graph.db")).unwrap();
    store.update_team(&["sam".into()], &[]).unwrap();
    let sam = Peer { id: "sam".into(), name: "Sam".into(), synced_at: String::new() };
    let cwd = project.to_str().unwrap().to_string();
    let source = |path: &str, session: &str| {
        store.conn.execute("INSERT OR IGNORE INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)", [path, session, &cwd]).unwrap();
    };
    source("t", "s");
    let none = Choice::default();
    let choose = |mode: &str| Choice {
        model: Some("big".into()),
        mode: Some(mode).filter(|mode| !mode.is_empty()).map(Into::into),
        ..Choice::default()
    };

    let all = [
        (
            Agent::Cursor,
            "cursor-agent",
            "made-cursor",
            "plan",
            "/d/cursor/projects/agentmind-acp/agent-transcripts/made-cursor/made-cursor.jsonl",
        ),
        (
            Agent::Antigravity,
            "agy",
            "made-agy",
            "plan",
            "/h/.gemini/antigravity-cli/brain/made-agy/.system_generated/logs/transcript.jsonl",
        ),
        (Agent::Kiro, "kiro-cli", "sess_kiro", "vibe", "/h/.kiro/sessions/0a/sess_kiro/messages.jsonl"),
        (
            Agent::Copilot,
            "copilot",
            "made-copilot",
            "interactive",
            "/h/.copilot/session-state/made-copilot/events.jsonl",
        ),
        // It names no modes. This is version 2, which goes on because AgentMind began it.
        (
            Agent::Grok,
            "grok",
            "made-grok",
            "",
            "/h/.grok/agent-host/projects/w/agent-transcripts/made-grok/made-grok.jsonl",
        ),
    ];
    let status = |session: &str| queued(&store, session).unwrap().last().map(|q| q.status.clone()).unwrap_or_default();
    let runs = |name: &str| got(name).iter().filter(|row| *row == "runs").count();
    let has = |name: &str, row: &str| got(name).iter().filter(|other| *other == row).count();

    fs::write(root.join("signed-out"), "").unwrap();
    let why = start(&store, &homes, Agent::Cursor, &cwd, "Add coupons", &none).unwrap_err().to_string();
    assert_eq!(why, "Cursor is not signed in on this device. Run cursor-agent login in a terminal, then try again.");
    assert!(live_sessions(&store, &homes, Agent::Cursor).unwrap().is_empty());
    fs::remove_file(root.join("signed-out")).unwrap();
    fs::remove_file(root.join("cursor-agent")).unwrap();

    for (agent, name, session, mode, path) in all {
        let said = start_from(&store, &homes, agent, &cwd, &sam, "Add coupons", &none).unwrap_err().to_string();
        assert!(said.contains("Only the person at that computer") && got(name).is_empty(), "{said}");
        // A task, with a model and a mode.
        assert_eq!(start(&store, &homes, agent, &cwd, "Add coupons", &choose(mode)).unwrap(), session);
        assert_eq!(has(name, "prompt Add coupons"), 1);
        assert!(got(name).iter().any(|row| row.ends_with(" big")), "{:?}", got(name));
        assert_eq!(got(name).iter().any(|row| row.ends_with(" plan")), mode == "plan", "{:?}", got(name));
        assert_eq!(
            models(&homes, agent).unwrap().iter().map(|model| model.id.as_str()).collect::<Vec<_>>(),
            ["small", "big"]
        );
        assert_eq!(runs(name), 1, "the models are known from the session");
        source(path, session);
        store.conn.execute("INSERT OR IGNORE INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', 'Cart', '', '2026-01-02T03:04:05Z')", [session]).unwrap();
        assert!(again(&store).unwrap().contains(&(agent, false, session.to_string())));
        // Copilot's own program comes before VS Code, and what a task can choose is from it.
        fs::create_dir_all(root.join("vscode/agent-host")).unwrap();
        let modes = task_modes(&homes, agent).unwrap();
        assert!(
            can_start(&homes, agent)
                && (mode.is_empty() || modes.iter().any(|known| known.id == mode))
                && modes.iter().all(|mode| mode.id != "autopilot")
        );
        assert_eq!(task_models(&homes, agent).unwrap().len(), 2);

        // The next words go to the same program, a command too.
        let next = || {
            wait_for("it is free", || {
                live_sessions(&store, &homes, agent)
                    .unwrap()
                    .into_iter()
                    .find(|s| s.busy == Some(false) && s.session == session)
            })
        };
        next();
        assert_eq!(
            commands(&homes, agent, session).iter().map(|command| command.name.as_str()).collect::<Vec<_>>(),
            ["review"],
            "not one that frees it"
        );
        enqueue_command(&store, session, "/review", &none).unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert_eq!((status(session).as_str(), has(name, "prompt /review"), runs(name)), ("sent", 1, 1));
        next();
        enqueue(&store, session, "refuse").unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert!(status(session).starts_with("failed: ") && status(session).ends_with("made up"), "{}", status(session));

        let window = usage::of(&store.conn, &format!("session:{session}"))
            .unwrap()
            .and_then(|usage| usage.window)
            .map(|window| window.used);
        assert_eq!(window, Some(1200));

        // It asks before it runs something, and only the person says yes, once.
        next();
        enqueue(&store, session, "ask").unwrap();
        go_on(&store, session).unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert_eq!(status(session), "sent", "it started on it");
        let page = hear(&homes, agent, session);
        let asked: Permission = wait_for("it asks", || {
            page.try_iter().find_map(|did| if let Did::Wants(asked) = did { Some(asked) } else { None })
        });
        assert_eq!((asked.open, asked.text.as_str()), (true, "ls -la"));
        assert!(live_sessions(&store, &homes, agent).unwrap()[0].needs_you.is_some());
        permit(&store, &homes, session, &asked.id, true).unwrap();
        assert!(permit(&store, &homes, session, &asked.id, true).is_err());
        next();
        let rest: Vec<Did> = page.try_iter().collect();
        assert!(
            rest.contains(&Did::Over)
                && rest.iter().any(|did| matches!(did, Did::Says { text, .. } if text == "Listed")),
            "{rest:?}"
        );
        assert_eq!((has(name, "chosen yes"), has(name, "chosen all")), (1, 0));

        // A stop ends the turn, and what waits stays.
        enqueue(&store, session, "wait").unwrap();
        deliver(&store, &homes, agent).unwrap();
        let page = hear(&homes, agent, session);
        let turn = wait_for("it names its turn", || {
            page.try_iter().find_map(|did| if let Did::Turn(turn) = did { Some(turn) } else { None })
        });
        let later = enqueue(&store, session, "later").unwrap();
        if agent == Agent::Kiro {
            assert!(live_sessions(&store, &homes, agent).unwrap()[0].joins);
            send_now(&store, session, later).unwrap();
            deliver(&store, &homes, agent).unwrap();
            assert_eq!((status(session).as_str(), has(name, "steer later")), ("sent", 1));
            enqueue(&store, session, "later").unwrap();
        }
        stop(&store, &homes, session, "acp-0").unwrap();
        assert!(live_sessions(&store, &homes, agent).unwrap()[0].busy == Some(true), "only the turn that was named");
        stop(&store, &homes, session, &turn).unwrap();
        next();
        deliver(&store, &homes, agent).unwrap();
        assert_eq!((status(session).as_str(), has(name, "prompt later")), ("waiting", 0));

        // AgentMind ends. The session goes on later, never without checks, and not for a teammate.
        end_ours();
        assert!(live_sessions(&store, &homes, agent).unwrap().is_empty());
        fs::write(root.join("listed"), format!("ID STATUS TITLE\n{session} active Add coupons\n")).unwrap();
        go_on(&store, session).unwrap();
        if agent == Agent::Antigravity {
            deliver(&store, &homes, agent).unwrap();
            assert!(status(session).contains("open somewhere else") && runs(name) == 1, "{}", status(session));
            enqueue(&store, session, "later").unwrap();
            go_on(&store, session).unwrap();
        }
        fs::write(root.join("listed"), format!("ID STATUS TITLE\n{session} idle Add coupons\n")).unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert_eq!(
            (status(session).as_str(), has(name, "prompt later"), runs(name)),
            ("sent", 1, 2),
            "{:?}",
            got(name)
        );
        assert_eq!(has(name, &format!("load {session}")), 1);
        if matches!(agent, Agent::Kiro | Agent::Copilot) {
            let row = got(name).into_iter().rfind(|row| row.starts_with("set mode ")).unwrap();
            assert!(row.ends_with(if agent == Agent::Kiro { "vibe" } else { "#agent" }), "{row}");
        }
        next();
        assert!(!session_modes(&store, &homes, session).unwrap().all.iter().any(|mode| mode.id == "autopilot"));
        enqueue_with(&store, session, "more", &Choice { model: None, ..choose(mode) }).unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert_eq!(status(session), "sent");
        next();

        // Without checks after a yes of the person: only their words go there, also with a new program. Cursor and Grok
        // Build have no such mode.
        let free = task_modes(&homes, agent).unwrap().pop().filter(Mode::is_unchecked);
        assert_eq!(free.is_none(), matches!(agent, Agent::Cursor | Agent::Grok));
        if let Some(free) = free {
            let frees = || match agent {
                Agent::Antigravity => has(name, "runs free"),
                Agent::Kiro => has(name, r#"preset ["allow-all"]"#),
                _ => has(name, "set allow_all on"),
            };
            enqueue_with(&store, session, "free", &Choice { mode: Some(free.id.clone()), ..none.clone() }).unwrap();
            deliver(&store, &homes, agent).unwrap();
            assert_eq!(
                (status(session).as_str(), has(name, "prompt free"), frees()),
                ("sent", 1, 1),
                "{:?}",
                got(name)
            );
            next();
            let now = || session_modes(&store, &homes, session).unwrap().now;
            assert_eq!(now(), Some(free.clone()));
            for ended in [false, true] {
                if ended {
                    end_ours();
                    assert_eq!(now(), Some(free.clone()));
                }
                enqueue_from(&store, session, &sam, "from Sam", &none).unwrap();
                deliver(&store, &homes, agent).unwrap();
                assert!(
                    status(session) == format!("failed: {KEPT}")
                        || ended && status(session).contains("Only the person"),
                    "{}",
                    status(session)
                );
                // Only the process that runs it knows its mode for sure before it is delivered.
                match tell(&store, &Homes::default(), None, "/made/up", session, "from an agent") {
                    Err(why) => assert!(why.to_string().contains(KEPT), "{why}"),
                    Ok(_) => {
                        deliver(&store, &homes, agent).unwrap();
                        assert_eq!(status(session), format!("failed: {KEPT}"), "{ended}");
                    }
                }
            }
            enqueue(&store, session, "still free").unwrap();
            go_on(&store, session).unwrap();
            deliver(&store, &homes, agent).unwrap();
            assert_eq!((has(name, "prompt still free"), frees()), (1, 2), "{:?}", got(name));
            next();
            // Another mode ends it, and then others may write again.
            enqueue_with(&store, session, "checked", &Choice { mode: Some(mode.into()), ..none.clone() }).unwrap();
            deliver(&store, &homes, agent).unwrap();
            next();
            assert!(has(name, "prompt checked") == 1 && now().is_none_or(|mode| !mode.is_unchecked()));
            assert!(
                agent != Agent::Copilot
                    || got(name).iter().rfind(|row| row.contains("allow_all")).unwrap().ends_with(" off")
            );
            tell(&store, &Homes::default(), None, "/made/up", session, "from an agent").unwrap();
            deliver(&store, &homes, agent).unwrap();
            assert_eq!((status(session).as_str(), frees()), ("sent", 2));
            next();
            // What follows counts the programs from here.
            fs::write(root.join(name), "runs\nruns\n").unwrap();
        }

        // Its program ends before it said anything: nobody knows, so it never goes twice.
        enqueue(&store, session, "die").unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert!(status(session).contains("may have arrived"), "{}", status(session));
        go_on(&store, session).unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert_eq!((has(name, "prompt die"), runs(name)), (1, 2));
        enqueue_from(&store, session, &sam, "from Sam", &none).unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert!(status(session).contains("Only the person at that computer") && runs(name) == 2, "{}", status(session));

        // A copy goes on beside it, where the server makes one.
        assert_eq!(copies(&store, &homes, agent, session, false).unwrap(), agent == Agent::Antigravity);
        let copy = fork(&store, &homes, agent, session, "another way").map_err(|e| e.to_string());
        if agent == Agent::Antigravity {
            assert_eq!(copy.as_deref(), Ok("made-copy"));
            assert_eq!([format!("fork {session}"), "prompt another way".into()].map(|row| has(name, &row)), [1, 1]);
            wait_for("the copy is free", || {
                live_sessions(&store, &homes, agent)
                    .unwrap()
                    .into_iter()
                    .find(|s| s.busy == Some(false) && s.session == "made-copy")
            });
        } else {
            assert!(copy.unwrap_err().contains("cannot copy a session") && has(name, "prompt another way") == 0);
        }
    }

    // Cursor writes nothing down, so AgentMind does, and reads it like the others.
    let written = transcripts(&[(Agent::Cursor, &root.join("cursor"))]);
    let [(agent, path)] = &written[..] else { panic!("{written:?}") };
    let mut read = Store::open(Path::new(":memory:")).unwrap();
    assert!(Ingester::new().file(&mut read, *agent, path).unwrap());
    let said = |sql: &str| {
        read.conn
            .prepare(sql)
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect::<Vec<_>>()
    };
    let words = said(
        "SELECT n.label || ' ' || n.body FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' ORDER BY e.at, n.rowid",
    );
    assert_eq!(words[..2], ["user Add coupons", "assistant Done"], "{words:?}");
    let listed = said(
        "SELECT n.rowid || '' FROM node n JOIN edge e ON e.src = n.id AND e.rel = 'said_in' WHERE n.body = 'Listed'",
    );
    let steps = steps::stretch(&read.conn, listed[0].parse().unwrap()).unwrap().unwrap().steps().unwrap().unwrap();
    assert_eq!(steps.iter().map(|step| step.text.as_str()).collect::<Vec<_>>(), ["ls -la"]);
    let output =
        steps::record(&read.conn, "session:made-cursor").unwrap().unwrap().output(&steps[0].id).unwrap().unwrap();
    assert_eq!(output.text.as_deref(), Some("cart.rs"));

    end_ours();
    drop(store);
    // Windows does not remove a program that has only just ended.
    let _ = fs::remove_dir_all(root);
}
