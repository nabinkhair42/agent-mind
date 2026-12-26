//! Runs the real delivery and start code against stand-ins for `claude` and `codex`: copies of this program.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

use agentmind::ingest::Ingester;
use agentmind::live::Did;
use agentmind::models::{Choice, Model};
use agentmind::store::Store;
use agentmind::team::Peer;
use agentmind::turns;
use agentmind_messaging::{
    ASKED, Agent, AgentState, Blocked, FollowUps, Given, Homes, KEPT, add_mod, agent as state_of, can_start,
    claude_next, codex_turn, deliver, enqueue, enqueue_from, enqueue_with, fork, listen, live_sessions, models,
    move_mod, permit, queued, remove_mod, renew_mods, send_now, session_models, session_modes, start, start_from, stop,
    task_modes, tell, unsure,
};
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::time::Duration;
use std::{env, fs};

fn main() {
    let me = env::current_exe().unwrap();
    let args: Vec<String> = env::args().skip(1).collect();
    match me.file_stem().unwrap().to_str().unwrap() {
        "node" => agent(Path::new(&args[0]).file_stem().unwrap().to_str().unwrap(), &args[1..]), // As npm installs codex on Windows.
        name @ ("claude" | "codex" | "shell" | "service") => agent(name, &args),
        _ if args.iter().any(|a| a == "--list") => println!("fake_agents_receive_exactly_what_the_user_wrote: test"),
        _ => fake_agents_receive_exactly_what_the_user_wrote(),
    }
}

fn agent(name: &str, args: &[String]) {
    let root = env::var("FAKE").unwrap();
    let file = |name: &str| Path::new(&root).join(name);
    let got = args.iter().map(|a| format!("{a}|")).collect::<String>();
    let here = env::current_dir().unwrap().canonicalize().unwrap().display().to_string();
    if env::current_exe().unwrap().parent().unwrap().canonicalize().unwrap() != file("bin").canonicalize().unwrap() {
        fs::write(file("planted"), "").unwrap();
    }
    match (name, args[0].as_str()) {
        ("shell", _) => print!("welcome\n{}", file("bin").display()),
        ("service", _) => std::thread::sleep(Duration::from_secs(2)),
        ("claude", "auth") | ("codex", "login") => exit(file("signed-out").exists() as i32),
        ("claude", "plugin") if args[1..] == ["marketplace", "list", "--json"] => {
            print!("{}", fs::read_to_string(file("markets")).unwrap())
        }
        ("claude", "plugin") if args[1] == "list" => print!("{}", fs::read_to_string(file("plugins")).unwrap()),
        ("claude", "plugin") => {
            fs::File::options()
                .append(true)
                .create(true)
                .open(file("changed"))
                .unwrap()
                .write_all(format!("{got}\n").as_bytes())
                .unwrap();
            let now = match args[1].as_str() {
                "uninstall" => "[]",
                "marketplace" => return,
                _ => r#"[{"id":"agentmind@agentmind","enabled":true}]"#,
            };
            fs::write(file("plugins"), now).unwrap();
        }
        ("claude", "--version") => {
            fs::File::options().append(true).create(true).open(file("asked")).unwrap().write_all(b"x").unwrap();
            println!("{} (Claude Code)", fs::read_to_string(file("version")).unwrap());
        }
        ("codex", "app-server") if args.get(1).is_some_and(|arg| arg == "proxy") => shared_server(&file),
        ("claude", "--safe-mode") | ("codex", "app-server") if file("no-models").exists() => exit(1),
        ("claude", "--safe-mode") | ("codex", "app-server") => {
            fs::write(file(&format!("{name}-models")), format!("{here}|{got}")).unwrap();
            // Like the real ones, it says other things first, and ends when nobody can ask any more.
            println!("{{\"type\":\"system\"}}\nnot JSON");
            for line in std::io::stdin().lock().lines().map_while(Result::ok).filter(|_| !file("silent").exists()) {
                let answer = match line {
                    _ if line.contains(r#""subtype":"initialize""#) => {
                        r#"{"type":"control_response","response":{"subtype":"success","response":{"models":[
                        {"value":"default","displayName":"Default"},
                        {"value":"opus","resolvedModel":"claude-opus-5-5","displayName":"Opus","supportedEffortLevels":["low","max"]},
                        {"value":"opusplan","resolvedModel":"claude-opus-5-5","displayName":"Opus Plan Mode"},
                        {"value":"--odd","displayName":"Odd"}]}}}"#
                    }
                    _ if line.contains("model/list") => {
                        r#"{"id":1,"result":{"data":[
                        {"model":"gpt-6-sol","displayName":"GPT-6-Sol","supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"-c"}],"defaultReasoningEffort":"low"},
                        {"model":"secret","displayName":"Hidden","hidden":true}]}}"#
                    }
                    _ => continue,
                };
                println!("{}", answer.replace('\n', ""));
            }
        }
        ("codex", "--version") => println!("codex-cli 0.178.0"),
        ("claude", "agents") => println!(
            r#"[{{"id":"7c5dcf5d","sessionId":"7c5dcf5d-full","cwd":"/w","kind":"background","pid":1,"state":"working","status":"busy"}}]"#
        ),
        ("claude", "--bg") => {
            fs::write(file("claude-start"), format!("{here}|{got}")).unwrap();
            // Like the background service, this keeps the pipe open.
            let service = file("bin").join(format!("service{}", env::consts::EXE_SUFFIX));
            #[expect(clippy::zombie_processes, reason = "it outlives this program")]
            Command::new(service).arg("run").spawn().unwrap();
            println!("Starting background service…\nbackgrounded · 7c5dcf5d · name\n  claude agents");
        }
        ("codex", "queue") => {
            fs::File::options()
                .append(true)
                .create(true)
                .open(file("codex-queue"))
                .unwrap()
                .write_all(got.as_bytes())
                .unwrap();
        }
        ("codex", "exec") => {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text).unwrap();
            if text == "stuck" {
                std::thread::sleep(Duration::from_secs(60));
            }
            fs::write(file("codex-start"), format!("{here}|{got}{text}")).unwrap();
            if file("broken").exists() {
                eprintln!("not a git repository");
                exit(1);
            }
            if args[1] == "resume" && file("opened").exists() {
                eprintln!("Error: thread {} already has an active writer", args[3]);
                exit(1);
            }
            let id = if args[1] == "resume" { &args[3] } else { "new-thread" };
            println!(r#"{{"type":"thread.started","thread_id":"{id}"}}"#);
            std::thread::sleep(Duration::from_secs(1));
            println!(r#"{{"type":"turn.completed"}}"#);
            fs::write(file("finished"), "").unwrap();
        }
        other => panic!("{other:?}"),
    }
}

/// Codex's shared server behind `codex app-server proxy`. It has the session that the file `shared` names, whose turn runs
/// while there is a file `turn`.
fn shared_server(file: &dyn Fn(&str) -> PathBuf) {
    let (mut stdin, mut stdout) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut line = String::new();
    while line != "\r\n" {
        line.clear();
        stdin.read_line(&mut line).unwrap();
    }
    stdout.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n").unwrap();
    let mut say = |message: Value| {
        let text = message.to_string();
        stdout.write_all(&[&[0x81, 126], &(text.len() as u16).to_be_bytes()[..], text.as_bytes()].concat()).unwrap();
        stdout.flush().unwrap();
    };
    let shared = fs::read_to_string(file("shared")).unwrap();
    let mut head = [0; 2];
    while stdin.read_exact(&mut head).is_ok() {
        let mut more = vec![0; if head[1] & 0x7f == 126 { 2 } else { 0 }];
        stdin.read_exact(&mut more).unwrap();
        let length = more.iter().fold(0, |all, byte| all << 8 | *byte as usize).max(if more.is_empty() {
            (head[1] & 0x7f) as usize
        } else {
            0
        });
        let mut frame = vec![0; 4 + length];
        stdin.read_exact(&mut frame).unwrap();
        let text: Vec<u8> = frame[4..].iter().enumerate().map(|(i, byte)| byte ^ frame[i % 4]).collect();
        let got: Value = serde_json::from_slice(&text).unwrap();
        if got["method"].is_null() {
            fs::write(file("decision"), got["result"]["decision"].as_str().unwrap()).unwrap();
            say(
                json!({ "method": "serverRequest/resolved", "params": { "threadId": shared, "requestId": got["id"] } }),
            );
            continue;
        }
        let params = &got["params"];
        let turn = json!({ "id": "turn-1", "status": if file("turn").exists() { "inProgress" } else { "completed" }, "startedAt": 7, "items": [] });
        let answer = match got["method"].as_str().unwrap() {
            "initialized" => continue,
            "initialize" => json!({}),
            "thread/read" if params["threadId"] == "odd" => json!({ "thread": {} }),
            "thread/read" => {
                json!({ "thread": { "status": { "type": if params["threadId"] == shared.as_str() { "idle" } else { "notLoaded" } } } })
            }
            "thread/loaded/list" => json!({ "data": [shared] }),
            "thread/turns/list" if file("no-turns").exists() => {
                say(json!({ "id": got["id"], "error": { "code": -32601, "message": "made up" } }));
                continue;
            }
            "thread/turns/list" => json!({ "data": [turn] }),
            "thread/resume" => json!({ "initialTurnsPage": { "data": [turn] } }),
            "thread/settings/update" if params["model"] == "refused" => {
                say(json!({ "id": got["id"], "error": { "code": -32600, "message": "made up" } }));
                continue;
            }
            "thread/settings/update" => {
                fs::write(file("settings"), params.to_string()).unwrap();
                json!({})
            }
            "turn/steer" => {
                assert_eq!(params["expectedTurnId"], "turn-1");
                fs::write(file("steered"), params["input"][0]["text"].as_str().unwrap()).unwrap();
                json!({ "turnId": "turn-1" })
            }
            "turn/interrupt" if params["turnId"] != "turn-1" || !file("turn").exists() => {
                say(json!({ "id": got["id"], "error": { "code": -32600, "message": "made up" } }));
                continue;
            }
            "turn/interrupt" => {
                assert_eq!(params["threadId"], shared.as_str());
                fs::remove_file(file("turn")).unwrap();
                json!({})
            }
            "thread/unsubscribe" => {
                fs::write(file("left"), "").unwrap();
                json!({ "status": "unsubscribed" })
            }
            other => panic!("{other}"),
        };
        // A question of the server's own can have the same number as the one it answers.
        say(
            json!({ "id": got["id"], "method": "item/fileChange/requestApproval", "params": { "threadId": "another" } }),
        );
        say(json!({ "id": got["id"], "result": answer }));
        if got["method"] == "thread/resume" {
            let asked = json!({ "threadId": shared, "itemId": "c1", "command": "make", "availableDecisions": ["accept", "cancel"] });
            say(json!({ "id": 0, "method": "item/commandExecution/requestApproval", "params": asked }));
        }
    }
}

// One test in a program of its own, because it changes this process's environment.
fn fake_agents_receive_exactly_what_the_user_wrote() {
    let root = env::temp_dir().join(format!("agentmind-fake-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (bin, project, codex_home) = (root.join("bin"), root.join("project"), root.join("codex"));
    for dir in [&bin, &project, &codex_home.join("thread-writer-locks"), &codex_home.join("sessions/2026/01/02")] {
        fs::create_dir_all(dir).unwrap();
    }
    let install = |folder: &Path, name: &str| {
        fs::copy(env::current_exe().unwrap(), folder.join(format!("{name}{}", env::consts::EXE_SUFFIX))).unwrap();
    };
    for name in ["shell", "service", "claude"] {
        install(&bin, name);
    }
    if cfg!(windows) {
        let script = bin.join("node_modules/@openai/codex/bin/codex.js");
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(script, "").unwrap();
        fs::write(bin.join("codex.cmd"), r#"@"%_prog%"  "%dp0%\node_modules\@openai\codex\bin\codex.js" %*"#).unwrap();
        install(&bin, "node");
        install(&project, "node"); // cmd.exe would run this one.
    } else {
        install(&bin, "codex");
    }
    // SAFETY: this is the only test in this program and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        env::set_var("FAKE", &root);
        // The stand-in shell stands for the user's, so a missing program can never lead to a real agent.
        env::set_var("SHELL", bin.join("shell"));
        // Without the agents, like an app opened from the Dock. Windows apps get the user's own PATH.
        env::set_var("PATH", if cfg!(windows) { &bin } else { &project });
    }
    let read = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    let (cwd, text) = (project.to_str().unwrap(), "--resume \"$(id)\" %PATH% ^& \\\"\nsecond line");
    let here = project.canonicalize().unwrap().display().to_string();
    let long = "long \" ".repeat(1500);

    fs::write(root.join("plugins"), r#"[{"id":"agentmind@agentmind","enabled":true}]"#).unwrap();
    fs::write(root.join("version"), "2.1.352").unwrap();
    let found = |version: &str, follow_ups| AgentState::Found { version: version.into(), follow_ups };
    assert_eq!(state_of(Agent::Codex, false), found("0.178.0", FollowUps::Ready));
    assert_eq!(state_of(Agent::Claude, false), found("2.1.352", FollowUps::Ready));
    assert_eq!(state_of(Agent::Claude, true), found("2.1.352", FollowUps::RestartNeeded));
    assert_eq!(read("asked"), "x", "asking again at once starts no program");

    // The folder can have spaces, and is one argument all the same.
    let place = Some((Path::new("/my apps/claude-mod"), Path::new("/my apps/agentmind")));
    add_mod(place).unwrap();
    assert!(!root.join("changed").exists(), "it is there already");
    remove_mod().unwrap();
    assert_eq!(
        state_of(Agent::Claude, false),
        found("2.1.352", FollowUps::ModMissing),
        "what was known before is forgotten"
    );
    assert!(add_mod(None).unwrap_err().to_string().contains("cannot find its add-on"));
    add_mod(place).unwrap();
    assert_eq!(state_of(Agent::Claude, false), found("2.1.352", FollowUps::Ready));
    fs::write(root.join("plugins"), r#"[{"id":"agentmind@agentmind","enabled":false}]"#).unwrap();
    add_mod(None).unwrap();
    let changes = "plugin|uninstall|agentmind@agentmind|\nplugin|marketplace|remove|agentmind|\n\
        plugin|install|agentmind|--marketplace|/my apps/claude-mod|--config|program=/my apps/agentmind|\nplugin|enable|agentmind@agentmind|\n";
    assert_eq!(read("changed"), changes);

    // An AgentMind that is installed takes over from one that was only unpacked, or an older one, and from nobody else.
    let (app, unpacked) = (root.join("app"), root.join("unpacked"));
    fs::create_dir_all(&app).unwrap();
    fs::create_dir_all(&unpacked).unwrap();
    let program = app.join("agentmind");
    let now = env!("CARGO_PKG_VERSION");
    let moved = |enabled: bool, version: &str, market: Value| {
        fs::write(
            root.join("plugins"),
            json!([{"id": "agentmind@agentmind", "enabled": enabled, "version": version}]).to_string(),
        )
        .unwrap();
        fs::write(root.join("markets"), json!([market]).to_string()).unwrap();
        fs::write(root.join("changed"), "").unwrap();
        move_mod(&root, &app, &program).unwrap();
        read("changed").lines().count() == 3
    };
    let from = |folder: &Path| json!({"name": "agentmind", "source": "directory", "path": folder});
    assert!(!moved(true, now, from(&app)), "it is this one");
    assert!(moved(true, "0.1.0", from(&app)), "an older one");
    assert!(moved(true, now, from(&unpacked)), "another folder");
    assert!(read("changed").ends_with(&format!(
        "|--marketplace|{}|--config|program={}|\n",
        app.display(),
        program.display()
    )));
    assert!(moved(true, now, from(&root.join("deleted"))), "a folder that is gone");
    assert!(!moved(false, now, from(&unpacked)), "the person switched it off");
    assert!(
        !moved(true, now, json!({"name": "agentmind", "source": "github", "repo": "someone/agentmind"})),
        "not from a folder"
    );

    // AgentMind ended in the middle of such a move, so the next one adds it again, and only then.
    let left = root.join("claude-mod-moves");
    assert!(!left.exists());
    let gone = || {
        fs::write(root.join("plugins"), "[]").unwrap();
        fs::write(root.join("changed"), "").unwrap();
        move_mod(&root, &app, &program).unwrap();
        read("changed").lines().count()
    };
    assert_eq!(gone(), 0, "the person has no add-on");
    fs::write(&left, "").unwrap();
    assert_eq!((gone(), left.exists()), (1, false));

    let mut store = Store::open(&root.join("graph.db")).unwrap();
    store.update_team(&["sam".into()], &[]).unwrap();
    let homes = Homes {
        data: root.clone(),
        codex: codex_home.clone(),
        opencode: root.join("opencode"),
        vscode: root.join("vscode"),
    };
    let none = Choice::default();
    let error = |agent, cwd: &str| start(&store, &homes, agent, cwd, text, &none).unwrap_err().to_string();
    assert!(error(Agent::Claude, cwd).contains("No agent has worked"));
    assert!(error(Agent::Claude, "/no/such/folder").contains("does not exist"));
    store
        .conn
        .execute(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('t', 0, 's', ?1, '', 0)",
            [cwd],
        )
        .unwrap();

    // Meanwhile, one that says nothing for 30 seconds.
    let (graph, folder, data) = (root.join("graph.db"), cwd.to_string(), root.clone());
    let stuck = std::thread::spawn(move || {
        start(
            &Store::open(&graph).unwrap(),
            &Homes { data: data.clone(), ..Homes::default() },
            Agent::Codex,
            &folder,
            "stuck",
            &Choice::default(),
        )
        .unwrap_err()
        .to_string()
    });

    // The mod comes along each time. The rest is what the person chose.
    let with_mod = || {
        let (all, plugin) = (read("claude-start"), root.join("claude-mod"));
        let (before, after) = all.split_once(&format!("--plugin-dir|{}|--settings|", plugin.display())).unwrap();
        let (settings, after) = after.split_once('|').unwrap();
        assert!(
            settings.contains("agentmind@inline")
                && plugin.join("hooks/register.js").is_file()
                && plugin.join("skills/sessions/SKILL.md").is_file()
        );
        format!("{before}{after}")
    };
    assert_eq!(start(&store, &homes, Agent::Claude, cwd, text, &none).unwrap(), "7c5dcf5d-full");
    assert_eq!(with_mod(), format!("{here}|--bg|--|{text}|"));
    assert_eq!(start(&store, &homes, Agent::Codex, cwd, text, &none).unwrap(), "new-thread");
    assert_eq!(read("codex-start"), format!("{here}|exec|--json|-|{text}"));

    // OpenCode and VS Code are not running: their folders are empty.
    let go_on = |agent, id: &str| fork(&store, &homes, agent, id, text).map_err(|e| e.to_string());
    let transcript = root.join("old-1.jsonl");
    store
        .conn
        .execute(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, 'old-1', ?2, '', 0)",
            [transcript.to_str().unwrap(), cwd],
        )
        .unwrap();
    assert!(go_on(Agent::Claude, "old-1").unwrap_err().contains("no longer has"));
    fs::write(&transcript, "").unwrap();
    assert_eq!(go_on(Agent::Claude, "old-1").unwrap(), "7c5dcf5d-full");
    assert_eq!(with_mod(), format!("{here}|--bg|--resume|old-1|--fork-session|--|{text}|"));
    assert_eq!(go_on(Agent::Codex, "old-1").unwrap(), "new-thread");
    assert_eq!(read("codex-start"), format!("{here}|exec|--json|fork|old-1|-|{text}"));
    assert!(go_on(Agent::Copilot, "old-1").unwrap_err().contains("Open this session in VS Code"));
    std::thread::sleep(Duration::from_secs(2));
    assert!(root.join("finished").exists(), "the task keeps running after start returns");

    let chosen = Choice::new(Some("opus[1m]"), Some("high"));
    start(&store, &homes, Agent::Claude, cwd, text, &chosen).unwrap();
    assert_eq!(with_mod(), format!("{here}|--bg|--model=opus[1m]|--effort=high|--|{text}|"));
    start(&store, &homes, Agent::Codex, cwd, text, &chosen).unwrap();
    assert_eq!(
        read("codex-start"),
        format!("{here}|exec|--json|--model=opus[1m]|-c|model_reasoning_effort=\"high\"|-|{text}")
    );
    let mode = |mode: &str| Choice { mode: Some(mode.into()), ..Choice::default() };
    let as_set = |sandbox: &str, reviewer: &str| {
        let asks = if sandbox == "danger-full-access" { "never" } else { "on-request" };
        format!("-c|sandbox_mode=\"{sandbox}\"|-c|approval_policy=\"{asks}\"|-c|approvals_reviewer=\"{reviewer}\"|")
    };
    start(&store, &homes, Agent::Claude, cwd, text, &Choice { mode: Some("plan".into()), ..chosen.clone() }).unwrap();
    assert_eq!(with_mod(), format!("{here}|--bg|--permission-mode|plan|--model=opus[1m]|--effort=high|--|{text}|"));
    for (id, sandbox, reviewer) in [
        ("read-only", "read-only", "user"),
        ("workspace", "workspace-write", "user"),
        ("approve-for-me", "workspace-write", "auto_review"),
        ("full-access", "danger-full-access", "user"),
    ] {
        start(&store, &homes, Agent::Codex, cwd, text, &mode(id)).unwrap();
        assert_eq!(read("codex-start"), format!("{here}|exec|--json|{}-|{text}", as_set(sandbox, reviewer)));
    }
    for (agent, never) in [
        (Agent::Claude, "dontAsk"),
        (Agent::Claude, "read-only"),
        (Agent::Codex, "bypassPermissions"),
        (Agent::Codex, "danger-full-access"),
    ] {
        assert!(
            start(&store, &homes, agent, cwd, "odd", &mode(never)).unwrap_err().to_string().contains("does not offer"),
            "{never}"
        );
    }
    let sam = Peer { id: "sam".into(), name: "Sam".into(), synced_at: String::new() };
    let theirs =
        start_from(&store, &homes, Agent::Codex, cwd, &sam, "odd", &mode("read-only")).unwrap_err().to_string();
    assert!(theirs.contains("Only the person at that computer"), "{theirs}");
    assert!(!read("claude-start").contains("odd"));
    for odd in ["--yolo", "a b", "high\"\nsandbox_mode=\"danger-full-access"] {
        let odd = Choice { effort: Some(odd.into()), ..Choice::default() };
        assert_eq!(
            start(&store, &homes, Agent::Codex, cwd, "odd", &odd).unwrap_err().to_string(),
            "That is not the name of an effort."
        );
    }
    assert!(!read("codex-start").ends_with("odd"), "nothing started");

    fs::write(root.join("silent"), "").unwrap();
    assert!(models(&homes, Agent::Codex).unwrap_err().to_string().contains("did not answer in time"));
    fs::remove_file(root.join("silent")).unwrap();
    fs::write(root.join("no-models"), "").unwrap();
    assert!(models(&homes, Agent::Claude).unwrap_err().to_string().contains("did not answer. Update it"));
    fs::remove_file(root.join("no-models")).unwrap();
    let model = |id: &str, name: &str, efforts: &[&str], effort: Option<&str>| Model {
        id: id.into(),
        name: name.into(),
        efforts: efforts.iter().map(|effort| effort.to_string()).collect(),
        effort: effort.map(String::from),
    };
    let claude =
        [model("opus", "Claude Opus 5.5", &["low", "max"], None), model("opusplan", "Opus Plan Mode", &[], None)];
    assert_eq!(models(&homes, Agent::Claude).unwrap(), claude);
    assert_eq!(models(&homes, Agent::Codex).unwrap(), [model("gpt-6-sol", "GPT 6 Sol", &["low"], Some("low"))]);
    assert!(
        !read("claude-models").starts_with(&here) && read("claude-models").contains("|--safe-mode|-p|"),
        "not in the project"
    );
    fs::write(root.join("no-models"), "").unwrap();
    assert_eq!(models(&homes, Agent::Claude).unwrap(), claude, "asking again starts no program");
    assert!(models(&homes, Agent::OpenCode).unwrap().is_empty());

    let id = "00000000-0000-7000-8000-000000000001";
    let row = r#"{"type":"session_meta","payload":{"cwd":"/w","source":"cli"}}"#;
    fs::write(
        codex_home.join(format!("sessions/2026/01/02/rollout-2026-01-02T03-04-05-{id}.jsonl")),
        format!("{row}\n"),
    )
    .unwrap();
    let lock = fs::File::create(codex_home.join(format!("thread-writer-locks/{id}.lock"))).unwrap();
    lock.lock().unwrap();
    enqueue(&store, id, text).unwrap();
    enqueue(&store, id, &long).unwrap();
    enqueue(&store, "7c5dcf5d-full", "for the plugin to collect").unwrap();
    // OpenCode and VS Code are not running: their folders are empty.
    let blocked = || {
        ASKED
            .iter()
            .flat_map(|agent| live_sessions(&store, &homes, *agent).unwrap())
            .map(|s| s.blocked)
            .collect::<Vec<_>>()
    };
    let deliver = || ASKED.map(|agent| deliver(&store, &homes, agent).unwrap()).iter().sum::<usize>();
    fs::write(root.join("version"), "2.1.332").unwrap();
    assert_eq!(blocked(), [Some(Blocked::UpdateClaude), None]);
    fs::write(root.join("claude/7c5dcf5d-full.alive"), "").unwrap();
    assert_eq!(blocked(), [None, None]);
    let joins = || live_sessions(&store, &homes, Agent::Claude).unwrap()[0].joins;
    assert!(!joins(), "an older mod waits for the end of the turn");
    fs::write(root.join("claude/7c5dcf5d-full.alive"), "joins").unwrap();
    assert!(joins());
    // It names no turns yet, so it is loaded again once, before anything else goes to the session.
    renew_mods(&root).unwrap();
    assert!(claude_next(&store, "7c5dcf5d-full", true).unwrap().is_none());
    assert!(claude_next(&store, "7c5dcf5d-full", false).unwrap().unwrap().contains("reload-plugins"));
    assert_eq!(queued(&store, "7c5dcf5d-full").unwrap()[0].status, "waiting");
    fs::write(root.join("claude/7c5dcf5d-full.alive"), "joins 2").unwrap();
    renew_mods(&root).unwrap();
    assert!(joins() && !root.join("claude/7c5dcf5d-full.renew").exists());
    let given = || queued(&store, id).unwrap().iter().map(|q| (q.status.clone(), q.given)).collect::<Vec<_>>();
    let (taken, waits) = (("waiting".to_string(), Some(Given::NotStarted)), ("waiting".to_string(), None));
    assert_eq!([deliver(), deliver()], [1, 0]);
    assert_eq!(
        (read("codex-queue"), given()),
        (format!("queue|--thread|{id}|--message={text}|"), vec![taken.clone(), waits])
    );
    // Codex wrote it down and answered it, and the reader saw that.
    let wrote_down = |session: &str, text: &str| {
        let at: String = store.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ')", [], |r| r.get(0)).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO node(id, kind, label, body, at) VALUES ('message:' || ?1, 'message', 'user', ?2, ?3)",
                [session, text, &at],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO edge(src, rel, dst, at) VALUES ('message:' || ?1, 'said_in', 'session:' || ?1, ?2)",
                [session, &at],
            )
            .unwrap();
    };
    wrote_down(id, text);
    assert_eq!(deliver(), 1);
    assert_eq!(
        read("codex-queue"),
        format!("queue|--thread|{id}|--message={text}|queue|--thread|{id}|--message={long}|")
    );
    assert_eq!(given(), [("sent".into(), None), taken]);
    assert_eq!(queued(&store, "7c5dcf5d-full").unwrap()[0].status, "waiting");

    // Copilot has no program here, so its tasks start in VS Code once that ran.
    assert!(!can_start(&homes, Agent::Copilot) && !can_start(&homes, Agent::OpenCode));
    fs::create_dir_all(homes.vscode.join("agent-host")).unwrap();
    assert!(
        can_start(&homes, Agent::Copilot)
            && task_modes(&homes, Agent::Copilot).unwrap().iter().any(|mode| mode.id == "autopilot")
    );
    fs::remove_dir_all(homes.vscode.join("agent-host")).unwrap();

    // Codex's shared server tells what a session does, for as long as somebody wants to know. The other sessions are not in it.
    let socket = codex_home.join("app-server-control/app-server-control.sock");
    fs::create_dir_all(socket.parent().unwrap()).unwrap();
    for (file, text) in [(socket.clone(), ""), (root.join("shared"), id), (root.join("turn"), "")] {
        fs::write(file, text).unwrap();
    }
    let listened = |session: &str| {
        let mut heard = Vec::new();
        let on = listen(&homes, Agent::Codex, session, &mut |did| {
            heard.extend(did.map(|(did, _)| did));
            !matches!(heard.last(), Some(Did::Wants(_)))
        });
        (on.unwrap(), heard)
    };
    let (on, mut heard) = listened(id);
    let Some(Did::Wants(asked)) = heard.pop() else { panic!("{heard:?}") };
    assert_eq!((on, heard), (true, vec![Did::Rested, Did::Began, Did::Turn("turn-1".into())]));
    assert_eq!((asked.id.as_str(), asked.open, asked.text.as_str()), ("ask/0/c1", true, "make"));
    assert!(root.join("left").exists(), "it left, so Codex can close the session");
    assert_eq!(
        (listened("another"), listened("odd")),
        ((false, vec![]), (false, vec![])),
        "to resume it would open it there"
    );

    // It takes words into the turn that runs. When that is over by then, they go the normal way.
    let now = |text: &str| {
        let row = enqueue(&store, id, text).unwrap();
        send_now(&store, id, row).unwrap();
        deliver()
    };
    store
        .conn
        .execute("INSERT INTO turn(session, started, ended) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ'), '')", [id])
        .unwrap();
    let before = read("codex-queue");
    assert_eq!(
        (now("only the first one"), read("steered"), read("codex-queue")),
        (1, "only the first one".into(), before)
    );
    fs::remove_file(root.join("turn")).unwrap();
    assert_eq!((now("too late"), read("steered")), (1, "only the first one".into()));
    assert!(read("codex-queue").ends_with(&format!("queue|--thread|{id}|--message=too late|")));
    fs::write(root.join("turn"), "").unwrap();
    fs::write(root.join("no-turns"), "").unwrap();
    assert_eq!((now("not this way"), read("steered")), (1, "only the first one".into()));
    assert!(read("codex-queue").ends_with(&format!("queue|--thread|{id}|--message=not this way|")));
    // A stop ends the turn that was meant, and no other.
    fs::remove_file(root.join("no-turns")).unwrap();
    let source =
        "INSERT OR IGNORE INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)";
    store.conn.execute(source, [&format!("rollout-2026-01-02T03-04-05-{id}.jsonl"), id]).unwrap();
    permit(&store, &homes, id, &asked.id, false).unwrap();
    assert_eq!(read("decision"), "decline");
    assert!(
        permit(&store, &homes, id, "ask/9/c1", true).is_err() && read("decision") == "decline",
        "it does not ask this"
    );
    let stops = |turn: &str| {
        stop(&store, &homes, id, turn).unwrap();
        (root.join("turn").exists(), turns::stopped(&store.conn, id).unwrap())
    };
    assert_eq!([stops("turn-0"), stops("turn-1"), stops("turn-1")], [(true, false), (false, true), (false, true)]);
    store.conn.execute("UPDATE turn SET paused = NULL, why = NULL WHERE session = ?1", [id]).unwrap();
    fs::write(root.join("turn"), "").unwrap();
    // Another model is chosen before the words go, and without a yes they stay.
    let offered = || session_models(&store, &homes, id).map_err(|e| e.to_string());
    assert_eq!(offered().unwrap()[0].id, "gpt-6-sol");
    let with = |model: &str, text: &str| {
        store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE status = 'given'", []).unwrap();
        store.conn.execute("UPDATE turn SET ended = strftime('%Y-%m-%dT%H:%M:%fZ') WHERE session = ?1", [id]).unwrap();
        enqueue_with(&store, id, text, &Choice::new(Some(model), Some("low"))).unwrap();
        (deliver(), queued(&store, id).unwrap().pop().unwrap().status)
    };
    let before = read("codex-queue");
    let refused = with("refused", "never");
    assert!(refused.0 == 0 && refused.1.contains("Codex refused thread/settings/update: made up"), "{refused:?}");
    assert_eq!(read("codex-queue"), before);
    assert_eq!(with("gpt-6-sol", "think").0, 1);
    assert_eq!(
        serde_json::from_str::<Value>(&read("settings")).unwrap(),
        json!({ "threadId": id, "model": "gpt-6-sol", "effort": "low" })
    );
    assert_eq!(read("codex-queue"), format!("{before}queue|--thread|{id}|--message=think|"));
    store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE status = 'given'", []).unwrap();
    enqueue_with(&store, id, "carefully", &mode("approve-for-me")).unwrap();
    assert_eq!(deliver(), 1);
    let set = json!({ "threadId": id, "permissions": ":workspace", "approvalPolicy": "on-request", "approvalsReviewer": "auto_review" });
    assert_eq!(serde_json::from_str::<Value>(&read("settings")).unwrap(), set, "what is not named stays");
    fs::remove_file(&socket).unwrap();
    assert_eq!(listened(id), (false, vec![]));
    assert!(offered().unwrap_err().contains("Change them there"), "another program has it open");
    assert!(with("gpt-6-sol", "never").1.contains("Change them there"));

    // A finished session goes on by itself, also when it was stopped before the follow-up was written.
    let finished = "00000000-0000-7000-8000-000000000002";
    let source = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)";
    store.conn.execute(source, [&format!("rollout-2026-01-02T03-04-05-{finished}.jsonl"), finished, cwd]).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO turn(session, paused, why) VALUES (?1, '2026-01-02T03:04:05.000Z', 'stopped')",
            [finished],
        )
        .unwrap();
    fs::remove_file(root.join("finished")).unwrap();
    enqueue(&store, finished, text).unwrap();
    assert_eq!(deliver(), 1);
    assert_eq!(read("codex-start"), format!("{here}|exec|resume|--skip-git-repo-check|{finished}|--json|-|{text}"));
    assert!(turns::paused(&store.conn).unwrap()[finished].over);
    // The next one waits until the program has ended, also when the first one is in the transcript.
    wrote_down(finished, text);
    enqueue(&store, finished, "the next").unwrap();
    assert_eq!(deliver(), 0);
    std::thread::sleep(Duration::from_secs(2));
    assert!(root.join("finished").exists(), "it runs to its end");
    // Somebody opened it at this moment, so Codex's own queue takes it.
    fs::write(root.join("opened"), "").unwrap();
    assert_eq!(deliver(), 1);
    assert!(read("codex-queue").ends_with(&format!("queue|--thread|{finished}|--message=the next|")));
    fs::remove_file(root.join("opened")).unwrap();

    let other = "00000000-0000-7000-8000-00000000000a";
    store.conn.execute(source, [&format!("rollout-2026-01-02T03-04-05-{other}.jsonl"), other, cwd]).unwrap();
    enqueue_with(&store, other, text, &Choice::new(Some("gpt-6-sol"), Some("low"))).unwrap();
    assert_eq!(deliver(), 1);
    assert_eq!(
        read("codex-start"),
        format!(
            "{here}|exec|resume|--skip-git-repo-check|{other}|--json|--model=gpt-6-sol|-c|model_reasoning_effort=\"low\"|-|{text}"
        )
    );

    // With a mode every part of it is said again, because what is left out would stay. The transcript shows which it is in.
    let moded = "00000000-0000-7000-8000-00000000000b";
    let file = codex_home.join(format!("sessions/2026/01/02/rollout-2026-01-02T03-04-05-{moded}.jsonl"));
    let turn = |payload: Value| json!({ "type": "turn_context", "payload": payload });
    let now = |last: Value| {
        fs::write(&file, format!("{}\n{}\n", turn(json!({ "sandbox_policy": { "type": "read-only" } })), turn(last)))
            .unwrap();
        session_modes(&store, &homes, moded).map(|modes| (modes.now.map(|mode| mode.name), modes.all.len())).unwrap()
    };
    store.conn.execute(source, [file.to_str().unwrap(), moded, cwd]).unwrap();
    let write = json!({ "type": "workspace-write" });
    assert_eq!(
        now(json!({ "sandbox_policy": write, "approvals_reviewer": "auto_review" })),
        (Some("Approve for me".into()), 4)
    );
    assert_eq!(now(json!({ "sandbox_policy": { "type": "danger-full-access" } })).0.as_deref(), Some("Full access"));
    assert_eq!(
        now(json!({ "sandbox_policy": write, "active_permission_profile": { "id": "mine" } })).0,
        None,
        "the person's own rights are none of ours"
    );
    assert_eq!(
        now(json!({ "sandbox_policy": write, "active_permission_profile": { "id": ":workspace" } })).0.as_deref(),
        Some("Workspace")
    );
    enqueue_with(&store, moded, text, &mode("read-only")).unwrap();
    assert_eq!(deliver(), 1);
    assert_eq!(
        read("codex-start"),
        format!("{here}|exec|resume|--skip-git-repo-check|{moded}|--json|{}-|{text}", as_set("read-only", "user"))
    );

    // Without checks after a yes of the person, and then only with their words. A copy of it asks again.
    let row = |at: &str, kind: &str| {
        let meta = json!({ "type": "session_meta", "payload": { "cwd": cwd, "source": "cli" } });
        format!(
            "{meta}\n{}",
            json!({ "type": "turn_context", "timestamp": at, "payload": { "sandbox_policy": { "type": kind } } })
        )
    };
    store.conn.execute("INSERT OR IGNORE INTO node(id, kind, label, body, at) VALUES ('session:' || ?1, 'session', 'Cart', '', '2026-01-02T03:04:05Z')", [moded]).unwrap();
    let rests = || {
        while codex_turn(moded).is_some() {
            std::thread::sleep(Duration::from_millis(50))
        }
    };
    enqueue_with(&store, moded, text, &mode("full-access")).unwrap();
    fs::write(&file, format!("{}\n", row("2026-01-02T03:04:05.000Z", "workspace-write"))).unwrap();
    store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE status = 'given'", []).unwrap();
    rests();
    assert_eq!(deliver(), 1);
    assert_eq!(
        read("codex-start"),
        format!(
            "{here}|exec|resume|--skip-git-repo-check|{moded}|--json|{}-|{text}",
            as_set("danger-full-access", "user")
        )
    );
    for shows in ["workspace-write", "danger-full-access"] {
        for teller in [true, false] {
            store.conn.execute("UPDATE follow_up SET status = 'sent' WHERE status = 'given'", []).unwrap();
            rests();
            fs::write(&file, format!("{}\n", row("2026-01-02T03:04:05.000Z", shows))).unwrap();
            if teller {
                tell(&store, &Homes::default(), None, "/made/up", moded, "from an agent").map(drop).unwrap()
            } else {
                enqueue_from(&store, moded, &sam, "from Sam", &Choice::default()).map(drop).unwrap()
            }
            assert_eq!(deliver(), 0, "{shows} {teller}");
            let status = queued(&store, moded).unwrap().pop().unwrap().status;
            assert!(
                status == format!("failed: {KEPT}") || status.contains("Only the person at that computer"),
                "{status}"
            );
        }
    }
    go_on(Agent::Codex, moded).unwrap();
    assert!(
        read("codex-start").contains(&format!("{}fork|{moded}|", as_set("workspace-write", "user"))),
        "{}",
        read("codex-start")
    );
    // Codex shows a later turn in another mode, so it was changed there.
    fs::write(&file, format!("{}\n", row("2099-01-02T03:04:05.000Z", "workspace-write"))).unwrap();
    rests();
    tell(&store, &homes, None, "/made/up", moded, "from an agent").unwrap();
    assert_eq!(deliver(), 1);

    // A teammate starts one only where it is known that it has no full access. What the person wrote behind it goes on.
    let refused = "failed: Only the person at that computer can go on with this session.";
    for (n, rights) in [(4, Some("full")), (5, Some("")), (6, None), (7, Some("write"))] {
        let id = format!("00000000-0000-7000-8000-00000000000{n}");
        store.conn.execute(source, [&format!("rollout-2026-01-02T03-04-05-{id}.jsonl"), &id, cwd]).unwrap();
        if let Some(rights) = rights {
            store.conn.execute("INSERT INTO turn(session, rights) VALUES (?1, ?2)", [&id, rights]).unwrap();
        }
        enqueue_from(&store, &id, &sam, "from Sam", &Choice::default()).unwrap();
        enqueue(&store, &id, "from here").unwrap();
        assert_eq!(deliver(), 1);
        let first = queued(&store, &id).unwrap().remove(0);
        assert_eq!(
            (first.status == refused, read("codex-start").ends_with("from Sam")),
            (rights != Some("write"), rights == Some("write")),
            "{rights:?}"
        );
        assert!(read("codex-start").contains(&id) && !turns::paused(&store.conn).unwrap().contains_key(&id));
    }

    // What a finished one wrote down since the last reading counts: a stop, and the rights of its last turn.
    let rights = |kind: &str| json!({ "type": "turn_context", "payload": { "sandbox_policy": { "type": kind } } });
    let stopped = json!({ "type": "event_msg", "timestamp": "2099-01-01T00:00:00.000Z", "payload": { "type": "turn_aborted", "reason": "interrupted" } });
    let (write, full) = (rights("workspace-write"), rights("danger-full-access"));
    for (n, before, since, status) in
        [(8, &write, stopped, "waiting"), (9, &write, full.clone(), refused), (3, &full, write.clone(), "started")]
    {
        let id = format!("00000000-0000-7000-8000-00000000000{n}");
        let file = codex_home.join(format!("sessions/2026/01/02/rollout-2026-01-02T03-04-05-{id}.jsonl"));
        let meta = json!({ "type": "session_meta", "payload": { "cwd": cwd, "source": "cli" } });
        fs::write(&file, format!("{meta}\n{before}\n")).unwrap();
        Ingester::new().file(&mut Store::open(&root.join("graph.db")).unwrap(), Agent::Codex, &file).unwrap();
        fs::write(&file, format!("{meta}\n{before}\n{since}\n")).unwrap();
        enqueue_from(&store, &id, &sam, "from Sam", &Choice::default()).unwrap();
        let goes = status == "started";
        assert_eq!((deliver(), read("codex-start").contains(&id)), (goes as usize, goes), "{since}");
        let now = queued(&store, &id).unwrap().remove(0);
        assert!(if goes { now.given.is_some() } else { now.status == status && now.given.is_none() }, "{now:?}");
    }

    fs::write(root.join("broken"), "").unwrap();
    assert!(error(Agent::Codex, cwd).contains("not a git repository"));
    fs::write(root.join("signed-out"), "").unwrap();
    assert!(error(Agent::Claude, cwd).contains("not signed in"));
    assert!(error(Agent::Codex, cwd).contains("not signed in"));
    fs::remove_file(bin.join(format!("claude{}", env::consts::EXE_SUFFIX))).unwrap();
    assert!(error(Agent::Claude, cwd).contains("was not found"));
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(state_of(Agent::Claude, false), AgentState::NotFound);
    assert!(!root.join("planted").exists(), "a program in the project ran");
    let late = stuck.join().unwrap();
    assert!(unsure(&late), "a program behind the one that was stopped can still do the work: {late}");
    drop((store, lock)); // Windows does not delete an open file.
    fs::remove_dir_all(&root).unwrap();
}
