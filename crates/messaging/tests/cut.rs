//! Goes on from one message of a session, against stand-ins for `claude` and `codex`: copies of this program.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

#[path = "claude_line/stand_in.rs"]
mod line;

use agentmind::ingest::Ingester;
use agentmind::models::Choice;
use agentmind::store::Store;
use agentmind_messaging::{Agent, Homes, edit, end_ours, fork_at, queued};
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::{env, fs};

const CLAUDE: &str = "11111111-0000-4000-8000-000000000001";
const CODEX: &str = "22222222-0000-7000-8000-000000000002";
const COPY: &str = "33333333-0000-7000-8000-000000000003";
/// The first bytes of a PNG, and the same in base64.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nmade up";
const PICTURE: &str = "iVBORw0KGgptYWRlIHVw";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match env::current_exe().unwrap().file_stem().unwrap().to_str().unwrap() {
        name @ ("claude" | "codex") => agent(name, &args),
        _ if args.iter().any(|a| a == "--list") => println!("a_copy_goes_on_from_one_message: test"),
        _ => a_copy_goes_on_from_one_message(),
    }
}

fn rows(path: &Path) -> Vec<Value> {
    fs::read_to_string(path).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn write(path: &Path, rows: &[Value]) {
    fs::write(path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
}

fn agent(name: &str, args: &[String]) {
    let root = PathBuf::from(env::var("FAKE").unwrap());
    let whole = root.join("whole").exists(); // An agent that does not know the place of the cut.
    match (name, args[0].as_str()) {
        ("claude", "--version") => println!("2.1.352 (Claude Code)"),
        ("claude", "plugin") => println!("[]"),
        ("claude", "agents") => println!(r#"[{{"id":"7c5dcf5d","sessionId":"7c5dcf5d-full"}}]"#),
        ("claude", "auth") => {}
        ("claude", "-p") => line::claude(args),
        ("claude", "--safe-mode") => {
            let mut note = String::new();
            std::io::stdin().read_to_string(&mut note).unwrap();
            fs::write(root.join("claude-asked"), json!({ "in": env::current_dir().unwrap(), "args": args, "note": serde_json::from_str::<Value>(&note).unwrap() }).to_string()).unwrap();
            let after = |option: &str| args[args.iter().position(|arg| arg == option).unwrap() + 1].clone();
            let end = args.iter().find_map(|arg| arg.strip_prefix("--resume-session-at=")).unwrap();
            let folder = root.join("claude/projects/shop");
            let mut kept = rows(&folder.join(format!("{}.jsonl", after("--resume"))));
            if !whole {
                kept.truncate(kept.iter().position(|row| row["uuid"] == end).unwrap() + 1);
            }
            write(&folder.join(format!("{}.jsonl", after("--session-id"))), &kept);
        }
        ("codex", "--version") => println!("codex-cli 0.178.0"),
        ("codex", "app-server") => {
            let asked: Vec<Value> = std::io::stdin()
                .lock()
                .lines()
                .take(3)
                .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
                .collect();
            fs::write(root.join("codex-asked"), json!(asked).to_string()).unwrap();
            let params = &asked[2]["params"];
            let folder = root.join("codex/sessions/2026/01/01");
            let mut kept = rows(&folder.join(format!("rollout-2026-01-01T00-00-00-{CODEX}.jsonl")));
            let begins =
                |turn: &Value, kept: &[Value]| kept.iter().position(|row| row["payload"]["turn_id"] == *turn).unwrap();
            if !whole {
                kept.truncate(match &params["beforeTurnId"] {
                    Value::Null => begins(&params["lastTurnId"], &kept) + 3,
                    turn => begins(turn, &kept),
                });
            }
            let copy = folder.join(format!("rollout-2026-01-01T00-00-09-{COPY}.jsonl"));
            write(&copy, &kept);
            println!(
                "{}\n{}",
                json!({ "id": 0, "result": {} }),
                json!({ "id": 1, "result": { "thread": { "id": COPY, "path": copy } } })
            );
            std::io::stdout().flush().unwrap();
        }
        other => panic!("{other:?}"),
    }
}

fn a_copy_goes_on_from_one_message() {
    let root = env::temp_dir().join(format!("agentmind-cut-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (bin, project, claude, codex) = (
        root.join("bin"),
        root.join("shop"),
        root.join("claude/projects/shop"),
        root.join("codex/sessions/2026/01/01"),
    );
    for dir in [&bin, &project, &claude, &codex] {
        fs::create_dir_all(dir).unwrap();
    }
    for name in ["claude", "codex"] {
        fs::copy(env::current_exe().unwrap(), bin.join(format!("{name}{}", env::consts::EXE_SUFFIX))).unwrap();
    }
    // SAFETY: this is the only test in this program and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        env::set_var("FAKE", &root);
        env::set_var("CLAUDE_CONFIG_DIR", &root);
        env::set_var("SHELL", "/nowhere"); // Never the person's, which knows the real agents.
        env::set_var("PATH", &bin);
    }
    let at = |second: u32| format!("2026-01-01T00:00:{second:02}.000Z");
    let row = |n: u32, who: &str, content: Value| {
        json!({ "type": who, "uuid": format!("row-{n}"), "parentUuid": (n > 1).then(|| format!("row-{}", n - 1)), "timestamp": at(n),
          "cwd": project, "permissionMode": (who == "user").then_some("acceptEdits"), "message": { "content": content } })
    };
    let picture = json!({ "type": "image", "source": { "type": "base64", "data": PICTURE } });
    let transcript = claude.join(format!("{CLAUDE}.jsonl"));
    let text = |text: &str| json!([{ "type": "text", "text": text }]);
    write(
        &transcript,
        &[
            row(1, "user", json!("One")),
            row(2, "assistant", text("First.")),
            row(3, "user", json!([{ "type": "text", "text": "Two" }, picture])),
            row(4, "assistant", text("Second.")),
        ],
    );
    let turn = |n: u32, ask: &str, answer: &str| {
        let said = |role: &str, text: &str| json!({ "type": "message", "role": role, "content": [{ "text": text }] });
        let begins = json!({ "type": "event_msg", "timestamp": at(n), "payload": { "type": "task_started", "turn_id": format!("turn-{n}") } });
        [
            begins,
            json!({ "type": "response_item", "timestamp": at(n + 1), "payload": said("user", ask) }),
            json!({ "type": "response_item", "timestamp": at(n + 2), "payload": said("assistant", answer) }),
        ]
    };
    let thread = codex.join(format!("rollout-2026-01-01T00-00-00-{CODEX}.jsonl"));
    let mut all =
        vec![json!({ "type": "session_meta", "timestamp": at(0), "payload": { "id": CODEX, "cwd": project } })];
    all.extend([turn(10, "One", "First."), turn(20, "Two", "Second.")].concat());
    all.push(json!({ "type": "response_item", "timestamp": at(23), "payload": { "type": "message", "role": "user", "content": [{ "text": "And this" }] } }));
    write(&thread, &all);

    let mut store = Store::open(&root.join("graph.db")).unwrap();
    let mut ingester = Ingester::new();
    ingester.file(&mut store, Agent::Claude, &transcript).unwrap();
    ingester.file(&mut store, Agent::Codex, &thread).unwrap();
    let key = |session: &str, body: &str| -> String {
        let sql = "SELECT substr(src, length('message:' || ?1 || ':') + 1) FROM edge JOIN node ON id = src WHERE dst = 'session:' || ?1 AND rel = 'said_in' AND body = ?2";
        store.conn.query_row(sql, [session, body], |r| r.get(0)).unwrap()
    };
    let said = |session: &str| -> Vec<String> {
        let sql = "SELECT n.body FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' ORDER BY e.at";
        store.conn.prepare(sql).unwrap().query_map([session], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    let homes = Homes {
        data: root.clone(),
        codex: root.join("codex"),
        opencode: root.join("opencode"),
        vscode: root.join("vscode"),
    };
    let read = |name: &str| -> Value { serde_json::from_str(&fs::read_to_string(root.join(name)).unwrap()).unwrap() };
    let none = Choice::default();
    let waits = |copy: &str| queued(&store, copy).unwrap()[0].text.clone();
    let files = || fs::read_dir(&claude).unwrap().count();
    let before = fs::read(&transcript).unwrap();

    // Claude Code: up to and with an answer.
    let copy = fork_at(&store, &homes, CLAUDE, &key(CLAUDE, "First."), "Go on").unwrap();
    let asked = read("claude-asked");
    assert_eq!(asked["in"], json!(project.canonicalize().unwrap()));
    let wanted =
        ["--safe-mode", "-p", "--resume", CLAUDE, "--resume-session-at=row-2", "--fork-session", "--session-id", &copy];
    let rest = [
        "--permission-mode",
        "acceptEdits",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
    ];
    assert_eq!(asked["args"], json!([&wanted[..], &rest[..]].concat()));
    assert_eq!(
        (&asked["note"]["isSynthetic"], &asked["note"]["shouldQuery"]),
        (&json!(true), &json!(false)),
        "no model is asked"
    );
    assert_eq!(
        (said(&copy), waits(&copy)),
        (vec!["One".to_string(), "First.".into()], "Go on".into()),
        "it is in the graph at once"
    );

    // An edit leaves the message out, and its picture comes along.
    let chosen = Choice::new(Some("opus"), None);
    let copy = edit(&store, &homes, CLAUDE, &key(CLAUDE, "[Picture]\nTwo"), "Two, better", &chosen).unwrap();
    assert_eq!(read("claude-asked")["args"][4], "--resume-session-at=row-2");
    assert_eq!(said(&copy), ["One", "First."]);
    let (words, copies) = agentmind::pictures::taken(&waits(&copy));
    assert_eq!((words.as_str(), fs::read(&copies[0]).unwrap()), ("Two, better", PNG.to_vec()));
    let model: String =
        store.conn.query_row("SELECT choice FROM follow_up WHERE session = ?1", [&copy], |r| r.get(0)).unwrap();
    assert_eq!(Choice::from_body(&model), chosen);
    // Nothing stands before the first one, so a new session begins.
    fs::write(
        root.join(".claude.json"),
        json!({ "projects": { project.to_str().unwrap(): { "hasTrustDialogAccepted": true } } }).to_string(),
    )
    .unwrap();
    let new = edit(&store, &homes, CLAUDE, &key(CLAUDE, "One"), "One, better", &none).unwrap();
    assert!(![CLAUDE, &copy].contains(&&*new) && read("started")["args"].as_array().unwrap().contains(&json!(new)));
    assert_eq!(read("said"), "One, better");
    end_ours();

    // Codex cuts at a turn.
    assert_eq!(fork_at(&store, &homes, CODEX, &key(CODEX, "First."), "Go on").unwrap(), COPY);
    let asked = read("codex-asked");
    assert_eq!(
        (&asked[0]["params"]["capabilities"]["experimentalApi"], &asked[2]["method"]),
        (&json!(true), &json!("thread/fork"))
    );
    assert_eq!(asked[2]["params"], json!({ "threadId": CODEX, "lastTurnId": "turn-10", "excludeTurns": true }));
    assert_eq!((said(COPY), waits(COPY)), (vec!["One".to_string(), "First.".into()], "Go on".into()));
    edit(&store, &homes, CODEX, &key(CODEX, "Two"), "Two, better", &none).unwrap();
    assert_eq!(
        read("codex-asked")[2]["params"],
        json!({ "threadId": CODEX, "beforeTurnId": "turn-20", "excludeTurns": true })
    );

    // Nothing is asked for any of these.
    fs::remove_file(root.join("codex-asked")).unwrap();
    let there = files();
    let refused = |done: Result<String, agentmind_messaging::Error>| done.unwrap_err().to_string();
    assert!(
        refused(edit(&store, &homes, CODEX, &key(CODEX, "And this"), "Better", &none))
            .contains("a turn that was running")
    );
    assert!(refused(fork_at(&store, &homes, CODEX, &key(CODEX, "Two"), "Go on")).contains("after an answer"));
    assert!(
        refused(edit(&store, &homes, CLAUDE, &key(CLAUDE, "First."), "Better", &none))
            .contains("Only a message of yours")
    );
    assert!(
        refused(edit(&store, &homes, CLAUDE, &key(CLAUDE, "One"), "/clear", &none)).contains("cannot start with /")
    );
    for odd in ["0", "--x", "../x", "999.0"] {
        assert!(refused(fork_at(&store, &homes, CLAUDE, odd, "Go on")).contains("no longer has"));
    }
    assert!(refused(fork_at(&store, &homes, "--x", "0.0", "Go on")).contains("not on this computer"));
    assert!(!root.join("codex-asked").exists() && files() == there);

    // An agent that copies everything is found out, and nothing goes on.
    fs::write(root.join("whole"), "").unwrap();
    assert!(refused(fork_at(&store, &homes, CLAUDE, &key(CLAUDE, "First."), "Go on")).contains("Update it"));
    assert_eq!(files(), there, "its copy is gone again");
    assert!(refused(edit(&store, &homes, CODEX, &key(CODEX, "Two"), "Better", &none)).contains("Update it"));
    assert_eq!(fs::read(&transcript).unwrap(), before);

    // An id in a transcript that would be an option, and a transcript that was written anew.
    let mut odd = rows(&transcript);
    odd[1]["uuid"] = json!("--dangerously-skip-permissions");
    write(&transcript, &odd);
    let same = |body: &str| refused(fork_at(&store, &homes, CLAUDE, &key(CLAUDE, body), "Go on"));
    assert!(same("First.").contains("no longer has") && same("Second.").contains("no longer has"));
    drop(store);
    fs::remove_dir_all(root).unwrap();
}
