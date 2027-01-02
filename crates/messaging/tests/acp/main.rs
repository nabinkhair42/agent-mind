//! Runs tasks, follow-ups, a stop and a permission over the Agent Client Protocol against stand-ins for `cursor-agent`,
//! `agy`, `kiro-cli`, `grok` and `copilot`: copies of this program.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

mod stand_in;

use agentmind::ingest::{Ingester, transcripts};
use agentmind::live::{Answer, Did, Permission, Said};
use agentmind::models::Choice;
use agentmind::modes::Mode;
use agentmind::store::Store;
use agentmind::team::Peer;
use agentmind::turns::{Why, paused};
use agentmind::{steps, usage};
use agentmind_messaging::{
    Again, Agent, Homes, KEPT, What, again, can_start, coming, commands, continue_here, copies, deliver, end_ours,
    enqueue, enqueue_command, enqueue_from, enqueue_with, events, facts, fork, go_on, let_go, listen, live_sessions,
    models, permit, queued, send_again, send_now, session_modes, start, start_from, stop, task_models, task_modes,
    tell, turn_to,
};
use serde_json::json;
use stand_in::{agent, root};
use std::net::TcpListener;
use std::path::Path;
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

/// Each of them says in its own way who has a session open.
fn a_session_comes_here_once_its_own_program_ends(
    store: &Store,
    homes: &Homes,
    agent: Agent,
    session: &str,
    runs: &dyn Fn() -> usize,
) {
    let home = homes.data.join("home");
    let path = match agent {
        // Its server does not know the sessions of its own window.
        Agent::Cursor => {
            assert!(continue_here(store, session, None).is_err());
            return;
        }
        Agent::Antigravity => home.join("antigravity-cli/brain/a/logs/transcript.jsonl"),
        Agent::Kiro => home.join(format!(".kiro/sessions/0a/{session}/messages.jsonl")),
        Agent::Copilot => home.join(format!(".copilot/session-state/{session}/events.jsonl")),
        // Version 2 has no list.
        _ => {
            assert!(continue_here(store, session, None).is_err());
            home.join(format!(".grok/sessions/w/{session}/updates.jsonl"))
        }
    };
    let me = std::process::id();
    let (file, open, closed) = match agent {
        Agent::Antigravity => {
            let row = |state: &str| format!("ID STATUS TITLE\n{session} {state} Add coupons\n");
            (homes.data.join("listed"), row("active"), Some(row("idle")))
        }
        Agent::Kiro => {
            (home.join(format!(".kiro/session-leases/{session}.lease")), json!({ "pid": me }).to_string(), None)
        }
        Agent::Copilot => (path.with_file_name(format!("inuse.{me}.lock")), String::new(), None),
        _ => {
            let open = json!([{ "session_id": session, "pid": me }]).to_string();
            (home.join(".grok/active_sessions.json"), open, Some("[]".into()))
        }
    };
    for file in [&path, &file] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
    }
    fs::write(&file, open).unwrap();
    let sql = "UPDATE source SET path = ?2 WHERE session = ?1";
    store.conn.execute(sql, [session, path.to_str().unwrap()]).unwrap();
    let last = || queued(store, session).unwrap().pop().unwrap();
    let deliver = || deliver(store, homes, agent).unwrap();
    let before = runs();

    enqueue(store, session, "come here").unwrap();
    deliver();
    let failed = last().status;
    assert!(facts::is_elsewhere(failed.strip_prefix("failed: ").unwrap()), "{failed}");
    continue_here(store, session, None).unwrap();
    send_again(store, session, last().id).unwrap();
    assert_eq!((deliver(), last().status.as_str(), runs()), (0, "waiting", before), "{agent:?}");
    match closed {
        Some(text) => fs::write(&file, text).unwrap(),
        None => fs::remove_file(&file).unwrap(),
    }
    assert_eq!((deliver(), last().status.as_str(), runs()), (1, "sent", before + 1), "{agent:?}");
    assert!(coming(store).unwrap().is_empty());
    wait_for("it is free", || {
        live_sessions(store, homes, agent).unwrap().into_iter().find(|s| s.busy == Some(false) && s.session == session)
    });
    let_go(store, homes, session, false).unwrap();
    assert!(live_sessions(store, homes, agent).unwrap().iter().all(|live| live.session != session));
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
    let store = Store::open(&root.join("graph.db")).unwrap();
    let sam = Peer { id: "sam".into(), name: "Sam".into(), synced_at: String::new() };
    let cwd = project.to_str().unwrap().to_string();
    let source = |path: &str, session: &str| {
        store.conn.execute("INSERT OR IGNORE INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)", [path, session, &cwd]).unwrap();
    };
    source("t", "s");
    let none = Choice::default();
    let choose = |mode: &str| Choice { model: Some("big".into()), mode: Some(mode.into()), ..Choice::default() };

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
        // This is version 2, which goes on because AgentMind began it.
        (
            Agent::Grok,
            "grok",
            "made-grok",
            "plan",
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
        let said = start_from(&store, &homes, (agent, None), &cwd, &sam, "Add coupons", &none).unwrap_err().to_string();
        assert!(said.contains("Only the person at that computer") && got(name).is_empty(), "{said}");
        assert_eq!(start(&store, &homes, agent, &cwd, "Add coupons", &choose(mode)).unwrap(), session);
        assert_eq!(has(name, "prompt Add coupons"), 1);
        assert!(got(name).iter().any(|row| row.ends_with(" big")), "{:?}", got(name));
        assert_eq!(got(name).iter().any(|row| row.ends_with(" plan")), mode == "plan", "{:?}", got(name));
        assert_eq!(
            models(&homes, agent, None).unwrap().iter().map(|model| model.id.as_str()).collect::<Vec<_>>(),
            ["small", "big"]
        );
        assert_eq!(runs(name), 1, "the models are known from the session");
        if agent == Agent::Kiro {
            assert_eq!(has(name, "set autopilot off"), 1, "it would change files unasked");
        }
        source(path, session);
        store.conn.execute("INSERT OR IGNORE INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', 'Cart', '', '2026-01-02T03:04:05Z')", [session]).unwrap();
        assert!(again(&store).unwrap().contains(&Again { agent, vscode: false, session: session.to_string() }));
        // Copilot's own program comes before VS Code, and what a task can choose is from it.
        fs::create_dir_all(root.join("vscode/agent-host")).unwrap();
        let modes = task_modes(&homes, agent).unwrap();
        assert!(
            can_start(&homes, agent)
                && modes.iter().any(|known| known.id == mode)
                && modes.iter().all(|mode| mode.id != "autopilot")
        );
        assert_eq!(task_models(&homes, agent, None).unwrap().len(), 2);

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
            if agent == Agent::Kiro { &["review", "compact"][..] } else { &["review"] },
            "not one that frees it"
        );
        enqueue_command(&store, session, "/review", &none, None).unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert_eq!((status(session).as_str(), has(name, "prompt /review"), runs(name)), ("sent", 1, 1));
        next();
        if agent == Agent::Kiro {
            kiro_compacts(&store, &homes, session, &status, &|row| has(name, row), &next);
        }
        enqueue(&store, session, "refuse").unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert!(status(session).starts_with("failed: ") && status(session).ends_with("made up"), "{}", status(session));

        let window = usage::of(&store.conn, &format!("session:{session}"))
            .unwrap()
            .and_then(|usage| usage.window)
            .map(|window| window.used);
        assert_eq!(window, Some(1200));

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
        // Another mode counts at once, and the question stays. Two of them have no other here.
        let other = match agent {
            Agent::Cursor => "agent",
            Agent::Antigravity | Agent::Grok => "default",
            _ => mode,
        };
        assert!(turn_to(session, other, Some(Instant::now())).unwrap());
        let modes = session_modes(&store, &homes, session).unwrap();
        assert_eq!(modes.now.unwrap().id, other);
        if agent == Agent::Grok {
            let names: Vec<_> = modes.all.iter().map(|mode| mode.name.as_str()).collect();
            assert_eq!(names, ["Agent", "Plan", "Ask", "Night shift", "Always approve"]);
            assert!(
                turn_to(session, "night-shift", Some(Instant::now())).unwrap()
                    && turn_to(session, "all-of-it", Some(Instant::now())).is_err()
            );
            assert!(!turn_to(session, "always-approve", Some(Instant::now())).unwrap(), "only with the next message");
            assert_eq!(has(name, "session/set_mode night-shift"), 1);
        }
        assert!(live_sessions(&store, &homes, agent).unwrap()[0].needs_you.is_some());
        assert!(permit(&store, &homes, session, &asked.id, &Answer::AllowSession).is_err(), "nobody knows how long");
        permit(&store, &homes, session, &asked.id, &Answer::Allow).unwrap();
        assert!(permit(&store, &homes, session, &asked.id, &Answer::Allow).is_err());
        next();
        // The page hears it from a thread of its own, so a moment after the session is free.
        let mut rest = Vec::new();
        wait_for("it hears the end", || {
            rest.extend(page.try_iter());
            rest.contains(&Did::Over).then_some(())
        });
        assert!(rest.iter().any(|did| matches!(did, Did::Says { text, .. } if text == "Listed")), "{rest:?}");
        assert_eq!((has(name, "chosen yes"), has(name, "chosen all")), (1, 0));

        enqueue(&store, session, "form").unwrap();
        deliver(&store, &homes, agent).unwrap();
        let page = hear(&homes, agent, session);
        let asked: Permission = wait_for("it asks in words", || {
            page.try_iter().find_map(|did| if let Did::Wants(asked) = did { Some(asked) } else { None })
        });
        assert_eq!((asked.open, asked.asks[0].text.as_str(), asked.asks[0].choices.len()), (false, "How?", 2));
        let says = |ix| Answer::Says(vec![Said { picks: vec![ix], words: String::new() }]);
        assert!(permit(&store, &homes, session, &asked.id, &says(2)).is_err(), "no such choice");
        permit(&store, &homes, session, &asked.id, &says(1)).unwrap();
        assert!(permit(&store, &homes, session, &asked.id, &says(0)).is_err());
        next();
        let told = match agent {
            Agent::Cursor | Agent::Grok => {
                r#"{"outcome":{"outcome":"answered","answers":[{"questionId":"way","selectedOptionIds":["s"]}]}}"#
            }
            Agent::Kiro => r#"{"action":"answered","answer":"safe"}"#,
            _ => r#"{"action":"accept","content":{"way":"safe"}}"#,
        };
        assert_eq!(has(name, &format!("form 7 {told}")), 1, "{:?}", got(name));
        let standard = matches!(agent, Agent::Antigravity | Agent::Copilot);
        assert_eq!(has(name, r#"form 8 {"action":"cancel"}"#), usize::from(standard));

        enqueue(&store, session, "wait").unwrap();
        deliver(&store, &homes, agent).unwrap();
        let page = hear(&homes, agent, session);
        let turn = wait_for("it names its turn", || {
            page.try_iter().find_map(|did| if let Did::Turn(turn) = did { Some(turn) } else { None })
        });
        // A mode that the turn has already changes nothing, so the words go into it all the same.
        let now = session_modes(&store, &homes, session).unwrap().now.map(|mode| mode.id);
        let same = Choice { mode: now, ..Choice::default() };
        assert!(same.mode.is_some() || !matches!(agent, Agent::Kiro | Agent::Copilot), "{agent:?}");
        let later = enqueue_with(&store, session, "later", &same).unwrap();
        if matches!(agent, Agent::Kiro | Agent::Copilot | Agent::Grok) {
            assert!(live_sessions(&store, &homes, agent).unwrap()[0].joins);
            send_now(&store, &homes, session, later).unwrap();
            deliver(&store, &homes, agent).unwrap();
            // Grok says a moment after it took it that it has read it. Meanwhile the rounds go on.
            wait_for("it has read it", || {
                live_sessions(&store, &homes, agent).unwrap();
                deliver(&store, &homes, agent).unwrap();
                (status(session) == "sent").then_some(())
            });
            assert_eq!(has(name, "steer later"), 1, "it goes only once");
            enqueue(&store, session, "later").unwrap();
        }
        if agent == Agent::Kiro {
            let now = enqueue_command(&store, session, "/compact", &none, None).unwrap();
            let said = send_now(&store, &homes, session, now).unwrap_err().to_string();
            assert!(said.contains("cannot go into the running one") && has(name, "compact sess_kiro") == 2, "{said}");
            agentmind_messaging::remove(&store, session, now).unwrap();
        }
        stop(&store, &homes, session, "acp-0").unwrap();
        assert!(live_sessions(&store, &homes, agent).unwrap()[0].busy == Some(true), "only the turn that was named");
        stop(&store, &homes, session, &turn).unwrap();
        next();
        deliver(&store, &homes, agent).unwrap();
        assert_eq!((status(session).as_str(), has(name, "prompt later")), ("waiting", 0));
        let log: Vec<What> =
            events(&store, Some(session), 0).unwrap().into_iter().rev().map(|event| event.what).collect();
        for what in [What::Started, What::ProgramStarted, What::Replied, What::NotReplied, What::Queued, What::Arrived]
        {
            assert!(log.contains(&what), "{what:?} in {log:?}");
        }
        let stops: Vec<_> = log
            .into_iter()
            .filter(|what| matches!(what, What::StopAsked | What::StopLate | What::Stopped | What::Forced))
            .collect();
        assert_eq!(stops, [What::StopAsked, What::StopLate, What::StopAsked, What::Stopped]);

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
        // An editor that does not answer holds up nothing in the terminal.
        let editors = root.join("vscode/agent-host/local-endpoint");
        fs::create_dir_all(editors.join("entries")).unwrap();
        let editor = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = json!({ "type": "tcp", "host": "127.0.0.1", "port": editor.local_addr().unwrap().port() });
        fs::write(editors.join("entries/a.json"), json!({ "schemaVersion": 2, "endpoint": endpoint }).to_string())
            .unwrap();
        std::thread::spawn(move || editor.incoming().for_each(drop));
        enqueue_with(&store, session, "more", &Choice { model: None, ..choose(mode) }).unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert_eq!(status(session), "sent");
        fs::remove_dir_all(editors).unwrap();
        next();
        if agent == Agent::Copilot {
            // It can name a model that it does not use, and say yes without changing it.
            let before = has(name, "set model big");
            for text in ["another model", "the same model"] {
                enqueue_with(&store, session, text, &Choice::new(Some("big"), None)).unwrap();
                deliver(&store, &homes, agent).unwrap();
                assert_eq!((status(session).as_str(), has(name, &format!("prompt {text}"))), ("sent", 1));
                next();
            }
            assert_eq!(has(name, "set model big") - before, 2);
            fs::write(root.join("keeps-its-model"), "").unwrap();
            enqueue_with(&store, session, "on the wrong one", &Choice::new(Some("small"), None)).unwrap();
            deliver(&store, &homes, agent).unwrap();
            assert_eq!(status(session), "failed: GitHub Copilot did not change the model, so nothing was sent.");
            assert_eq!(has(name, "prompt on the wrong one"), 0);
            fs::remove_file(root.join("keeps-its-model")).unwrap();
        }

        // Without checks after a yes of the person: only their words go there, also with a new program. Cursor has no
        // such mode.
        let free = task_modes(&homes, agent).unwrap().pop().filter(Mode::is_unchecked);
        assert_eq!(free.is_none(), agent == Agent::Cursor);
        if let Some(free) = free {
            let frees = || match agent {
                Agent::Antigravity => has(name, "runs free"),
                Agent::Kiro => has(name, r#"preset {"kiro":{"policyPreset":["allow-all"]}}"#),
                Agent::Grok => has(name, r#"preset {"yoloMode":true}"#),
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
                from_stranger(&store, session, &sam, "from Sam");
                deliver(&store, &homes, agent).unwrap();
                assert!(
                    status(session) == format!("failed: {KEPT}")
                        || ended && status(session).contains("Only the person"),
                    "{}",
                    status(session)
                );
                // Only the process that runs it knows its mode for sure before it is delivered.
                match tell(&store, &Homes::default(), None, "/made/up", session, "from an agent", false) {
                    Err(why) => assert!(why.to_string().contains(KEPT), "{why}"),
                    Ok(_) => {
                        deliver(&store, &homes, agent).unwrap();
                        let shown = queued(&store, session).unwrap();
                        assert!(
                            shown.iter().all(|q| !q.text.contains("from an agent")),
                            "refused and not shown: {ended}"
                        );
                    }
                }
            }
            enqueue(&store, session, "still free").unwrap();
            go_on(&store, session).unwrap();
            deliver(&store, &homes, agent).unwrap();
            assert_eq!((has(name, "prompt still free"), frees()), (1, 2), "{:?}", got(name));
            next();
            enqueue_with(&store, session, "checked", &Choice { mode: Some(mode.into()), ..none.clone() }).unwrap();
            deliver(&store, &homes, agent).unwrap();
            next();
            assert!(has(name, "prompt checked") == 1 && now().is_none_or(|mode| !mode.is_unchecked()));
            assert!(
                agent != Agent::Copilot
                    || got(name).iter().rfind(|row| row.contains("allow_all")).unwrap().ends_with(" off")
            );
            tell(&store, &Homes::default(), None, "/made/up", session, "from an agent", false).unwrap();
            deliver(&store, &homes, agent).unwrap();
            assert_eq!((status(session).as_str(), frees()), ("sent", 2));
            next();
            fs::write(root.join(name), "runs\nruns\n").unwrap();
        }

        // Its program ends before it said anything: nobody knows, so it never goes twice.
        enqueue(&store, session, "die").unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert!(status(session).contains("may have arrived"), "{}", status(session));
        go_on(&store, session).unwrap();
        deliver(&store, &homes, agent).unwrap();
        assert_eq!((has(name, "prompt die"), runs(name)), (1, 2));
        from_stranger(&store, session, &sam, "from Sam");
        deliver(&store, &homes, agent).unwrap();
        assert!(status(session).contains("Only the person at that computer") && runs(name) == 2, "{}", status(session));

        // An error in the middle of a turn, its program that ends there, and AgentMind that ends: each is told, and
        // "Continue" can be sent again.
        for (text, why) in [
            ("break", "could not finish this: The made-up model broke."),
            ("crash", "ended in the middle of this."),
            ("wait", "This was cut off when AgentMind ended."),
        ] {
            enqueue(&store, session, text).unwrap();
            go_on(&store, session).unwrap();
            deliver(&store, &homes, agent).unwrap();
            if text == "wait" {
                assert!(hear(&homes, agent, session).iter().any(|did| matches!(did, Did::Thinks { .. })));
                end_ours();
                deliver(&store, &homes, agent).unwrap();
            }
            let failed = wait_for("it is told", || {
                live_sessions(&store, &homes, agent).unwrap();
                queued(&store, session).unwrap().pop().filter(|last| last.status.ends_with(why))
            });
            assert_eq!(failed.text, "Continue");
            assert_eq!(queued(&store, session).unwrap().iter().filter(|one| one.status.ends_with(why)).count(), 1);
            let before = has(name, "prompt Continue");
            send_again(&store, session, failed.id).unwrap();
            deliver(&store, &homes, agent).unwrap();
            assert_eq!((has(name, "prompt Continue"), status(session).as_str()), (before + 1, "sent"));
            next();
        }
        if agent == Agent::Antigravity {
            let chosen = has(name, "chosen yes");
            enqueue(&store, session, "later").unwrap();
            deliver(&store, &homes, agent).unwrap();
            wait_for("it asks", || {
                live_sessions(&store, &homes, agent).unwrap().into_iter().find(|live| live.needs_you.is_some())
            });
            let (mut turn, mut asked) = (None, None);
            for did in hear(&homes, agent, session).iter() {
                match did {
                    Did::Turn(name) => turn = Some(name),
                    Did::Wants(wants) => asked = Some(wants.id),
                    _ => {}
                }
                if asked.is_some() {
                    break;
                }
            }
            permit(&store, &homes, session, &asked.unwrap(), &Answer::Allow).unwrap();
            wait_for("it hears the yes", || (has(name, "chosen yes") > chosen).then_some(()));
            let busy = || live_sessions(&store, &homes, agent).unwrap().first().and_then(|live| live.busy);
            assert_eq!(busy(), Some(true), "it says nothing about an end");
            stop(&store, &homes, session, &turn.unwrap()).unwrap();
            assert_eq!(busy(), Some(false));
            next();
        }
        if agent == Agent::Kiro {
            enqueue(&store, session, "deaf").unwrap();
            deliver(&store, &homes, agent).unwrap();
            let page = hear(&homes, agent, session);
            let turn = page.iter().find_map(|did| if let Did::Turn(turn) = did { Some(turn) } else { None }).unwrap();
            stop(&store, &homes, session, &turn).unwrap();
            // Its end is heard a moment later on a busy computer.
            wait_for("it has ended", || live_sessions(&store, &homes, agent).unwrap().is_empty().then_some(()));
            deliver(&store, &homes, agent).unwrap();
            assert_eq!((paused(&store.conn).unwrap()[session].why, status(session).as_str()), (Why::Stopped, "sent"));
        }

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

    end_ours();
    for (agent, name, session, ..) in &all {
        a_session_comes_here_once_its_own_program_ends(&store, &homes, *agent, session, &|| runs(name));
    }

    kiro_branches(&store, &homes, &root, &project, &|row| has("kiro-cli", row));
    end_ours();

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

    let askers = got("askers");
    for (_, _, session, ..) in &all {
        assert!(askers.contains(&format!("{session} {session}")), "{session}: {askers:?}");
    }
    assert!(askers.iter().all(|line| line.split_once(' ').is_some_and(|(own, asker)| own == asker)), "{askers:?}");

    end_ours();
    let left = || fs::read_dir(root.join("acp/askers")).unwrap().count();
    wait_for("the notes to go with their programs", || (left() == 0).then_some(()));
    drop(store);
    // Windows does not remove a program that has only just ended.
    let _ = fs::remove_dir_all(root);
}

/// Of a device that is not connected any more: what comes from there has the narrower rights of ADR 0003. One that is connected
/// has those of the session (ADR 0045).
/// As T3 Code's recording with a real Kiro: its own request, never the words as chat.
fn kiro_compacts(
    store: &Store,
    homes: &Homes,
    session: &str,
    status: &dyn Fn(&str) -> String,
    has: &dyn Fn(&str) -> usize,
    next: &dyn Fn() -> agentmind_messaging::LiveSession,
) {
    let asked = format!("compact {session}");
    let send = |text: &str| {
        enqueue_command(store, session, text, &Choice::default(), None).unwrap();
        deliver(store, homes, Agent::Kiro).unwrap();
        status(session)
    };
    assert_eq!((send("/compact").as_str(), has(&asked), has("prompt /compact")), ("sent", 1, 0));
    next();
    let said = send("/compact keep the names");
    assert!(said.ends_with("Kiro takes nothing after /compact, so nothing was sent."), "{said}");
    assert_eq!((has(&asked), has("prompt /compact keep the names")), (1, 0));
    go_on(store, session).unwrap();
    fs::write(root().join("compact-fails"), "").unwrap();
    let said = send("/compact");
    fs::remove_file(root().join("compact-fails")).unwrap();
    assert!(said.ends_with("Kiro did not compact the conversation."), "{said}");
    assert_eq!((has(&asked), has("prompt /compact")), (2, 0));
    // The queue goes on as after any failed message.
    go_on(store, session).unwrap();
    enqueue(store, session, "after").unwrap();
    deliver(store, homes, Agent::Kiro).unwrap();
    assert_eq!((status(session).as_str(), has("prompt after")), ("sent", 1));
    next();
}

/// A branch and an edit with Kiro's own copy up to a prompt, as T3 Code's recording `kiro_fork_from_turn` has it.
fn kiro_branches(store: &Store, homes: &Homes, root: &Path, project: &Path, has: &dyn Fn(&str) -> usize) {
    let folder = root.join("home/.kiro/sessions/0a/sess_old");
    let log = folder.join("messages.jsonl");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("session.json"), json!({ "title": "Cart", "workspacePaths": [project] }).to_string())
        .unwrap();
    let row = |second: u8, id: &str, kind: &str, text: &str| {
        let at = format!("2026-01-02T03:04:{second:02}.000Z");
        json!({ "id": id, "timestamp": at, "payload": { "type": kind, "content": text, "operationType": (kind == "assistant").then_some("Say") } })
    };
    let rows = [
        row(1, "p1", "user", "One"),
        row(2, "p1", "assistant", "First."),
        row(3, "p2", "user", "Two"),
        row(4, "p2", "assistant", "Second."),
    ];
    fs::write(&log, rows.map(|row| format!("{row}\n")).concat()).unwrap();
    let mut read = Store::open(&root.join("graph.db")).unwrap();
    Ingester::new().file(&mut read, Agent::Kiro, &log).unwrap();
    let said = |body: &str| -> String {
        let id: String = store
            .conn
            .query_row(
                "SELECT id FROM node WHERE kind = 'message' AND body = ?1 AND id LIKE 'message:sess_old:%'",
                [body],
                |r| r.get(0),
            )
            .unwrap();
        id.rsplit(':').next().unwrap().into()
    };
    let before = fs::read(&log).unwrap();

    fs::write(root.join("kiro-forks"), "").unwrap();
    let why = agentmind_messaging::fork_at(store, homes, "sess_old", &said("Second."), "another way").unwrap_err();
    assert_eq!(why.to_string(), "This Kiro cannot copy a session up to a message.");
    assert_eq!((has("fork sess_old at p2"), has("prompt another way")), (0, 0), "nothing was sent");
    fs::remove_file(root.join("kiro-forks")).unwrap();

    fs::write(root.join("kiro-forks-at"), "").unwrap();
    let why = agentmind_messaging::fork_at(store, homes, "sess_old", &said("Two"), "x").unwrap_err();
    assert_eq!(why.to_string(), "Kiro can go on after an answer, not after a question.");
    let copy = agentmind_messaging::fork_at(store, homes, "sess_old", &said("Second."), "another way").unwrap();
    assert_eq!((copy.as_str(), has("fork sess_old at p2"), has("prompt another way")), ("sess_copy_p2", 1, 1));
    let copy = agentmind_messaging::edit(store, homes, "sess_old", &said("Two"), "Three", &Choice::default()).unwrap();
    assert_eq!((copy.as_str(), has("fork sess_old at p1"), has("prompt Three")), ("sess_copy_p1", 1, 1));
    let forks =
        fs::read_to_string(root.join("kiro-cli")).unwrap().lines().filter(|row| row.starts_with("fork ")).count();
    assert_eq!(forks, 2, "each once");
    let askers = fs::read_to_string(root.join("askers")).unwrap();
    assert!(
        askers.contains("sess_copy_p2 ") && askers.contains("sess_copy_p1 ") && !askers.contains("sess_old"),
        "the words go into the copies"
    );
    assert_eq!(fs::read(&log).unwrap(), before, "the session stays as it is");
    fs::remove_file(root.join("kiro-forks-at")).unwrap();
}

fn from_stranger(store: &Store, session: &str, sender: &Peer, text: &str) {
    let member = "INSERT INTO computer(id) VALUES (?1) ON CONFLICT DO NOTHING";
    store.conn.execute(member, [&sender.id]).unwrap();
    enqueue_from(store, session, sender, text, &Choice::default()).unwrap();
    store.conn.execute("DELETE FROM computer WHERE id = ?1", [&sender.id]).unwrap();
}
