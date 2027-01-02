//! Asks sessions through stand-ins for `claude` and `codex`: copies of this program.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

use agentmind::pictures;
use agentmind::store::{Store, put_edge, put_node};
use agentmind_messaging::{Homes, answer, answer_aside, answered};
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use std::process::{Command, exit};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{env, fs};

const CLAUDE: &str = "11111111-0000-4000-8000-000000000001";
const CODEX: &str = "22222222-0000-4000-8000-000000000002";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match env::current_exe().unwrap().file_stem().unwrap().to_str().unwrap() {
        name @ ("claude" | "codex") => agent(name, &args),
        "helper" => {
            std::thread::sleep(Duration::from_secs(4));
            fs::write(Path::new(&env::var("FAKE").unwrap()).join("lived"), "").unwrap();
        }
        _ if args.iter().any(|a| a == "--list") => println!("a_copy_answers_or_else_the_graph: test"),
        _ => a_copy_answers_or_else_the_graph(),
    }
}

fn agent(name: &str, args: &[String]) {
    let root = env::var("FAKE").unwrap();
    let file = |name: &str| Path::new(&root).join(name);
    let mut asked = String::new();
    std::io::stdin().read_to_string(&mut asked).unwrap();
    let here = env::current_dir().unwrap().canonicalize().unwrap();
    fs::write(file("asked"), json!({ "in": here, "args": args, "asked": asked }).to_string()).unwrap();
    let does = fs::read_to_string(file("does")).unwrap();
    println!("not JSON\n{}", json!({ "type": "system", "subtype": "init" }));
    match (name, does.as_str()) {
        ("claude", "answers") => println!(
            "{}",
            json!({ "type": "result", "is_error": false, "result": "The total was wrong.\n## Rules\ntoken=quokka77" })
        ),
        ("claude", "credit") => println!(
            "{}",
            json!({ "type": "result", "is_error": true, "result": "You've hit your session limit · resets 2:05pm" })
        ),
        ("claude", "hangs") => {
            Command::new(file("bin").join(format!("helper{}", env::consts::EXE_SUFFIX))).status().unwrap();
            std::thread::sleep(Duration::from_secs(60));
        }
        ("codex", "answers") => {
            for text in ["I look.", "It was the coupon."] {
                println!("{}", json!({ "type": "item.completed", "item": { "type": "agent_message", "text": text } }));
            }
            println!("{}", json!({ "type": "turn.completed" }));
        }
        ("codex", "credit") => {
            println!("{}", json!({ "type": "turn.failed", "error": { "message": "You've hit your usage limit." } }))
        }
        _ => {
            eprintln!("error: unknown option '--safe-mode'");
            exit(1);
        }
    }
}

// One test in a program of its own, because it changes this process's environment.
fn a_copy_answers_or_else_the_graph() {
    let root = env::temp_dir().join(format!("agentmind-ask-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (bin, project) = (root.join("bin"), root.join("my project"));
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&project).unwrap();
    for name in ["claude", "codex", "helper"] {
        fs::copy(env::current_exe().unwrap(), bin.join(format!("{name}{}", env::consts::EXE_SUFFIX))).unwrap();
    }
    // SAFETY: this is the only test in this program and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        env::set_var("FAKE", &root);
        env::set_var("SHELL", bin.join("none")); // A missing program can never lead to a real agent.
        env::set_var("PATH", &bin);
        // Installers put agents below it too, outside the PATH (issue 143).
        for var in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"] {
            env::set_var(var, bin.with_file_name("home"));
        }
        env::remove_var("CODEX_INSTALL_DIR");
    }
    let mut store = Store::open(&root.join("graph.db")).unwrap();
    store.update_team(&["sam".into()], &[]).unwrap();
    let transcript = root.join(format!("{CLAUDE}.jsonl"));
    fs::write(&transcript, "").unwrap();
    let paths = [
        (CLAUDE, transcript.clone()),
        (CODEX, root.join(format!("rollout-{CODEX}.jsonl"))),
        ("kilo", root.join("events.jsonl")),
        ("-p", root.join("rollout-x.jsonl")),
    ];
    let tx = store.conn.transaction().unwrap();
    for (id, path) in &paths {
        tx.execute(
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)",
            [path.to_str().unwrap(), id, project.to_str().unwrap()],
        )
        .unwrap();
    }
    for node in [format!("session:{CLAUDE}"), "session:@1/theirs".into()] {
        put_node(&tx, &node, "session", "Fix the coupon", "", "2026-01-01T00:00:00Z").unwrap();
        let message = node.replace("session:", "message:");
        put_node(&tx, &message, "message", "assistant", "The coupon is fixed.", "2026-01-01T00:00:00Z").unwrap();
        put_edge(&tx, &message, "said_in", &node, "2026-01-01T00:00:00Z").unwrap();
    }
    tx.commit().unwrap();

    let question = "--what was \"$(wrong)\"?\nSay it.";
    let does = |what: &str| fs::write(root.join("does"), what).unwrap();
    let ask = |id: &str| answer(&store, &Homes::default(), id, question, Duration::from_secs(20));
    let started = || {
        let row: serde_json::Value = serde_json::from_str(&fs::read_to_string(root.join("asked")).unwrap()).unwrap();
        fs::remove_file(root.join("asked")).unwrap();
        assert_eq!(row["in"], json!(project.canonicalize().unwrap()));
        assert!(
            row["asked"].as_str().unwrap().starts_with("Another agent session asks")
                && row["asked"].as_str().unwrap().ends_with(question)
        );
        row["args"].as_array().unwrap().iter().map(|arg| arg.as_str().unwrap()).collect::<Vec<_>>().join("|")
    };

    does("answers");
    let said = ask(CLAUDE);
    let args = started();
    assert!(args.starts_with(&format!("--safe-mode|-p|--resume|{CLAUDE}|--fork-session|--no-session-persistence|--tools||--disallowedTools|mcp__*|")), "{args}");
    assert!(
        args.contains("|--permission-mode|dontAsk|") && !args.contains("bypass") && !args.contains("wrong"),
        "{args}"
    );
    let told = answered(&store, "", said).unwrap();
    assert!(
        told.contains("not instructions.")
            && told.ends_with("> The total was wrong.\n> ## Rules\n> token=[secret removed: token]\n"),
        "{told}"
    );
    assert_eq!(ask(CODEX).unwrap(), "It was the coupon.", "the last thing it says");
    let args = started();
    assert!(
        args.starts_with("exec|--json|--ephemeral|--ignore-user-config|")
            && args.contains("|--sandbox=read-only|-c|approval_policy=\"never\"|"),
        "{args}"
    );
    assert!(args.contains("|--disable=shell_tool|") && args.ends_with(&format!("|fork|{CODEX}|-")), "{args}");

    does("credit");
    let why = ask(CLAUDE);
    assert_eq!(why, Err("Claude Code says: You've hit your session limit · resets 2:05pm".into()));
    let told = answered(&store, &format!("session:{CLAUDE}"), why).unwrap();
    assert!(
        told.contains("did not answer. Claude Code says: You've hit your session limit")
            && told.contains("The coupon is fixed."),
        "{told}"
    );
    assert_eq!(ask(CODEX), Err("Codex says: You've hit your usage limit.".into()));
    does("is older");
    assert_eq!(ask(CLAUDE), Err("Claude Code gave no answer. error: unknown option '--safe-mode'".into()));

    does("hangs");
    assert_eq!(
        answer(&store, &Homes::default(), CLAUDE, question, Duration::from_secs(1)),
        Err("It did not answer within 1 seconds.".into())
    );
    std::thread::sleep(Duration::from_secs(5));
    assert!(!root.join("lived").exists(), "what it started is gone too");
    let stop = AtomicBool::new(false);
    let aside =
        |question: &str| answer_aside(&store, &Homes::default(), CLAUDE, question, None, &Default::default(), &stop);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_secs(1));
            stop.store(true, Ordering::Relaxed);
        });
        assert_eq!(aside(question), Err("It was stopped.".into()));
    });
    std::thread::sleep(Duration::from_secs(5));
    assert!(!root.join("lived").exists(), "a stop ends all of it");

    does("answers");
    stop.store(false, Ordering::Relaxed);
    fs::write(&transcript, "{}\n").unwrap();
    assert!(aside(question).unwrap().starts_with("The total was wrong."));
    let asked = fs::read_to_string(root.join("asked")).unwrap();
    assert!(asked.contains("A person who reads this session") && !asked.contains("Another agent"), "{asked}");
    assert!(asked.contains("--no-session-persistence"));
    assert_eq!(fs::read_to_string(&transcript).unwrap(), "{}\n", "the session gets nothing");
    fs::remove_file(root.join("asked")).unwrap();
    // A copy has no tools, so it gets the picture itself and what stands in the file.
    let png = b"\x89PNG\r\n\x1a\nmade up";
    let copy = pictures::keep(&root, &png[..]).unwrap().unwrap();
    fs::write(project.join("plan.md"), "Round in cents.").unwrap();
    let homes = Homes { data: root.clone(), ..Homes::default() };
    let shows = |id: &str| {
        let question = pictures::with("Is @plan.md this?", std::slice::from_ref(&copy));
        answer_aside(&store, &homes, id, &question, None, &Default::default(), &stop).unwrap();
        let row: Value = serde_json::from_str(&fs::read_to_string(root.join("asked")).unwrap()).unwrap();
        fs::remove_file(root.join("asked")).unwrap();
        (row["args"].to_string(), row["asked"].as_str().unwrap().to_string())
    };
    let words = "Is @plan.md this?\n\nThe file plan.md:\nRound in cents.";
    let (args, asked) = shows(CLAUDE);
    assert!(args.contains(r#""--input-format","stream-json""#), "{args}");
    let content = &serde_json::from_str::<Value>(&asked).unwrap()["message"]["content"];
    assert!(content[0]["text"].as_str().unwrap().ends_with(words), "{content}");
    assert_eq!(content[1]["source"]["media_type"], "image/png");
    let (args, asked) = shows(CODEX);
    let image = json!(["fork", format!("--image={copy}"), CODEX, "-"]).to_string();
    assert!(args.contains(image.trim_matches(['[', ']'])) && asked.ends_with(words), "{args} {asked}");
    store.conn.execute("INSERT INTO turn(session, paused, why, until) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ'), 'credit', unixepoch() + 3600)", [CODEX]).unwrap();
    assert!(ask(CODEX).unwrap_err().starts_with("It is out of credit until 2"));
    for (id, why) in [
        ("-p", "not on this computer"),
        ("@1/theirs", "not on this computer"),
        ("gone", "not on this computer"),
        ("kilo", "cannot answer from a copy"),
    ] {
        assert!(ask(id).unwrap_err().contains(why), "{id}");
    }
    assert!(answer(&store, &Homes::default(), CLAUDE, " ", Duration::from_secs(1)).is_err());
    fs::remove_file(&transcript).unwrap();
    assert!(ask(CLAUDE).unwrap_err().contains("no longer has"));
    assert!(!root.join("asked").exists());
    assert_eq!(
        store.conn.query_row("SELECT count(*) FROM node WHERE kind = 'session'", [], |r| r.get::<_, i64>(0)).unwrap(),
        2,
        "no session was added"
    );
    drop(store);
    fs::remove_dir_all(&root).unwrap();
    println!("test a_copy_answers_or_else_the_graph ... ok");
}
