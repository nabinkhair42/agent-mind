//! Two accounts of one agent at the same time, against stand-ins: copies of this program that write down with which folder each
//! was started.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

#[path = "codex_line/stand_in.rs"]
mod codex;
#[path = "claude_line/stand_in.rs"]
mod stand_in;

use agentmind::accounts::{add, remove};
use agentmind::ingest::Ingester;
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind_messaging::accounts::{Who, environment, signed_in, token, usage, who};
use agentmind_messaging::{
    Agent, AgentState, FollowUps, Homes, agent as state_of, attach, copy_to, deliver, end_ours, enqueue, live_sessions,
    models, queued, start_in, stop,
};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs};

/// What stands in every login file here. It must never get anywhere else.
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

/// Those that have one account, with their programs.
const OTHERS: [(Agent, &str); 6] = [
    (Agent::OpenCode, "opencode"),
    (Agent::Copilot, "copilot"),
    (Agent::Cursor, "cursor-agent"),
    (Agent::Grok, "grok"),
    (Agent::Kiro, "kiro-cli"),
    (Agent::Antigravity, "agy"),
];

/// Says whose login it has, until somebody signs out.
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

/// Each stand-in notes its account, whether it got a login by the environment, and what it was asked.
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
        ("claude", "auth") => println!("{}", json!({ "loggedIn": true, "email": "ana@home.test" })),
        ("claude", "agents") => println!("{}", fs::read_to_string(folder.join("rows")).unwrap_or("[]".into())),
        ("claude", "stop") | ("codex", "login") => {}
        ("claude", "-p") => stand_in::claude(args),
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
    /// How often this agent was started since the last time, and with which account each time.
    fn asked(&self, agent: &str) -> Vec<Value> {
        let rows = fs::read_to_string(self.root.join(agent)).unwrap_or_default();
        let _ = fs::remove_file(self.root.join(agent));
        rows.lines().map(|row| serde_json::from_str(row).unwrap()).collect()
    }

    /// Reads the transcript of a session once it is there.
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

    // Each takes a second with the real program, so nobody waits for one after the other.
    let missing = AgentState::Found { version: "2.1.358".into(), follow_ups: FollowUps::ModMissing };
    assert_eq!(state_of(&data, Agent::Claude, false), missing);
    lab.asked("claude");

    // Of each start: whose it was, and whether the token of the environment came along.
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

    // Two programs at the same time.
    let first = begin(&lab, None, "First");
    assert!(whose(lab.asked("claude")).iter().all(|start| *start == usual));
    let second = begin(&lab, Some(&work), "Second");
    assert!(whose(lab.asked("claude")).iter().all(|start| *start == added));
    let live = live_sessions(&lab.store, &lab.homes, Agent::Claude).unwrap();
    assert!([&first, &second].iter().all(|id| live.iter().any(|live| live.session == **id)), "{live:?}");
    lab.look(&root.clone(), &first);
    lab.look(&work.folder, &second);
    [&first, &second].iter().for_each(|id| lab.rests(id));

    // After AgentMind ended, each goes on with its own account.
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

    // What each lists is asked for each, and one in the background is stopped where it runs.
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

    // A copy for the other account gets the whole transcript by its path, and the session itself stays.
    let copy = copy_to(&lab.store, &lab.homes, &first, Some(&work), "Continue").unwrap();
    let starts = lab.asked("claude");
    assert!(whose(starts.clone()).iter().all(|start| *start == added));
    let args = starts.iter().find(|row| row["args"][0] == "-p").unwrap()["args"].to_string();
    let path = root.join("projects/shop").join(format!("{first}.jsonl"));
    for part in [json!("--resume"), json!(path), json!("--fork-session"), json!(copy)] {
        assert!(args.contains(&part.to_string()), "{part} is not in {args}");
    }
    assert!(!args.contains("--allow-account-switch"));
    lab.look(&work.folder, &copy);
    assert!(copy_to(&lab.store, &lab.homes, &copy, Some(&work), "Continue").is_err(), "it has that account already");

    // Codex, whose lists differ.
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

    // Nothing of a removed account goes to another one, and its sessions can still be read.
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
