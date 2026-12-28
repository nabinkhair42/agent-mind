//! Goes on with finished Claude Code sessions, in which mode and with which options, against a stand-in for `claude`: a copy
//! of this program. What happens in the program is in `claude_line`.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

#[path = "claude_line/stand_in.rs"]
mod stand_in;

use agentmind::ingest::Ingester;
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind::team::Peer;
use agentmind_messaging::{
    Agent, Blocked, Homes, KEPT, claude_done, claude_next, deliver, end_ours, enqueue, enqueue_command, enqueue_from,
    enqueue_with, live_sessions, queued, session_models, session_modes, tell,
};
use serde_json::json;
use stand_in::row as said;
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
    said(Path::new(&env::var("PROJECT").unwrap()), mode, text)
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
        "stop" => fs::write(file("stopped"), &args[1]).unwrap(),
        "-p" => stand_in::claude(args),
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
        env::set_var("CLAUDE_CONFIG_DIR", &root);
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

    write(
        ".claude.json",
        &json!({ "projects": { project.to_str().unwrap(): { "hasTrustDialogAccepted": true } } }).to_string(),
    );
    // Waits until Claude Code is through with what it got, and lets its programs end, as after five minutes.
    let finish = |store: &mut Store, id: &str| {
        let works = |store: &Store| {
            let live = live_sessions(store, &homes, Agent::Claude).unwrap();
            live.iter().any(|live| live.session == id && live.busy == Some(true))
        };
        while works(store) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        end_ours();
        Ingester::new().file(store, Agent::Claude, &transcript(id)).unwrap();
    };
    let args = || -> Vec<String> { serde_json::from_value(started().unwrap()["args"].clone()).unwrap() };
    let mode = || args()[args().iter().position(|arg| arg == "--permission-mode").unwrap() + 1].clone();

    // It goes on as itself, in its folder, with the rights it had.
    let text = "--resume \"$(id)\" %PATH%\nsecond line";
    enqueue(&store, IDS[0], text).unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    let plugin = homes.data.join("claude-mod");
    let folder = started().unwrap()["in"].as_str().map(|folder| Path::new(folder).canonicalize().unwrap());
    assert_eq!(folder.unwrap(), project.canonicalize().unwrap());
    let all = "-p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --replay-user-messages --permission-prompt-tool stdio --resume";
    let mut wanted: Vec<&str> = all.split(' ').collect();
    wanted.extend([IDS[0], "--permission-mode", "acceptEdits", "--plugin-dir", plugin.to_str().unwrap(), "--settings"]);
    assert_eq!(
        (&args()[..wanted.len()], args().len()),
        (&wanted.iter().map(|arg| arg.to_string()).collect::<Vec<_>>()[..], wanted.len() + 1)
    );
    assert!(plugin.join("hooks/register.js").is_file() && plugin.join(".claude-plugin/plugin.json").is_file());
    finish(&mut store, IDS[0]);
    let said: String = serde_json::from_str(fs::read_to_string(root.join("said")).unwrap().trim()).unwrap();
    assert_eq!((said.as_str(), last(&store, IDS[0]).status.as_str()), (text, "sent"));

    // One that is open somewhere else keeps what waits, for the add-on there.
    again();
    for (id, kind) in [(IDS[0], "background"), (IDS[1], "interactive")] {
        write(
            "rows",
            &json!([{ "id": &id[..8], "sessionId": id, "pid": 1, "kind": kind, "status": "idle" }]).to_string(),
        );
        enqueue(&store, id, "for the add-on").unwrap();
        assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 0);
        assert_eq!((last(&store, id).status.as_str(), started()), ("waiting", None));
        let asked = || fs::read_to_string(root.join("asked")).unwrap().len();
        let before = asked();
        deliver(&store, &homes, Agent::Claude).unwrap();
        assert_eq!(asked(), before, "asking again at once starts no program");
        assert!(claude_next(&store, id, false).unwrap().unwrap().contains("for the add-on"));
        claude_done(&store, last(&store, id).id, "sent", "").unwrap();
    }

    // One that ran in the background before keeps what it was started with, and does not go on without what forbids it things.
    write(
        "rows",
        &json!([{ "id": "33333333", "sessionId": IDS[2], "kind": "background", "state": "stopped" }]).to_string(),
    );
    enqueue(&store, IDS[2], "one").unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert_eq!((why(&store, IDS[2]), started()), (Some(Blocked::OtherRights), None));
    assert!(session_models(&store, &homes, IDS[2]).is_err());
    fs::create_dir_all(root.join("jobs/33333333")).unwrap();
    write(
        "jobs/33333333/state.json",
        &json!({ "respawnFlags": ["--permission-mode", "plan", "--add-dir", "/w"] }).to_string(),
    );
    enqueue(&store, IDS[2], "two").unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    assert_eq!(args()[12..16], ["--add-dir", "/w", "--permission-mode", "acceptEdits"]);
    finish(&mut store, IDS[2]);
    write("rows", "[]");

    // Any finished one goes on with a chosen model, and the program that runs takes another one.
    let chosen = Choice::new(Some("opus"), Some("high"));
    assert_eq!(session_models(&store, &homes, IDS[3]).unwrap()[0].id, "opus");
    let other = "99999999-0000-4000-8000-000000000009";
    fs::write(transcript(other), row("acceptEdits", "Fix the cart")).unwrap();
    reader.file(&mut store, Agent::Claude, &transcript(other)).unwrap();
    enqueue_with(&store, other, "one", &chosen).unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    assert_eq!(args()[18..], ["--model=opus", "--effort=high"]);
    while live_sessions(&store, &homes, Agent::Claude).unwrap()[0].busy == Some(true) {}
    again();
    enqueue_with(
        &store,
        other,
        "two",
        &Choice { mode: Some("plan".into()), ..Choice::new(Some("haiku"), Some("low")) },
    )
    .unwrap();
    assert_eq!((deliver(&store, &homes, Agent::Claude).unwrap(), started()), (1, None));
    let got = fs::read_to_string(root.join("got")).unwrap();
    let got: Vec<serde_json::Value> =
        got.lines().map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()["request"].take()).collect();
    for change in [
        json!({ "subtype": "set_model", "model": "haiku" }),
        json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": "low" } }),
        json!({ "subtype": "set_permission_mode", "mode": "plan" }),
    ] {
        assert!(got.contains(&change), "{change}");
    }
    assert_eq!(session_modes(&store, &homes, other).unwrap().now.unwrap().name, "Plan");
    finish(&mut store, other);
    // An open one with the add-on takes one there.
    fs::create_dir_all(homes.data.join("claude")).unwrap();
    enqueue_with(&store, other, "three", &chosen).unwrap();
    write("data/claude/99999999-0000-4000-8000-000000000009.alive", "");
    assert!(session_models(&store, &homes, other).unwrap_err().to_string().contains("/model"));
    assert_eq!(claude_next(&store, other, false).unwrap(), None);
    assert!(last(&store, other).status.contains("/model"), "an old add-on takes no model");
    write("data/claude/99999999-0000-4000-8000-000000000009.alive", "joins 2");
    assert!(session_models(&store, &homes, other).is_ok(), "its mod takes one");
    enqueue_with(&store, other, "four", &Choice::new(Some("haiku"), None)).unwrap();
    assert!(claude_next(&store, other, false).unwrap().unwrap().contains(r#""model":"haiku""#));
    claude_done(&store, last(&store, other).id, "sent", "").unwrap();

    // A chosen mode takes the place of the last one.
    let plan = |mode: &str| Choice { mode: Some(mode.into()), ..Choice::default() };
    let modes = |store: &Store, id: &str| {
        session_modes(store, &homes, id).map(|modes| (modes.now.map(|mode| mode.name), modes.all.len())).unwrap()
    };
    let another = "99999999-0000-4000-8000-00000000000a";
    fs::write(transcript(another), row("plan", "Fix the cart")).unwrap();
    reader.file(&mut store, Agent::Claude, &transcript(another)).unwrap();
    assert_eq!(modes(&store, another), (Some("Plan".into()), 5));
    for never in ["dontAsk", "made-up"] {
        enqueue_with(&store, another, "never", &plan(never)).unwrap();
        assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 0);
        assert!(last(&store, another).status.contains("does not offer") && started().is_none(), "{never}");
    }
    enqueue_with(&store, another, "one", &plan("acceptEdits")).unwrap();
    assert_eq!((deliver(&store, &homes, Agent::Claude).unwrap(), mode().as_str()), (1, "acceptEdits"));
    finish(&mut store, another);

    // The mod of an open one can turn on Plan. For another mode one in the background is taken over, when it is free.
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
    enqueue(&store, another, "seven").unwrap(); // Asks Claude Code at once.
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    assert_eq!((mode().as_str(), fs::read_to_string(root.join("stopped")).unwrap().as_str()), ("auto", "99999999"));
    write("rows", "[]");
    fs::remove_file(root.join(alive)).unwrap();
    finish(&mut store, another);

    // Only commands that Claude Code has everywhere.
    again();
    enqueue_command(&store, IDS[3], "/compact keep the names", &Choice::default()).unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    assert!(fs::read_to_string(root.join("got")).unwrap().contains(r#""content":"/compact keep the names""#));
    assert_eq!(last(&store, IDS[3]).status, "sent");
    finish(&mut store, IDS[3]);
    again();
    enqueue_command(&store, IDS[3], "/made-up", &Choice::default()).unwrap();
    assert_eq!((deliver(&store, &homes, Agent::Claude).unwrap(), started()), (0, None));

    // One in which nothing was asked goes on in the mode that asks, for a teammate too.
    fs::write(transcript(IDS[4]), row("bypassPermissions", "Fix the cart")).unwrap();
    store.update_team(&["sam".into()], &[]).unwrap();
    let sam = Peer { id: "sam".into(), name: "Sam".into(), synced_at: String::new() };
    enqueue_from(&store, IDS[4], &sam, "one", &Choice::default()).unwrap();
    assert_eq!((deliver(&store, &homes, Agent::Claude).unwrap(), mode().as_str()), (1, "default"));
    // What the person writes next may read more, so it gets a program of its own.
    while live_sessions(&store, &homes, Agent::Claude).unwrap()[0].busy == Some(true) {}
    let theirs = args().last().unwrap().clone();
    reader.file(&mut store, Agent::Claude, &transcript(IDS[4])).unwrap();
    enqueue(&store, IDS[4], "two").unwrap();
    assert_eq!(deliver(&store, &homes, Agent::Claude).unwrap(), 1);
    assert!(theirs.contains("/from-") && !args().last().unwrap().contains("/from-"));
    finish(&mut store, IDS[4]);
    // The mode without checks, after a yes of the person.
    let free = "99999999-0000-4000-8000-00000000000d";
    fs::write(transcript(free), row("default", "Fix the cart")).unwrap();
    reader.file(&mut store, Agent::Claude, &transcript(free)).unwrap();
    let goes = |store: &mut Store| {
        let _ = fs::remove_file(root.join("started"));
        let given = deliver(store, &homes, Agent::Claude).unwrap();
        finish(store, free);
        started().filter(|_| given == 1).map(|_| mode())
    };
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
    assert!(
        tell(&store, &homes, None, "/made/up", free, "from an agent", false).unwrap_err().to_string().contains(KEPT)
    );
    // It can get the mode while the work waits.
    let before = Homes::default();
    tell(&store, &before, None, "/made/up", free, "from an agent", false).unwrap();
    assert_eq!((goes(&mut store), last(&store, free).status), (None, refused.clone()), "another agent");
    let alive = format!("data/claude/{free}.alive");
    write(&alive, "joins 2");
    enqueue_from(&store, free, &sam, "again", &Choice::default()).unwrap();
    tell(&store, &before, None, "/made/up", free, "again", false).unwrap();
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
    // One that the person had in it only in Claude Code stays in it for them, and from then on for nobody else.
    fs::write(transcript(free), row("bypassPermissions", "Fix the cart")).unwrap();
    assert_eq!(session_modes(&store, &homes, free).unwrap().now.unwrap().name, "Bypass permissions");
    enqueue(&store, free, "seven").unwrap();
    assert_eq!(goes(&mut store).as_deref(), Some("bypassPermissions"));
    enqueue_from(&store, free, &sam, "from Sam", &Choice::default()).unwrap();
    assert_eq!((goes(&mut store), last(&store, free).status), (None, refused));
    fs::write(root.join("started"), "{}").unwrap();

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
        assert_eq!(started().map(|_| mode()), mine.then(|| "auto".to_string()));
        finish(&mut store, id);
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
        assert_eq!((deliver(&store, &homes, Agent::Claude).unwrap(), mode().as_str()), (1, gets), "{had}");
        finish(&mut store, &id);
    }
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
    finish(&mut store, IDS[3]);
    again();
    fs::remove_dir_all(&project).unwrap();
    enqueue(&store, IDS[3], "two").unwrap();
    deliver(&store, &homes, Agent::Claude).unwrap();
    assert_eq!((why(&store, IDS[3]), started()), (Some(Blocked::FolderGone), None));
    assert!(stuck(&store, Blocked::FolderGone));
    // A stop that the mod takes, and Claude Code does not follow.
    let took = |id: &str, says: bool| {
        let _ = fs::remove_file(root.join("stopped"));
        let file = |name: &str| homes.data.join("claude").join(format!("{id}.{name}"));
        fs::write(file("alive"), "joins 2").unwrap();
        let (stop, over, turn) = (file("stop"), file("stopped"), "aaaaaaaa-0000-4000-8000-000000000001");
        fs::write(&over, "another turn").unwrap();
        let mod_takes = std::thread::spawn(move || {
            while fs::read_to_string(&stop).unwrap_or_default().is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            fs::remove_file(stop).unwrap();
            if says {
                fs::write(over, turn).unwrap();
            }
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
    assert_eq!(took(IDS[0], false), (true, None), "it ended");
    runs("background", "busy");
    assert_eq!(took(IDS[0], true), (true, None), "the mod knows better than the list that it ended");
    assert_eq!(took(IDS[0], false), (true, Some(IDS[0][..8].into())), "nobody sees it, so it is put down as a whole");
    runs("interactive", "busy");
    assert_eq!(took(IDS[0], false), (false, None), "the window of a person stays, and they hear of it");
    write("rows", "nothing");
    assert_eq!(took(IDS[0], false), (false, None), "nobody said that it ended");
    // Its list calls a session busy as long as a command runs in the background, and the mod does not.
    runs("interactive", "busy");
    let busy = |says: &str| {
        fs::write(homes.data.join("claude").join(format!("{}.state", IDS[0])), says).unwrap();
        live_sessions(&store, &homes, Agent::Claude).unwrap()[0].busy
    };
    assert_eq!(["", "busy", "idle"].map(busy), [Some(true), Some(true), Some(false)]);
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
