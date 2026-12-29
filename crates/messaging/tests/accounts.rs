//! Two accounts of one agent at the same time, against stand-ins: copies of this program that write down with which
//! folder each was started.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

#[path = "codex_line/stand_in.rs"]
mod codex;
#[path = "claude_line/stand_in.rs"]
mod stand_in;

use agentmind::accounts::{add, remove};
use agentmind::ingest::Ingester;
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind::turns;
use agentmind_messaging::accounts::{Who, environment, lacks_instructions, signed_in, token, usage, who};
use agentmind_messaging::{
    Agent, AgentState, Blocked, FollowUps, Homes, agent as state_of, attach, claude_next, coming, continue_here,
    deliver, end_ours, enqueue, fork, go_on_as, live_sessions, models, queued, session_modes, start_in, stop,
};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs};

/// It must never get anywhere else.
const LOGIN: &str = "made-up-login";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match env::current_exe().unwrap().file_stem().unwrap().to_str().unwrap() {
        name @ ("claude" | "codex") => agent(name, &args),
        name if OTHERS.iter().any(|(_, other)| *other == name) => other(name, &args.join(" ")),
        _ if args.iter().any(|a| a == "--list") => println!("two_accounts_never_mix: test"),
        _ => two_accounts_never_mix(),
    }
}

const OTHERS: [(Agent, &str); 6] = [
    (Agent::OpenCode, "opencode"),
    (Agent::Copilot, "copilot"),
    (Agent::Cursor, "cursor-agent"),
    (Agent::Grok, "grok"),
    (Agent::Kiro, "kiro-cli"),
    (Agent::Antigravity, "agy"),
];

fn other(name: &str, args: &str) {
    let signed_in = !PathBuf::from(env::var("FAKE").unwrap()).join("signed-out").exists();
    let person = json!({ "email": "ana@shop.test", "firstName": "Ana", "lastName": "Lee" });
    match (name, args) {
        ("cursor-agent", "status --format json") | ("grok", "--no-auto-update whoami --format json") => {
            println!(
                "{}",
                json!({ "isAuthenticated": signed_in, "userInfo": if signed_in { person } else { Value::Null } })
            );
        }
        ("kiro-cli", "whoami") if signed_in => println!("Logged in with Builder ID\nEmail: ana@shop.test"),
        ("agy", "login --status") if signed_in => {}
        ("kiro-cli", "whoami") | ("agy", "login --status") => std::process::exit(1),
        ("opencode", "--standalone auth list --format json") => {
            let login = json!([{ "name": "OpenCode", "connections": [{ "label": "OpenCode" }] }]);
            println!("{}", if signed_in { login } else { json!([]) });
        }
        ("copilot", "--headless --no-auto-update --stdio") => {
            let mut asked = Vec::new();
            while !asked.ends_with(b"\"params\":{}}") || !asked.windows(14).any(|part| part == b"auth.getStatus") {
                let mut byte = [0];
                std::io::stdin().read_exact(&mut byte).unwrap();
                asked.push(byte[0]);
            }
            for (id, result) in [(0, json!({})), (1, json!({ "isAuthenticated": signed_in, "login": "ana-lee" }))] {
                let row = json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string();
                print!("Content-Length: {}\r\n\r\n{row}", row.len());
            }
        }
        other => panic!("{other:?}"),
    }
}

fn agent(name: &str, args: &[String]) {
    let root = PathBuf::from(env::var("FAKE").unwrap());
    let [variable, token] = if name == "claude" {
        ["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_OAUTH_TOKEN"]
    } else {
        ["CODEX_HOME", "CODEX_API_KEY"]
    };
    let account = env::var(variable).ok();
    let folder = account.as_ref().map_or(root.join(if name == "claude" { "" } else { ".codex" }), PathBuf::from);
    let row = json!({ "account": account, "token": env::var(token).is_ok(), "args": args });
    let mut asked = fs::File::options().append(true).create(true).open(root.join(name)).unwrap();
    asked.write_all(format!("{row}\n").as_bytes()).unwrap();
    match (name, args[0].as_str()) {
        ("claude", "--version") => println!("2.1.358 (Claude Code)"),
        ("codex", "--version") => println!("codex-cli 0.178.0"),
        ("claude", "plugin") => {
            // Refuses unless the one of the other account runs at the same time.
            let (met, began) = (root.join("met"), Instant::now());
            fs::write(met.join(if account.is_some() { "added" } else { "usual" }), "").unwrap();
            while fs::read_dir(&met).unwrap().count() < 2 {
                assert!(began.elapsed() < Duration::from_secs(5), "it was asked alone");
                std::thread::sleep(Duration::from_millis(10));
            }
            println!("[]");
        }
        ("claude", "auth") if folder.join("signed-out").exists() => std::process::exit(1),
        ("claude", "auth") => {
            let org = fs::read_to_string(folder.join("org")).ok();
            println!("{}", json!({ "loggedIn": true, "email": "ana@home.test", "orgId": org }));
        }
        ("claude", "agents") => println!("{}", fs::read_to_string(folder.join("rows")).unwrap_or("[]".into())),
        ("claude", "stop") | ("codex", "login") => {}
        ("claude", "-p") => stand_in::claude(args),
        ("claude", "--safe-mode") if args.contains(&"--fork-session".into()) => {
            let after = |name: &str| &args[args.iter().position(|arg| arg == name).unwrap() + 1];
            let file = |id: &str| folder.join("projects/shop").join(format!("{id}.jsonl"));
            fs::copy(file(after("--resume")), file(after("--session-id"))).unwrap();
        }
        ("claude", "--safe-mode") => {
            let left = json!({ "rate_limits": { "five_hour": { "utilization": 2 } } });
            println!("{}", json!({ "type": "control_response", "response": { "response": left } }));
        }
        ("codex", "app-server") if env::current_dir().unwrap().ends_with("shop") => codex::app_server(args, folder),
        ("codex", "app-server") => {
            let model = if account.is_some() { "gpt-work" } else { "gpt-usual" };
            println!(
                "{}",
                json!({ "id": 1, "result": { "data": [{ "model": model }], "account": { "type": "chatgpt", "email": "ana@shop.test" },
                    "rateLimits": { "primary": { "usedPercent": 7 } } } })
            );
        }
        other => panic!("{other:?}"),
    }
}

struct Lab {
    root: PathBuf,
    homes: Homes,
    store: Store,
}

impl Lab {
    fn asked(&self, agent: &str) -> Vec<Value> {
        let rows = fs::read_to_string(self.root.join(agent)).unwrap_or_default();
        let _ = fs::remove_file(self.root.join(agent));
        rows.lines().map(|row| serde_json::from_str(row).unwrap()).collect()
    }

    fn look(&mut self, folder: &Path, id: &str) {
        let (file, began) = (folder.join("projects/shop").join(format!("{id}.jsonl")), Instant::now());
        while !file.exists() {
            assert!(began.elapsed() < Duration::from_secs(20), "{} does not come", file.display());
            std::thread::sleep(Duration::from_millis(30));
        }
        Ingester::new().file(&mut self.store, Agent::Claude, &file).unwrap();
    }

    fn rests(&self, id: &str) {
        let began = Instant::now();
        let busy = || live_sessions(&self.store, &self.homes, Agent::Claude).unwrap();
        while busy().iter().any(|live| live.session == id && live.busy == Some(true)) {
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn last(&self, id: &str) -> String {
        queued(&self.store, id).unwrap().pop().unwrap().status
    }
}

fn two_accounts_never_mix() {
    let root = env::temp_dir().join(format!("agentmind-two-accounts-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (bin, project, data) = (root.join("bin"), root.join("shop"), root.join("data"));
    for dir in [&bin, &project, &data, &root.join("met"), &root.join("projects/shop"), &root.join(".codex")] {
        fs::create_dir_all(dir).unwrap();
    }
    for name in OTHERS.map(|(_, name)| name).into_iter().chain(["claude", "codex"]) {
        fs::copy(env::current_exe().unwrap(), bin.join(format!("{name}{}", env::consts::EXE_SUFFIX))).unwrap();
    }
    // SAFETY: this is the only test in this program and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        env::set_var("FAKE", &root);
        env::set_var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }, &root);
        env::remove_var("CLAUDE_CONFIG_DIR");
        env::remove_var("CODEX_HOME");
        env::set_var("CLAUDE_CODE_OAUTH_TOKEN", LOGIN);
        env::set_var("CODEX_API_KEY", LOGIN);
        env::set_var("PATH", &bin); // So a real agent can never be found.
        env::set_var("SHELL", bin.join("none"));
    }
    let homes = Homes { data: data.clone(), codex: root.join(".codex"), ..Homes::default() };
    let store = Store::open(&data.join("graph.db")).unwrap();
    let trusted = json!({ "projects": { project.to_str().unwrap(): { "hasTrustDialogAccepted": true } } });
    fs::write(root.join(".claude.json"), trusted.to_string()).unwrap();
    let mut lab = Lab { root: root.clone(), homes, store };

    let work = add(&data, Agent::Claude, "Work").unwrap();
    let codex = add(&data, Agent::Codex, "Work").unwrap();
    for (folder, name) in
        [(&root, ".credentials.json"), (&work.folder, ".credentials.json"), (&codex.folder, "auth.json")]
    {
        fs::write(folder.join(name), LOGIN).unwrap();
    }
    assert_eq!(token(Agent::Claude), Some("CLAUDE_CODE_OAUTH_TOKEN"), "the page warns of it");
    let shell = environment(Agent::Claude, &work.folder);
    assert_eq!(shell[0], ("CLAUDE_CONFIG_DIR".into(), work.folder.to_str().unwrap().into()));
    assert_eq!(shell[1], ("CLAUDE_CODE_OAUTH_TOKEN".into(), String::new()));

    let missing = AgentState::Found { version: "2.1.358".into(), follow_ups: FollowUps::ModMissing };
    assert_eq!(state_of(&data, Agent::Claude, false), missing);
    lab.asked("claude");

    let whose = |asked: Vec<Value>| -> Vec<(bool, bool)> {
        let row = |row: &Value| match row["account"].as_str() {
            Some(folder) => {
                assert!([&work.folder, &codex.folder].contains(&&PathBuf::from(folder)), "{folder}");
                (true, row["token"] == true)
            }
            None => (false, row["token"] == true),
        };
        asked.iter().map(row).collect()
    };
    let (usual, added) = ((false, true), (true, false));
    let begin = |lab: &Lab, account: Option<_>, text: &str| {
        start_in(&lab.store, &lab.homes, Agent::Claude, &project, account, text, &Choice::default()).unwrap()
    };

    let first = begin(&lab, None, "First");
    assert!(whose(lab.asked("claude")).iter().all(|start| *start == usual));
    let second = begin(&lab, Some(&work), "Second");
    assert!(whose(lab.asked("claude")).iter().all(|start| *start == added));
    let live = live_sessions(&lab.store, &lab.homes, Agent::Claude).unwrap();
    assert!([&first, &second].iter().all(|id| live.iter().any(|live| live.session == **id)), "{live:?}");
    lab.look(&root.clone(), &first);
    lab.look(&work.folder, &second);
    [&first, &second].iter().for_each(|id| lab.rests(id));

    end_ours();
    lab.asked("claude");
    for id in [&first, &second] {
        enqueue(&lab.store, id, "Go on").unwrap();
    }
    assert_eq!(deliver(&lab.store, &lab.homes, Agent::Claude).unwrap(), 2);
    let starts = lab.asked("claude").into_iter().filter(|row| row["args"][0] == "-p").collect::<Vec<_>>();
    let of = |id: &str| starts.iter().filter(|row| row["args"].to_string().contains(id)).cloned().collect::<Vec<_>>();
    assert_eq!((whose(of(&first)), whose(of(&second))), (vec![usual], vec![added]));
    [&first, &second].iter().for_each(|id| lab.rests(id));

    let open = "88888888-0000-4000-8000-000000000001";
    let row = json!([{ "pid": 1, "id": "88888888", "sessionId": open, "cwd": project, "kind": "background", "status": "busy" }]);
    fs::write(work.folder.join("rows"), row.to_string()).unwrap();
    let transcript = work.folder.join("projects/shop").join(format!("{open}.jsonl"));
    fs::write(transcript, stand_in::row(&project, "default", "Fix the cart")).unwrap();
    lab.look(&work.folder, open);
    let live = live_sessions(&lab.store, &lab.homes, Agent::Claude).unwrap();
    assert!(live.iter().any(|live| live.session == open));
    assert_eq!(attach(open).as_deref(), Some("claude attach 88888888"));
    lab.asked("claude");
    stop(&lab.store, &lab.homes, open, "job-1").unwrap();
    assert_eq!(whose(lab.asked("claude")), [added, added], "it was looked for and stopped in its own account");
    fs::remove_file(work.folder.join("rows")).unwrap();

    // The same session with the other account: its id, and its transcript in the usual folder.
    let path = root.join("projects/shop").join(format!("{first}.jsonl"));
    let open = json!([{ "pid": 1, "sessionId": first, "cwd": project, "kind": "interactive", "status": "idle" }]);
    let go_on = |lab: &Lab, account, text: &str| {
        go_on_as(&lab.store, &lab.homes, &first, account, text, &Choice::default()).map_err(|why| why.to_string())
    };
    // Starts it with what waits, and says with which account and how.
    let goes = |lab: &mut Lab, id: &str| {
        lab.asked("claude");
        assert_eq!(deliver(&lab.store, &lab.homes, Agent::Claude).unwrap(), 1);
        lab.rests(id);
        let start = lab.asked("claude").into_iter().find(|row| row["args"][0] == "-p").unwrap();
        (whose(vec![start.clone()])[0], start["args"].to_string())
    };
    fs::write(root.join("rows"), open.to_string()).unwrap();
    assert_eq!(go_on(&lab, Some(&work), "Continue"), Err(Blocked::OpenElsewhere.to_string()));
    fs::remove_file(root.join("rows")).unwrap();
    let mut free = fs::File::options().append(true).open(&path).unwrap();
    free.write_all(stand_in::row(&project, "bypassPermissions", "Without checks").as_bytes()).unwrap();
    lab.look(&root.clone(), &first);
    fs::write(work.folder.join("org"), "org-work").unwrap();
    go_on(&lab, Some(&work), "Continue").unwrap();
    assert!(go_on(&lab, Some(&work), "Continue").is_err(), "it has that account already");
    assert_eq!(session_modes(&lab.store, &lab.homes, &first).unwrap().now.unwrap().id, "default");
    let (account, args) = goes(&mut lab, &first);
    assert_eq!(account, added);
    for part in [json!(["--resume", path]), json!(["--permission-mode", "default"]), json!(["--allow-account-switch"])]
    {
        let part = part.to_string();
        assert!(args.contains(part.trim_matches(['[', ']'])), "{part} is not in {args}");
    }
    assert!(!args.contains("--fork-session"));
    assert!(fs::read_to_string(&path).unwrap().contains("Continue"));
    assert!(!work.folder.join("projects/shop").join(format!("{first}.jsonl")).exists());

    // Also in a program that starts later, and not while somebody has it open in the usual folder.
    end_ours();
    enqueue(&lab.store, &first, "More").unwrap();
    fs::write(root.join("rows"), open.to_string()).unwrap();
    assert_eq!(deliver(&lab.store, &lab.homes, Agent::Claude).unwrap(), 0);
    // The add-on in there has the usual login.
    assert_eq!(claude_next(&lab.store, &first, false).unwrap(), None);
    assert_eq!(lab.last(&first), format!("failed: {}", Blocked::OpenElsewhere));
    fs::remove_file(root.join("rows")).unwrap();
    enqueue(&lab.store, &first, "And more").unwrap();
    assert_eq!(goes(&mut lab, &first).0, added);

    // The other account waits until every program let go of the session, whichever login that has.
    let moves = "88888888-0000-4000-8000-000000000002";
    let transcript = root.join("projects/shop").join(format!("{moves}.jsonl"));
    fs::write(transcript, stand_in::row(&project, "default", "Fix the cart")).unwrap();
    lab.look(&root.clone(), moves);
    let open = json!([{ "pid": 1, "sessionId": moves, "cwd": project, "kind": "interactive", "status": "idle" }]);
    turns::stops(&lab.store.conn, moves, turns::Why::Credit).unwrap();
    let given = |lab: &Lab| deliver(&lab.store, &lab.homes, Agent::Claude).unwrap();
    fs::write(root.join("rows"), open.to_string()).unwrap();
    let choice = Choice { model: Some("haiku".into()), ..Choice::default() };
    continue_here(&lab.store, moves, Some((Some(&work), "Continue", &choice))).unwrap();
    let sql = "SELECT choice FROM follow_up WHERE session = ?1 ORDER BY id DESC LIMIT 1";
    let waits: String = lab.store.conn.query_row(sql, [moves], |row| row.get(0)).unwrap();
    assert!(waits.contains("haiku"), "its model waits with it: {waits}");
    assert_eq!((claude_next(&lab.store, moves, false).unwrap(), given(&lab)), (None, 0));
    fs::rename(root.join("rows"), work.folder.join("rows")).unwrap();
    assert_eq!((given(&lab), lab.last(moves).as_str()), (0, "waiting"));
    fs::remove_file(work.folder.join("rows")).unwrap();
    let (account, args) = goes(&mut lab, moves);
    assert!(account == added && args.contains(&format!("projects/shop/{moves}.jsonl")), "{args}");
    assert!(coming(&lab.store).unwrap().is_empty());

    // A copy lies beside it and has the same account.
    lab.look(&root.clone(), &first);
    let copy = fork(&lab.store, &lab.homes, Agent::Claude, &first, "Another way").unwrap();
    assert!(whose(lab.asked("claude")).contains(&usual), "no model is asked for the copy");
    lab.look(&root.clone(), &copy);
    let (account, args) = goes(&mut lab, &copy);
    assert!(account == added && args.contains(&format!("projects/shop/{copy}.jsonl")), "{args}");

    // The yes was for the organization that was signed in then.
    end_ours();
    fs::write(work.folder.join("org"), "org-other").unwrap();
    enqueue(&lab.store, &copy, "Go on").unwrap();
    assert_eq!(deliver(&lab.store, &lab.homes, Agent::Claude).unwrap(), 0);
    let live = live_sessions(&lab.store, &lab.homes, Agent::Claude).unwrap();
    assert!(live.iter().any(|live| live.session == copy && live.needs_you.is_some()), "it asks first");

    go_on(&lab, None, "Back").unwrap();
    lab.asked("claude");
    deliver(&lab.store, &lab.homes, Agent::Claude).unwrap();
    let back = lab.asked("claude").into_iter().filter(|row| row["args"][0] == "-p").collect::<Vec<_>>();
    assert_eq!(whose(back.clone()), [usual]);
    assert!(back[0]["args"].to_string().contains(json!(["--resume", first]).to_string().trim_matches(['[', ']'])));

    let lacks = |of: &Path, name: &str| {
        fs::write(of.join(name), "Write short").unwrap();
        lacks_instructions(&root, &work.folder)
    };
    assert_eq!(
        [lacks(&root, "README.md"), lacks(&root, "CLAUDE.md"), lacks(&work.folder, "CLAUDE.md")],
        [false, true, false]
    );

    let listed = |own: Option<&Path>| models(&lab.homes, Agent::Codex, own).unwrap()[0].id.clone();
    assert_eq!([listed(None), listed(Some(&codex.folder)), listed(None)], ["gpt-usual", "gpt-work", "gpt-usual"]);
    lab.asked("codex");
    start_in(&lab.store, &lab.homes, Agent::Codex, &project, Some(&codex), "Third", &Choice::default()).unwrap();
    assert!(whose(lab.asked("codex")).iter().all(|start| *start == added));
    start_in(&lab.store, &lab.homes, Agent::Codex, &project, None, "Fourth", &Choice::default()).unwrap();
    assert!(whose(lab.asked("codex")).iter().all(|start| *start == usual));

    fs::write(work.folder.join("signed-out"), "").unwrap();
    assert!(signed_in(Agent::Claude, None).unwrap() && !signed_in(Agent::Claude, Some(&work.folder)).unwrap());
    let is = |name: &str, email: &str| Some(Who { name: name.into(), email: email.into() });
    assert_eq!(who(&lab.homes, Agent::Claude, Some(&work.folder)).unwrap(), None);
    assert_eq!(who(&lab.homes, Agent::Codex, Some(&codex.folder)).unwrap(), is("", "ana@shop.test"));
    lab.asked("claude");
    let left = usage(Agent::Claude, Some(&work.folder)).unwrap();
    assert_eq!(left["rate_limits"]["five_hour"]["utilization"], 2);
    assert_eq!(whose(lab.asked("claude")), [added], "asked with its own folder");
    assert_eq!(usage(Agent::Codex, Some(&codex.folder)).unwrap()["rateLimits"]["primary"]["usedPercent"], 7);
    for (noted, name) in [("ana@home.test", "Ana Lee"), ("ben@home.test", "")] {
        let known = json!({ "oauthAccount": { "emailAddress": noted, "fullName": "Ana Lee" } });
        fs::write(root.join(".claude.json"), known.to_string()).unwrap();
        assert_eq!(
            who(&lab.homes, Agent::Claude, None).unwrap(),
            is(name, "ana@home.test"),
            "a name counts only with its address"
        );
    }

    let others = || OTHERS.map(|(agent, _)| who(&lab.homes, agent, None).unwrap());
    let (none, ana) = ("", "ana@shop.test");
    assert_eq!(
        others(),
        [
            is("OpenCode", none),
            is("ana-lee", none),
            is("Ana Lee", ana),
            is("Ana Lee", ana),
            is("Builder ID", ana),
            is(none, none)
        ]
    );
    fs::write(root.join("signed-out"), "").unwrap();
    assert_eq!(others(), [const { None }; 6]);
    fs::remove_file(root.join("signed-out")).unwrap();

    end_ours();
    remove(&data, &work.id).unwrap();
    lab.asked("claude");
    enqueue(&lab.store, &second, "Once more").unwrap();
    assert_eq!(deliver(&lab.store, &lab.homes, Agent::Claude).unwrap(), 0);
    assert_eq!(lab.last(&second), "failed: The account of this session was removed from AgentMind.");
    assert!(whose(lab.asked("claude")).iter().all(|start| *start == usual));
    let read = lab.store.read(&format!("session:{second}"), None, "", "agentmind").unwrap();
    assert!(read.contains("Second"), "{read}");

    let mut holds = Vec::new();
    find(&root, &mut holds);
    let logins =
        [root.join(".credentials.json"), work.folder.join(".credentials.json"), codex.folder.join("auth.json")];
    holds.retain(|file| !logins.contains(file));
    assert!(holds.is_empty(), "a login got into {holds:?}");
    drop(lab); // Windows does not delete an open file.
    fs::remove_dir_all(&root).unwrap();
}

/// The files that hold a login. The stand-ins themselves have the word too.
fn find(folder: &Path, holds: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap().flatten().map(|entry| entry.path()) {
        if entry.is_dir() {
            if !entry.ends_with("bin") {
                find(&entry, holds);
            }
        } else if fs::read(&entry).unwrap().windows(LOGIN.len()).any(|part| part == LOGIN.as_bytes()) {
            holds.push(entry);
        }
    }
}
