//! Goes on with finished Claude Code sessions, against a stand-in for `claude`: a copy of this program.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

use agentmind::ingest::Ingester;
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind::team::Peer;
use agentmind_messaging::{
    Agent, Blocked, Homes, KEPT, claude_done, claude_next, deliver, enqueue, enqueue_command, enqueue_from,
    enqueue_with, live_sessions, queued, session_models, session_modes, tell,
};
use serde_json::json;
use std::io::Write;
use std::path::Path;
use std::process::exit;
use std::{env, fs};

const IDS: [&str; 5] = [
    "11111111-0000-4000-8000-000000000001",
    "22222222-0000-4000-8000-000000000002",
    "33333333-0000-4000-8000-000000000003",
    "44444444-0000-4000-8000-000000000004",
    "55555555-0000-4000-8000-000000000005",
];

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match env::current_exe().unwrap().file_stem().unwrap().to_str().unwrap() {
        "claude" => claude(&args),
        _ if args.iter().any(|a| a == "--list") => println!("a_finished_session_goes_on_once_as_itself: test"),
        _ => a_finished_session_goes_on_once_as_itself(),
    }
}

fn row(mode: &str, text: &str) -> String {
    let now = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ')";
    let at: String = rusqlite::Connection::open_in_memory().unwrap().query_row(now, [], |r| r.get(0)).unwrap();
    let project = env::var("PROJECT").unwrap();
    let row = json!({ "type": "user", "timestamp": at, "permissionMode": mode, "origin": { "kind": "human" }, "cwd": project, "message": { "content": text } });
    format!("{row}\n")
}

fn claude(args: &[String]) {
    let root = env::var("FAKE").unwrap();
    let file = |name: &str| Path::new(&root).join(name);
    let fails = |why: &str| {
        eprintln!("{why}");
        exit(1);
    };
    match args[0].as_str() {
        "--version" => println!("{} (Claude Code)", fs::read_to_string(file("version")).unwrap()),
        "plugin" => println!("[]"),
        "auth" => {}
        "--safe-mode" => println!(
            "{}",
            json!({ "type": "control_response", "response": { "response": { "models": [{ "value": "opus" }] } } })
        ),
        "agents" if file("off").exists() => {
            fails("'claude agents --json' is disabled by the 'disableAgentView' setting.")
        }
        "agents" => {
            fs::File::options().append(true).create(true).open(file("asked")).unwrap().write_all(b"x").unwrap();
            println!("{}", fs::read_to_string(file("rows")).unwrap());
        }
        "stop" if file("stays").exists() => fails("made up"),
        "stop" | "rm" => fs::write(file(if args[0] == "rm" { "removed" } else { "stopped" }), &args[1]).unwrap(),
        "--resume" => {
            let here = env::current_dir().unwrap();
            fs::write(file("started"), json!({ "in": here, "args": args }).to_string()).unwrap();
            // The mod in the session that starts asks for something to do before this program has ended.
            let store = Store::open(&file("data/graph.db")).unwrap();
            assert_eq!([true, false].map(|busy| claude_next(&store, &args[1], busy).unwrap()), [None, None]);
            match fs::read_to_string(file("answer")).unwrap_or_default().as_str() {
                "untrusted" => fails(
                    "Workspace not trusted. Run `claude` in /made/up once and accept the trust prompt, then retry.",
                ),
                "warning" => fails(
                    "--bg with bypassPermissions requires accepting the disclaimer first. Run `claude --dangerously-skip-permissions` once interactively.",
                ),
                "copy" => println!("backgrounded · 99999999\n  claude agents"),
                "silent" => {}
                answer => {
                    let bypass = answer != "switched off"
                        && args.windows(2).any(|two| two == ["--permission-mode", "bypassPermissions"]);
                    let transcript = file("projects/shop").join(format!("{}.jsonl", args[1]));
                    fs::File::options()
                        .append(true)
                        .open(transcript)
                        .unwrap()
                        .write_all(
                            row(if bypass { "bypassPermissions" } else { "acceptEdits" }, args.last().unwrap())
                                .as_bytes(),
                        )
                        .unwrap();
                    println!("Starting background service…\nbackgrounded · {} · name\n  claude agents", &args[1][..8]);
                }
            }
        }
        other => panic!("{other}"),
    }
}

// One test in a program of its own, because it changes this process's environment.
fn a_finished_session_goes_on_once_as_itself() {
    let root = env::temp_dir().join(format!("agentmind-goes-on-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (bin, project) = (root.join("bin"), root.join("shop"));
    for dir in [&bin, &project, &root.join("projects/shop"), &root.join("data")] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::copy(env::current_exe().unwrap(), bin.join(format!("claude{}", env::consts::EXE_SUFFIX))).unwrap();
    // SAFETY: this is the only test in this program and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        env::set_var("FAKE", &root);
        env::set_var("PROJECT", &project);
        env::set_var("PATH", &bin); // So a real agent can never be found.
        env::set_var("SHELL", bin.join("none"));
    }
    let write = |name: &str, text: &str| fs::write(root.join(name), text).unwrap();
    let transcript = |id: &str| root.join("projects/shop").join(format!("{id}.jsonl"));
    write("version", "2.1.352");
    write("rows", "[]");
    let homes = Homes {
        data: root.join("data"),
        codex: root.join("codex"),
        opencode: root.join("opencode"),
        vscode: root.join("vscode"),
    };
    let mut store = Store::open(&homes.data.join("graph.db")).unwrap();
    let mut reader = Ingester::new();
    for id in IDS {
        fs::write(transcript(id), row("acceptEdits", "Fix the cart")).unwrap();
        reader.file(&mut store, Agent::Claude, &transcript(id)).unwrap();
    }
    let last = |store: &Store, id: &str| queued(store, id).unwrap().pop().unwrap();
    let why = |store: &Store, id: &str| Blocked::named(last(store, id).status.strip_prefix("failed: ").unwrap());
    let started = || {
        fs::read_to_string(root.join("started"))
            .ok()
            .map(|text| serde_json::from_str::<serde_json::Value>(&text).unwrap())
    };
    let again = || fs::remove_file(root.join("started")).unwrap();

    // It goes on as itself, in its folder, with the rights it had. It counts as arrived when its transcript shows it.
    let text = "--resume \"$(id)\" %PATH%\nsecond line";
    enqueue(&store, IDS[0], text).unwrap();
    enqueue(&store, IDS[0], "for the mod to collect").unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    let (did, plugin) = (started().unwrap(), homes.data.join("claude-mod"));
    assert_eq!(Path::new(did["in"].as_str().unwrap()).canonicalize().unwrap(), project.canonicalize().unwrap());
    let args: Vec<&str> = did["args"].as_array().unwrap().iter().map(|arg| arg.as_str().unwrap()).collect();
    assert_eq!(
        args[..7],
        ["--resume", IDS[0], "--bg", "--permission-mode", "acceptEdits", "--plugin-dir", plugin.to_str().unwrap()]
    );
    assert_eq!(args[7], "--settings");
    assert_eq!(args[9..], ["--", text]);
    assert!(plugin.join("hooks/register.js").is_file() && plugin.join(".claude-plugin/plugin.json").is_file());
    assert!(queued(&store, IDS[0]).unwrap()[0].given.is_some(), "nothing shows yet that it arrived");
    reader.file(&mut store, Agent::Claude, &transcript(IDS[0])).unwrap();
    again();
    write(
        "rows",
        &json!([{ "id": "11111111", "sessionId": IDS[0], "pid": 1, "kind": "background", "status": "busy" }])
            .to_string(),
    );
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 0);
    let statuses: Vec<_> = queued(&store, IDS[0]).unwrap().into_iter().map(|q| q.status).collect();
    assert_eq!(statuses, ["sent", "waiting"], "it is open now, so its mod takes the other one");
    let asked = || fs::read_to_string(root.join("asked")).unwrap().len();
    let before = asked();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert!(started().is_none() && asked() == before, "asking again at once starts no program");

    // It was open after all: Claude Code gave the words to a copy, which is stopped.
    write("rows", "[]");
    write("answer", "copy");
    enqueue(&store, IDS[1], "one").unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 0);
    assert_eq!(
        (why(&store, IDS[1]), fs::read_to_string(root.join("stopped")).unwrap().as_str()),
        (Some(Blocked::OpenElsewhere), "99999999")
    );
    write("stays", "");
    enqueue(&store, IDS[1], "it may work on this").unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert!(agentmind_messaging::unsure(&last(&store, IDS[1]).status), "the copy could not be stopped");
    write("answer", "untrusted");
    enqueue(&store, IDS[1], "two").unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert_eq!(why(&store, IDS[1]), Some(Blocked::FolderNotTrusted));
    write("answer", "silent");
    enqueue(&store, IDS[1], "three").unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert!(agentmind_messaging::unsure(&last(&store, IDS[1]).status));

    // One that ran in the background before takes no options, and does not go on with other rights.
    write("answer", "");
    write(
        "rows",
        &json!([{ "id": "33333333", "sessionId": IDS[2], "kind": "background", "state": "stopped" }]).to_string(),
    );
    again();
    enqueue(&store, IDS[2], "one").unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert_eq!((why(&store, IDS[2]), started()), (Some(Blocked::OtherRights), None));
    fs::create_dir_all(root.join("jobs/33333333")).unwrap();
    write("jobs/33333333/state.json", &json!({ "respawnFlags": ["--permission-mode", "acceptEdits"] }).to_string());
    enqueue(&store, IDS[2], "two").unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    assert_eq!(started().unwrap()["args"], json!(["--resume", IDS[2], "--bg", "--", "two"]));

    // With an option it would start a copy, so it leaves the background first. Claude Code would delete a worktree of its own then.
    again();
    let chosen = Choice::new(Some("opus"), Some("high"));
    let removed = || fs::read_to_string(root.join("removed")).ok();
    for (state, kept) in [
        (json!({ "respawnFlags": ["--permission-mode", "acceptEdits"], "worktreePath": "/made/up" }), None),
        (json!({ "respawnFlags": ["--dangerously-skip-permissions"] }), None),
        (json!({ "respawnFlags": ["--plugin-dir", "/made/up"] }), None),
        (
            json!({ "respawnFlags": ["--model", "haiku", "--permission-mode=plan", "--plugin-dir", plugin, "--add-dir", "/w"] }),
            Some(["--add-dir", "/w"]),
        ),
    ] {
        write("jobs/33333333/state.json", &state.to_string());
        Ingester::new().file(&mut store, Agent::Claude, &transcript(IDS[2])).unwrap();
        assert_eq!(
            session_models(&store, &homes, IDS[2]).map_err(|e| e.to_string().contains("keeps the model")).map(drop),
            kept.map(drop).ok_or(true)
        );
        enqueue_with(&store, IDS[2], "three", &chosen).unwrap();
        assert_eq!(
            (deliver(&store, &homes, Agent::Claude).unwrap(), removed().is_some()),
            (kept.is_some() as usize, kept.is_some()),
            "{state}"
        );
        let Some(kept) = kept else {
            assert!(started().is_none() && last(&store, IDS[2]).status.contains("keeps the model"));
            continue;
        };
        let args: Vec<String> = serde_json::from_value(started().unwrap()["args"].clone()).unwrap();
        assert_eq!(
            (&args[..7], removed().as_deref()),
            (
                &["--resume", IDS[2], "--bg", kept[0], kept[1], "--permission-mode", "acceptEdits"].map(String::from)[..],
                Some("33333333")
            )
        );
        assert_eq!(args[args.len() - 4..], ["--model=opus", "--effort=high", "--", "three"]);
    }
    assert_eq!(session_models(&store, &homes, IDS[3]).unwrap()[0].id, "opus");
    // Any other finished one begins with it, and nothing else about it changes. What waits behind it may name the same one.
    let other = "99999999-0000-4000-8000-000000000009";
    fs::write(transcript(other), row("acceptEdits", "Fix the cart")).unwrap();
    reader.file(&mut store, Agent::Claude, &transcript(other)).unwrap();
    enqueue_with(&store, other, "one", &chosen).unwrap();
    enqueue_with(&store, other, "two", &chosen).unwrap();
    enqueue_with(&store, other, "three", &Choice::new(Some("haiku"), None)).unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    let args: Vec<String> = serde_json::from_value(started().unwrap()["args"].clone()).unwrap();
    assert_eq!(args[..5], ["--resume", other, "--bg", "--permission-mode", "acceptEdits"]);
    assert_eq!(args[9..], ["--model=opus", "--effort=high", "--", "one"]);
    reader.file(&mut store, Agent::Claude, &transcript(other)).unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap(); // Sees that it arrived.
    assert!(claude_next(&store, other, false).unwrap().unwrap().contains(r#""text":"two""#));
    claude_done(&store, queued(&store, other).unwrap()[1].id, "sent", "").unwrap();
    assert_eq!(claude_next(&store, other, false).unwrap(), None);
    assert!(last(&store, other).status.contains("/model"), "an open one keeps its model");
    write("data/claude/99999999-0000-4000-8000-000000000009.alive", "");
    assert!(session_models(&store, &homes, other).unwrap_err().to_string().contains("/model"));
    write("data/claude/99999999-0000-4000-8000-000000000009.alive", "joins 2");
    assert!(session_models(&store, &homes, other).is_ok(), "its mod takes one");
    enqueue_with(&store, other, "four", &Choice::new(Some("haiku"), None)).unwrap();
    assert!(claude_next(&store, other, false).unwrap().unwrap().contains(r#""model":"haiku""#));
    claude_done(&store, last(&store, other).id, "sent", "").unwrap();

    // A chosen mode takes the place of the last one. Those behind it go only while the session is still in it.
    let plan = |mode: &str| Choice { mode: Some(mode.into()), ..Choice::default() };
    let modes = |store: &Store, id: &str| {
        session_modes(store, &homes, id).map(|modes| (modes.now.map(|mode| mode.name), modes.all.len())).unwrap()
    };
    let another = "99999999-0000-4000-8000-00000000000a";
    fs::write(transcript(another), row("plan", "Fix the cart")).unwrap();
    reader.file(&mut store, Agent::Claude, &transcript(another)).unwrap();
    assert_eq!(
        (modes(&store, another), modes(&store, IDS[2])),
        ((Some("Plan".into()), 5), (Some("Accept edits".into()), 5))
    );
    for never in ["dontAsk", "made-up"] {
        again();
        enqueue_with(&store, another, "never", &plan(never)).unwrap();
        assert_eq!(
            (deliver(&store, &homes, Agent::Claude).unwrap(), last(&store, another).status.contains("does not offer")),
            (0, true),
            "{never}"
        );
        fs::write(root.join("started"), "null").unwrap();
    }
    again();
    for (text, mode) in [("one", "acceptEdits"), ("two", "acceptEdits"), ("three", "plan")] {
        enqueue_with(&store, another, text, &plan(mode)).unwrap();
    }
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    let args: Vec<String> = serde_json::from_value(started().unwrap()["args"].clone()).unwrap();
    assert_eq!(
        (&args[..5], &args[9..]),
        (
            &["--resume", another, "--bg", "--permission-mode", "acceptEdits"].map(String::from)[..],
            &["--".to_string(), "one".into()][..]
        )
    );
    reader.file(&mut store, Agent::Claude, &transcript(another)).unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert!(claude_next(&store, another, false).unwrap().unwrap().contains(r#""text":"two""#));
    claude_done(&store, queued(&store, another).unwrap().iter().find(|q| q.text == "two").unwrap().id, "sent", "")
        .unwrap();
    assert_eq!(claude_next(&store, another, false).unwrap(), None);
    assert!(last(&store, another).status.contains("Shift+Tab"), "an open one changes it only there");

    // Its mod can turn on Plan. For another mode a session in the background starts again, when it is free.
    let alive = format!("data/claude/{another}.alive");
    write(&alive, "joins 2");
    let open = |kind: &str, status: &str| {
        write(
            "rows",
            &json!([{ "id": "99999999", "sessionId": another, "pid": 1, "kind": kind, "status": status }]).to_string(),
        )
    };
    open("interactive", "idle");
    let few = session_modes(&store, &homes, another).unwrap();
    assert_eq!(few.all.iter().map(|mode| mode.id.as_str()).collect::<Vec<_>>(), ["acceptEdits", "plan"]);
    assert_eq!(few.note, "Open in Claude Code. Change other modes there with Shift+Tab.");
    enqueue_with(&store, another, "four", &plan("plan")).unwrap();
    assert!(claude_next(&store, another, false).unwrap().unwrap().contains(r#""mode":"plan""#));
    claude_done(&store, last(&store, another).id, "sent", "").unwrap();
    enqueue_with(&store, another, "five", &plan("auto")).unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 0);
    assert_eq!(claude_next(&store, another, false).unwrap(), None);
    assert!(last(&store, another).status.contains("Shift+Tab"), "nobody closes a window of the person");
    fs::create_dir_all(root.join("jobs/99999999")).unwrap();
    write("jobs/99999999/state.json", &json!({ "respawnFlags": [] }).to_string());
    open("background", "busy");
    assert_eq!(session_modes(&store, &homes, another).unwrap().all.len(), 5);
    again();
    enqueue_with(&store, another, "six", &plan("auto")).unwrap();
    assert_eq!(
        (deliver(&store, &homes, Agent::Claude).unwrap(), claude_next(&store, another, false).unwrap()),
        (0, None)
    );
    assert_eq!((last(&store, another).status.as_str(), started()), ("waiting", None), "it works");
    open("background", "idle");
    fs::remove_file(root.join("stays")).unwrap();
    enqueue(&store, another, "seven").unwrap(); // Asks Claude Code at once.
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    assert_eq!(
        (&started().unwrap()["args"][4], fs::read_to_string(root.join("stopped")).unwrap().as_str()),
        (&json!("auto"), "99999999")
    );
    write("rows", "[]");
    fs::remove_file(root.join(alive)).unwrap();

    // Only commands that Claude Code has everywhere, and they leave no words in the transcript.
    again();
    enqueue_command(&store, IDS[3], "/compact keep the names", &Choice::default()).unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    assert_eq!(
        (last(&store, IDS[3]).status.as_str(), &started().unwrap()["args"][10]),
        ("sent", &json!("/compact keep the names"))
    );
    again();
    enqueue_command(&store, IDS[3], "/made-up", &Choice::default()).unwrap();
    assert_eq!((deliver(&store, &homes, Agent::Claude).unwrap(), started()), (0, None));

    // One in which nothing was asked goes on in the mode that asks, for a teammate too.
    fs::write(transcript(IDS[4]), row("bypassPermissions", "Fix the cart")).unwrap();
    store.update_team(&["sam".into()], &[]).unwrap();
    let sam = Peer { id: "sam".into(), name: "Sam".into(), synced_at: String::new() };
    enqueue_from(&store, IDS[4], &sam, "one", &Choice::default()).unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    assert_eq!(started().unwrap()["args"][4], "default");
    // The mode without checks, after a yes of the person. Claude Code can want one too, and then nothing is remembered.
    let free = "99999999-0000-4000-8000-00000000000d";
    fs::write(transcript(free), row("default", "Fix the cart")).unwrap();
    reader.file(&mut store, Agent::Claude, &transcript(free)).unwrap();
    let mut goes = |store: &mut Store| {
        let _ = fs::remove_file(root.join("started"));
        let given = deliver(store, &homes, Agent::Claude).unwrap();
        reader.file(store, Agent::Claude, &transcript(free)).unwrap();
        deliver(store, &homes, Agent::Claude).unwrap(); // Sees that it arrived.
        started().filter(|_| given == 1).map(|did| did["args"][4].as_str().unwrap().to_string())
    };
    write("answer", "warning");
    enqueue_with(&store, free, "one", &plan("bypassPermissions")).unwrap();
    assert_eq!((goes(&mut store), why(&store, free)), (None, Some(Blocked::WarningFirst)));
    write("answer", "switched off");
    enqueue_with(&store, free, "two", &plan("bypassPermissions")).unwrap();
    assert_eq!(goes(&mut store).as_deref(), Some("bypassPermissions"));
    let off = session_modes(&store, &homes, free).unwrap();
    assert!(off.now.unwrap().name == "Accept edits" && off.note.contains("switched it off"), "{}", off.note);
    enqueue(&store, free, "three").unwrap();
    assert_eq!(goes(&mut store).as_deref(), Some("acceptEdits"));
    write("answer", "");
    enqueue_with(&store, free, "four", &plan("bypassPermissions")).unwrap();
    assert_eq!(goes(&mut store).as_deref(), Some("bypassPermissions"));
    // It stays in it for the person, and nobody else gets a word in, whether it is finished or open.
    enqueue(&store, free, "five").unwrap();
    assert_eq!(
        (goes(&mut store).as_deref(), session_modes(&store, &homes, free).unwrap().now.unwrap().name),
        (Some("bypassPermissions"), "Bypass permissions".into())
    );
    let refused = format!("failed: {KEPT}");
    enqueue_from(&store, free, &sam, "from Sam", &Choice::default()).unwrap();
    assert_eq!((goes(&mut store), last(&store, free).status), (None, refused.clone()), "a teammate");
    assert!(tell(&store, &homes, None, "/made/up", free, "from an agent").unwrap_err().to_string().contains(KEPT));
    // It can get the mode while the work waits.
    let before = Homes::default();
    tell(&store, &before, None, "/made/up", free, "from an agent").unwrap();
    assert_eq!((goes(&mut store), last(&store, free).status), (None, refused.clone()), "another agent");
    let alive = format!("data/claude/{free}.alive");
    write(&alive, "joins 2");
    enqueue_from(&store, free, &sam, "again", &Choice::default()).unwrap();
    tell(&store, &before, None, "/made/up", free, "again").unwrap();
    enqueue(&store, free, "from here").unwrap();
    let next = claude_next(&store, free, false).unwrap().unwrap();
    assert!(
        next.contains("from here")
            && queued(&store, free).unwrap().iter().rev().skip(1).take(2).all(|q| q.status == refused),
        "{next}"
    );
    claude_done(&store, last(&store, free).id, "sent", "").unwrap();
    fs::remove_file(root.join(&alive)).unwrap();
    // Another mode ends that for everybody.
    enqueue_with(&store, free, "six", &plan("acceptEdits")).unwrap();
    assert_eq!(goes(&mut store).as_deref(), Some("acceptEdits"));
    enqueue_from(&store, free, &sam, "from Sam", &Choice::default()).unwrap();
    assert_eq!(goes(&mut store).as_deref(), Some("default"));
    // One that the person had in it only in Claude Code asks again.
    fs::write(transcript(free), row("bypassPermissions", "Fix the cart")).unwrap();
    assert_eq!(session_modes(&store, &homes, free).unwrap().now.unwrap().name, "Manual");

    // A teammate chooses no mode, and another computer of the same person does. That ends with "My device".
    assert!(
        enqueue_from(&store, IDS[4], &sam, "one", &plan("plan"))
            .unwrap_err()
            .to_string()
            .contains("Only the person at that computer")
    );
    store.update_team(&["pc".into()], &[]).unwrap();
    let pc = Peer { id: "pc".into(), name: "PC".into(), synced_at: String::new() };
    for (id, mine) in [("99999999-0000-4000-8000-00000000000b", true), ("99999999-0000-4000-8000-00000000000c", false)]
    {
        again();
        fs::write(transcript(id), row("default", "Fix the cart")).unwrap();
        reader.file(&mut store, Agent::Claude, &transcript(id)).unwrap();
        store.set_mine("pc", true).unwrap();
        enqueue_from(&store, id, &pc, "one", &plan("auto")).unwrap();
        store.set_mine("pc", mine).unwrap();
        assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), mine as usize);
        assert_eq!(started().map(|did| did["args"][4].clone()), mine.then(|| json!("auto")));
        fs::write(root.join("started"), "{}").unwrap();
    }
    // Where it asked less, it asks a teammate again. The stricter ones stay.
    for (n, (had, gets)) in [("acceptEdits", "default"), ("auto", "default"), ("plan", "plan"), ("dontAsk", "dontAsk")]
        .into_iter()
        .enumerate()
    {
        again();
        let id = format!("88888888-0000-4000-8000-00000000000{n}");
        fs::write(transcript(&id), row(had, "Fix the cart")).unwrap();
        reader.file(&mut store, Agent::Claude, &transcript(&id)).unwrap();
        enqueue_from(&store, &id, &sam, "one", &Choice::default()).unwrap();
        assert_eq!(
            (deliver(&store, &homes, Agent::Claude).unwrap(), &started().unwrap()["args"][4]),
            (1, &json!(gets)),
            "{had}"
        );
    }
    // In the background without a mode of its own it gets the person's present one. Nobody knows here which that is.
    again();
    let old = "66666666-0000-4000-8000-000000000006";
    let mut prompt: serde_json::Value = serde_json::from_str(&row("default", "Fix the cart")).unwrap();
    prompt["sessionKind"] = json!("bg");
    fs::write(transcript(old), format!("{prompt}\n")).unwrap();
    reader.file(&mut store, Agent::Claude, &transcript(old)).unwrap();
    write(
        "rows",
        &json!([{ "id": "66666666", "sessionId": old, "kind": "background", "state": "stopped" }]).to_string(),
    );
    fs::create_dir_all(root.join("jobs/66666666")).unwrap();
    write("jobs/66666666/state.json", &json!({ "respawnFlags": [] }).to_string());
    enqueue_from(&store, old, &sam, "one", &Choice::default()).unwrap();
    enqueue(&store, old, "two").unwrap();
    assert_eq!((deliver(&store, &homes, Agent::Claude).unwrap(), started()), (0, None));
    let statuses: Vec<_> = queued(&store, old).unwrap().into_iter().map(|q| q.status).collect();
    assert_eq!(statuses, ["failed: Only the person at that computer can go on with this session.", "waiting"]);
    enqueue(&store, old, "three").unwrap(); // A new one is not kept waiting for 15 seconds.
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1, "the person's own was not held up");
    assert_eq!(started().unwrap()["args"], json!(["--resume", old, "--bg", "--", "two"]));
    again();
    // The person stopped it, and nobody has read that yet.
    let stopped = "77777777-0000-4000-8000-000000000007";
    fs::write(transcript(stopped), row("acceptEdits", "Fix the cart")).unwrap();
    reader.file(&mut store, Agent::Claude, &transcript(stopped)).unwrap();
    let stop = row("acceptEdits", "[Request interrupted by user]");
    fs::File::options().append(true).open(transcript(stopped)).unwrap().write_all(stop.as_bytes()).unwrap();
    enqueue_from(&store, stopped, &sam, "one", &Choice::default()).unwrap();
    assert_eq!((deliver(&store, &homes, Agent::Claude).unwrap(), started()), (0, None));
    assert_eq!(last(&store, stopped).status, "waiting");

    write("off", "");
    enqueue(&store, IDS[3], "one").unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert_eq!(why(&store, IDS[3]), Some(Blocked::BackgroundOff));
    fs::remove_file(root.join("off")).unwrap();
    // Claude Code deletes old transcripts.
    let old = root.join("projects/old").join(format!("{}.jsonl", IDS[3]));
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::rename(transcript(IDS[3]), &old).unwrap();
    enqueue(&store, IDS[3], "gone").unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert_eq!((why(&store, IDS[3]), started()), (Some(Blocked::TranscriptGone), None));
    let stuck = |store: &Store, why: Blocked| {
        agentmind_messaging::stuck(store)
            .unwrap()
            .get(&why.to_string())
            .is_some_and(|all| all.iter().any(|id| id == IDS[3]))
    };
    assert!(stuck(&store, Blocked::TranscriptGone));
    // It is where the reader finds it.
    fs::rename(&old, transcript(IDS[3])).unwrap();
    reader.file(&mut store, Agent::Claude, &transcript(IDS[3])).unwrap();
    assert!(!stuck(&store, Blocked::TranscriptGone));
    enqueue(&store, IDS[3], "moved").unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    reader.file(&mut store, Agent::Claude, &transcript(IDS[3])).unwrap();
    again();
    fs::remove_dir_all(&project).unwrap();
    enqueue(&store, IDS[3], "two").unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert_eq!((why(&store, IDS[3]), started()), (Some(Blocked::FolderGone), None));
    assert!(stuck(&store, Blocked::FolderGone));
    // A stop that the mod takes, and Claude Code does not follow.
    let took = |id: &str| {
        let _ = fs::remove_file(root.join("stopped"));
        let file = |name: &str| homes.data.join("claude").join(format!("{id}.{name}"));
        fs::write(file("alive"), "joins 2").unwrap();
        let (stop, turn) = (file("stop"), "aaaaaaaa-0000-4000-8000-000000000001");
        let mod_takes = std::thread::spawn(move || {
            while fs::read_to_string(&stop).unwrap_or_default().is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            fs::remove_file(stop).unwrap();
        });
        let said = agentmind_messaging::stop(&store, &homes, id, turn).map_err(|e| e.to_string());
        mod_takes.join().unwrap();
        (said.is_ok(), fs::read_to_string(root.join("stopped")).ok())
    };
    fs::create_dir_all(homes.data.join("claude")).unwrap();
    let runs = |kind: &str, status: &str| {
        write(
            "rows",
            &json!([{ "id": &IDS[0][..8], "sessionId": IDS[0], "pid": 1, "kind": kind, "status": status }]).to_string(),
        );
    };
    runs("background", "idle");
    assert_eq!(took(IDS[0]), (true, None), "it ended");
    runs("background", "busy");
    assert_eq!(took(IDS[0]), (true, Some(IDS[0][..8].into())), "nobody sees it, so it is put down as a whole");
    runs("interactive", "busy");
    assert_eq!(took(IDS[0]), (false, None), "the window of a person stays, and they hear of it");
    // It waits before a turn began, so no turn has a name.
    runs("background", "waiting");
    live_sessions(&store, &homes, Agent::Claude).unwrap();
    let turn = agentmind_messaging::claude_turn(IDS[0]).unwrap();
    agentmind_messaging::stop(&store, &homes, IDS[0], &turn).unwrap();
    assert!(fs::remove_file(root.join("stopped")).is_ok());
    write("rows", "[]");
    // Claude Code was taken off this computer.
    fs::remove_file(bin.join(format!("claude{}", env::consts::EXE_SUFFIX))).unwrap();
    assert_eq!(live_sessions(&store, &homes, Agent::Claude).unwrap(), []);
    enqueue(&store, IDS[3], "three").unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 0);
    assert_eq!(last(&store, IDS[3]).status, "failed: The claude command was not found on this computer.");
    drop(store); // Windows does not delete an open file.
    fs::remove_dir_all(&root).unwrap();
}
