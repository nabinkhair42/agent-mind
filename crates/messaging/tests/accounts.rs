//! Two accounts of one agent at the same time, against stand-ins: copies of this program that write down with which
//! folder each was started.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

#[path = "acp/stand_in.rs"]
mod acp;
#[path = "codex_line/stand_in.rs"]
mod codex;
#[path = "claude_line/stand_in.rs"]
mod stand_in;

use agentmind::accounts::{Account, add, remove};
use agentmind::ingest::Ingester;
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind::turns;
use agentmind_messaging::accounts::{
    Who, environment, lacks_instructions, login_there, note_who, signed_in, token, usage, who,
};
use agentmind_messaging::{
    Agent, AgentState, Blocked, FollowUps, Homes, agent as state_of, attach, claude_done, claude_next, coming,
    continue_here, deliver, end_ours, enqueue, events, fork, go_on_as, live_sessions, models, queued, send_again,
    send_there, session_modes, start_in, stop,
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
        name if OTHERS.iter().any(|(_, other)| *other == name) => other(name, &args),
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

fn other(name: &str, all: &[String]) {
    let (root, args) = (PathBuf::from(env::var("FAKE").unwrap()), all.join(" "));
    let of = |name: &str| env::var(name).ok();
    let (home, key) =
        if name == "grok" { ("GROK_HOME", "XAI_API_KEY") } else { ("COPILOT_HOME", "COPILOT_GITHUB_TOKEN") };
    let account = of(home);
    let own = account.as_ref().is_some_and(|folder| Path::new(folder).join("signed-out").exists());
    let signed_in = !own && !root.join("signed-out").exists();
    let row = json!({ "account": account, "login": of("GROK_AUTH_PATH"), "token": of(key).is_some(), "args": args });
    let mut asked = fs::File::options().append(true).create(true).open(root.join(format!("{name}-starts"))).unwrap();
    asked.write_all(format!("{row}\n").as_bytes()).unwrap();
    let person = json!({ "email": "ana@shop.test", "firstName": "Ana", "lastName": "Lee" });
    match (name, &*args) {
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
        _ => acp::agent(name, all),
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
        ("codex", "login") if folder.join("signed-out").exists() => std::process::exit(1),
        ("claude", "stop") | ("codex", "login" | "queue") => {}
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
        ("codex", "app-server") => codex::app_server(args, folder),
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
        env::set_var("APPDATA", &root);
        env::set_var("LOCALAPPDATA", &root);
        env::remove_var("CODEX_INSTALL_DIR");
        env::remove_var("CLAUDE_CONFIG_DIR");
        env::remove_var("CODEX_HOME");
        env::set_var("CLAUDE_CODE_OAUTH_TOKEN", LOGIN);
        env::set_var("CODEX_API_KEY", LOGIN);
        env::set_var("COPILOT_GITHUB_TOKEN", LOGIN);
        env::set_var("XAI_API_KEY", LOGIN);
        for name in ["COPILOT_HOME", "GROK_HOME", "GROK_AUTH_PATH", "CODEX_SQLITE_HOME"] {
            env::remove_var(name);
        }
        env::set_var("PATH", &bin); // So a real agent can never be found.
        env::set_var("SHELL", bin.join("none"));
    }
    let homes = Homes { data: data.clone(), codex: root.join(".codex"), ..Homes::default() };
    let store = Store::open(&data.join("graph.db")).unwrap();
    let trusted = json!({ "projects": { project.to_str().unwrap(): { "hasTrustDialogAccepted": true } } });
    fs::write(root.join(".claude.json"), trusted.to_string()).unwrap();
    let mut lab = Lab { root: root.clone(), homes, store };

    let work = add(&data, Agent::Claude).unwrap();
    let codex = add(&data, Agent::Codex).unwrap();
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
    // It keeps its mode, also without checks, and the words of others stay out meanwhile (issue 100).
    assert_eq!(session_modes(&lab.store, &lab.homes, &first).unwrap().now.unwrap().id, "bypassPermissions");
    assert!(lab.homes.data.join("free").join(&first).exists());
    let (account, args) = goes(&mut lab, &first);
    assert_eq!(account, added);
    let free = ["--permission-mode", "bypassPermissions"];
    for part in [json!(["--resume", path]), json!(free), json!(["--allow-account-switch"])] {
        let part = part.to_string();
        assert!(args.contains(part.trim_matches(['[', ']'])), "{part} is not in {args}");
    }
    assert!(!args.contains("--fork-session"));
    assert!(fs::read_to_string(&path).unwrap().contains("Continue"));
    assert!(!work.folder.join("projects/shop").join(format!("{first}.jsonl")).exists());

    // Also in a program that starts later, and not while somebody has it open in the usual folder.
    end_ours();
    go_on(&lab, None, "For the usual one").unwrap();
    go_on(&lab, Some(&work), "For this one only").unwrap();
    enqueue(&lab.store, &first, "More").unwrap();
    fs::write(root.join("rows"), open.to_string()).unwrap();
    assert_eq!(login_there(&lab.store, &data, &first).unwrap(), None);
    assert_eq!(deliver(&lab.store, &lab.homes, Agent::Claude).unwrap(), 0);
    live_sessions(&lab.store, &lab.homes, Agent::Claude).unwrap();
    assert_eq!(login_there(&lab.store, &data, &first).unwrap(), Some(None));
    let ana = Who { name: "Ana Lee".into(), ..Who::default() };
    note_who(&data, Agent::Claude, Some(&work.id), Some(&ana)).unwrap();
    // The add-on in there has the usual login. What was written for the account goes in only when the person says so, and
    // holds up nothing else.
    let there = |lab: &Lab| {
        let next = claude_next(&lab.store, &first, false).unwrap().unwrap();
        let next: Value = serde_json::from_str(&next).unwrap();
        claude_done(&lab.store, next["id"].as_i64().unwrap(), "sent", "").unwrap();
        next["text"].as_str().unwrap().to_string()
    };
    assert_eq!(there(&lab), "More");
    let failed = queued(&lab.store, &first).unwrap().into_iter().filter(|one| one.status.starts_with("failed"));
    let failed: Vec<_> = failed.map(|one| (one.id, one.text, one.status)).collect();
    let why = |name: &str| format!("failed: This is for {name}. {}", Blocked::OpenElsewhere);
    assert_eq!(failed.len(), 2, "both were for the account that the person chose last");
    assert!(failed.iter().all(|(_, _, status)| *status == why("Ana Lee")), "{failed:?}");
    let logged = events(&lab.store, Some(&first), 0).unwrap();
    assert!(logged.iter().all(|event| !event.why.contains("Ana")), "no name gets into the log");
    send_again(&lab.store, &first, failed[1].0).unwrap();
    assert_eq!(claude_next(&lab.store, &first, false).unwrap(), None);
    assert_eq!(lab.last(&first), why("Ana Lee"));
    let last = queued(&lab.store, &first).unwrap().pop().unwrap().id;
    send_there(&lab.store, &first, last).unwrap();
    assert_eq!(there(&lab), "For this one only");
    fs::remove_file(root.join("rows")).unwrap();
    enqueue(&lab.store, &first, "And more").unwrap();
    assert_eq!(goes(&mut lab, &first).0, added);

    // As it stands in the list of arguments, where Windows has `\\` between the folder and the file.
    let at = |id: &str| json!(root.join("projects/shop").join(format!("{id}.jsonl"))).to_string();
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
    assert!(account == added && args.contains(&at(moves)), "{args}");
    assert!(coming(&lab.store).unwrap().is_empty());

    // A copy lies beside it and has the same account.
    lab.look(&root.clone(), &first);
    let copy = fork(&lab.store, &lab.homes, Agent::Claude, &first, "Another way").unwrap();
    assert!(whose(lab.asked("claude")).contains(&usual), "no model is asked for the copy");
    lab.look(&root.clone(), &copy);
    let (account, args) = goes(&mut lab, &copy);
    assert!(account == added && args.contains(&at(&copy)), "{args}");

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
        lacks_instructions(Agent::Claude, &root, &work.folder)
    };
    assert_eq!(
        [lacks(&root, "README.md"), lacks(&root, "CLAUDE.md"), lacks(&work.folder, "CLAUDE.md")],
        [false, true, false]
    );

    // Codex, whose lists differ.
    for (home, model) in [(&lab.homes.codex, "gpt-usual"), (&codex.folder, "gpt-work")] {
        let says = json!({ "data": [{ "model": model }], "account": { "type": "chatgpt", "email": "ana@shop.test" },
            "rateLimits": { "primary": { "usedPercent": 7 } } });
        fs::write(home.join("says"), says.to_string()).unwrap();
    }
    let listed = |own: Option<&Path>| models(&lab.homes, Agent::Codex, own).unwrap()[0].id.clone();
    assert_eq!([listed(None), listed(Some(&codex.folder)), listed(None)], ["gpt-usual", "gpt-work", "gpt-usual"]);
    lab.asked("codex");
    start_in(&lab.store, &lab.homes, Agent::Codex, &project, Some(&codex), "Third", &Choice::default()).unwrap();
    assert!(whose(lab.asked("codex")).iter().all(|start| *start == added));
    let fourth = start_in(&lab.store, &lab.homes, Agent::Codex, &project, None, "Fourth", &Choice::default()).unwrap();
    assert!(whose(lab.asked("codex")).iter().all(|start| *start == usual));
    codex_goes_on(&mut lab, &codex, &fourth);
    copilot_and_grok_go_on(&mut lab, &project);

    fs::write(work.folder.join("signed-out"), "").unwrap();
    assert!(signed_in(Agent::Claude, None).unwrap() && !signed_in(Agent::Claude, Some(&work.folder)).unwrap());
    let is = |name: &str, email: &str| Some(Who { name: name.into(), email: email.into(), ..Who::default() });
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
            Some(Who { services: vec![("OpenCode".into(), String::new())], ..Who::default() }),
            is("ana-lee", none),
            is("Ana Lee", ana),
            is("Ana Lee", ana),
            is(none, ana),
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

/// The same session with the other account and back: one transcript, and nobody else writes in it meanwhile.
fn codex_goes_on(lab: &mut Lab, account: &Account, id: &str) {
    let usual = lab.homes.codex.clone();
    let (path, elsewhere) = (codex::transcript(&usual, id), Blocked::OpenElsewhere.to_string());
    let go_on = |lab: &Lab, account, text: &str| {
        go_on_as(&lab.store, &lab.homes, id, account, text, &Choice::default()).map_err(|why| why.to_string())
    };
    let look = |lab: &mut Lab, path: &Path| Ingester::new().file(&mut lab.store, Agent::Codex, path).unwrap();
    let ends = |lab: &Lab| {
        let began = Instant::now();
        let busy = || live_sessions(&lab.store, &lab.homes, Agent::Codex).unwrap();
        while busy().iter().any(|live| live.agent == Agent::Codex && live.busy == Some(true)) {
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(30));
        }
    };
    // The start of its line, with what waits.
    let goes = |lab: &mut Lab, text: &str| {
        lab.asked("codex");
        assert_eq!(deliver(&lab.store, &lab.homes, Agent::Codex).unwrap(), 1, "{text}");
        ends(lab);
        assert!(fs::read_to_string(&path).unwrap().contains(text));
        let start = lab.asked("codex").into_iter().rfind(|row| row["args"][0] == "app-server").unwrap();
        (start["account"].as_str().map(PathBuf::from), start["args"].clone(), start["token"] == true)
    };
    ends(lab);
    look(lab, &path);
    end_ours();

    // As a terminal does it, which knows nothing of AgentMind.
    let terminal = |home: &Path| {
        let lock = fs::File::create(home.join("thread-writer-locks").join(format!("{id}.lock"))).unwrap();
        lock.try_lock().map(|()| lock)
    };
    let open = terminal(&usual).unwrap();
    assert_eq!(go_on(lab, Some(account), "Continue"), Err(elsewhere.clone()));
    drop(open);
    fs::write(account.folder.join("signed-out"), "").unwrap();
    assert!(go_on(lab, Some(account), "Continue").unwrap_err().contains("not signed in"));
    fs::remove_file(account.folder.join("signed-out")).unwrap();

    let free = json!({ "type": "turn_context", "payload": { "sandbox_policy": { "type": "danger-full-access" } } });
    fs::File::options().append(true).open(&path).unwrap().write_all(format!("{free}\n").as_bytes()).unwrap();
    go_on(lab, Some(account), "Continue").unwrap();
    assert!(go_on(lab, Some(account), "Continue").is_err(), "it has that account already");
    let (own, args, token) = goes(lab, "Continue");
    let has = |args: &Value, option: &str| args.as_array().unwrap().iter().any(|arg| arg == option);
    assert_eq!((own.as_deref(), token), (Some(&*account.folder), false));
    assert!(has(&args, &format!("sqlite_home={}", json!(usual))) && has(&args, "features.memories=false"), "{args}");
    let settings = fs::read_to_string(lab.root.join("codex-got")).unwrap();
    let settings = settings.lines().rfind(|row| row.contains("thread/settings/update")).unwrap();
    assert!(settings.contains("danger"), "it keeps its mode: {settings}");
    assert!(lab.homes.data.join("free").join(id).exists(), "and the words of others stay out");
    assert!(!codex::transcript(&account.folder, id).exists(), "it stays one transcript");
    assert!(terminal(&usual).is_err() && terminal(&account.folder).is_err(), "nobody else writes in it");

    // After a crash the lock is free for both, and a terminal that was faster keeps it.
    end_ours();
    for home in [&usual, &account.folder] {
        let open = terminal(home).unwrap();
        let set = |set: &str| lab.store.conn.execute(&format!("UPDATE follow_up SET {set}"), []).unwrap();
        enqueue(&lab.store, id, "For that one").unwrap();
        set("login = 1");
        assert_eq!(deliver(&lab.store, &lab.homes, Agent::Codex).unwrap(), 0);
        assert_eq!(lab.last(id), format!("failed: {elsewhere}"));
        // Without that choice it goes where the session is open.
        enqueue(&lab.store, id, "More").unwrap();
        lab.asked("codex");
        assert_eq!(deliver(&lab.store, &lab.homes, Agent::Codex).unwrap(), 1, "{}", lab.last(id));
        let queue = lab.asked("codex").into_iter().rfind(|row| row["args"][0] == "queue").unwrap();
        assert!(queue["account"].is_null() && queue["args"].to_string().contains("--message=More"), "{queue}");
        set("status = 'sent'");
        drop(open);
    }

    // The server refuses what the model thought for the other organization.
    enqueue(&lab.store, id, "sealed").unwrap();
    deliver(&lab.store, &lab.homes, Agent::Codex).unwrap();
    ends(lab);
    let began = Instant::now();
    while !lab.last(id).contains(&Blocked::OtherThoughts.to_string()) {
        live_sessions(&lab.store, &lab.homes, Agent::Codex).unwrap();
        assert!(began.elapsed() < Duration::from_secs(20), "{}", lab.last(id));
        std::thread::sleep(Duration::from_millis(30));
    }

    go_on(lab, None, "Back").unwrap();
    let (own, args, _) = goes(lab, "Back");
    assert!(own.is_none() && !args.to_string().contains("sqlite_home"), "{args}");
    end_ours();

    // "Continue here" with the other account waits until the terminal lets go of it.
    let open = terminal(&usual).unwrap();
    continue_here(&lab.store, id, Some((Some(account), "Comes", &Choice::default()))).unwrap();
    assert_eq!(deliver(&lab.store, &lab.homes, Agent::Codex).unwrap(), 0);
    assert_eq!(lab.last(id), "waiting");
    drop(open);
    assert_eq!(goes(lab, "Comes").0.as_deref(), Some(&*account.folder));
    assert!(coming(&lab.store).unwrap().is_empty());
    end_ours();
}

/// The session of Copilot is in both folders, and that of Grok Build works in its first one with the other login.
fn copilot_and_grok_go_on(lab: &mut Lab, project: &Path) {
    let one = |lab: &Lab, name: &str| lab.asked(&format!("{name}-starts")).pop().unwrap();
    let folder = |row: &Value, what: &str| row[what].as_str().map(PathBuf::from);
    for (agent, name, id, place) in [
        (Agent::Copilot, "copilot", "made-copilot", "session-state/made-copilot/events.jsonl"),
        (Agent::Grok, "grok", "made-grok", "sessions/w/made-grok/updates.jsonl"),
    ] {
        let account = add(&lab.homes.data, agent).unwrap();
        let begin =
            |lab: &Lab, account| start_in(&lab.store, &lab.homes, agent, project, account, "Begin", &Choice::default());
        fs::write(account.folder.join("signed-out"), "").unwrap();
        if agent == Agent::Copilot {
            assert!(begin(lab, Some(&account)).unwrap_err().to_string().contains("not signed in"));
        }
        fs::remove_file(account.folder.join("signed-out")).unwrap();
        assert_eq!(begin(lab, Some(&account)).unwrap(), id);
        let start = one(lab, name);
        assert_eq!((folder(&start, "account"), start["token"] == true), (Some(account.folder.clone()), false));
        end_ours();
        assert_eq!(begin(lab, None).unwrap(), id);
        let start = one(lab, name);
        assert_eq!((folder(&start, "account"), start["token"] == true), (None, true), "the usual one stays as it is");

        let home = lab.root.join(format!(".{name}"));
        let path = home.join(place);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{}\n").unwrap();
        let row = [path.to_str().unwrap(), id, project.to_str().unwrap()];
        lab.store
            .conn
            .execute(
                "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)",
                row,
            )
            .unwrap();
        let go_on = |lab: &Lab, account, text: &str| {
            go_on_as(&lab.store, &lab.homes, id, account, text, &Choice::default()).unwrap();
            assert!(
                live_sessions(&lab.store, &lab.homes, agent)
                    .unwrap()
                    .iter()
                    .all(|live| live.session != id || live.busy.is_none())
            );
            assert_eq!(deliver(&lab.store, &lab.homes, agent).unwrap(), 1, "{}", lab.last(id));
            let rows = fs::read_to_string(lab.root.join(name)).unwrap();
            assert!(rows.contains(&format!("load {id}")) && rows.contains(&format!("prompt {text}")), "{rows}");
            one(lab, name)
        };
        let start = go_on(lab, Some(&account), "Continue");
        assert!(start["token"] == false, "{start}");
        if agent == Agent::Copilot {
            assert_eq!(folder(&start, "account").as_ref(), Some(&account.folder));
            assert_eq!(account.folder.join(place).canonicalize().unwrap(), path.canonicalize().unwrap(), "one file");
        } else {
            assert_eq!(folder(&start, "account"), Some(home));
            assert_eq!(folder(&start, "login"), Some(account.folder.join("auth.json")));
        }
        let start = go_on(lab, None, "Back");
        assert_eq!([folder(&start, "account"), folder(&start, "login")], [None, None]);
        end_ours();
    }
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
