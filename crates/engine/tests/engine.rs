//! The whole engine, with stand-in agents and made-up transcripts.
#![cfg(unix)]

use agentmind_engine::Folders;
use agentmind_engine::app::{App, Compare};
use agentmind_engine::graph::{Place, Session, State};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

const CLAUDE: &str = r#"#!/bin/sh
[ ! -e "$FAKE/hang" ] || exec sleep 60
case "$1" in
plugin) echo '[]' ;;
agents) cat "$FAKE/claude-agents" ;;
esac
"#;

const CODEX: &str = r#"#!/bin/sh
[ ! -e "$FAKE/refuse" ] || { echo "made-up reason" >&2; exit 1; }
printf '%s|' "$@" >> "$FAKE/codex-got"
"#;

type Find<'a> = &'a dyn Fn(&str) -> Option<Arc<Session>>;

const ASKS: &str = "11111111-1111-1111-1111-111111111111";
const OPEN: &str = "22222222-2222-2222-2222-222222222222";

// One test, because it changes this process's environment.
#[test]
fn a_transcript_becomes_a_session_that_takes_follow_ups() {
    let root = std::env::temp_dir().join(format!("agentmind-engine-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let folders = Folders { data: root.join("data"), claude: root.join("claude"), codex: root.join("codex") };
    let (bin, shop, day) = (root.join("bin"), root.join("shop"), folders.codex.join("sessions/2026/01/02"));
    let (locks, project) = (folders.codex.join("thread-writer-locks"), folders.claude.join("projects/shop"));
    for dir in [&bin, &shop, &day, &locks, &project, &folders.data] {
        fs::create_dir_all(dir).unwrap();
    }
    // The stand-in shell keeps a missing program from leading to a real agent.
    let shell = format!("#!/bin/sh\nprintf '\\n%s' '{}:/usr/bin:/bin'\n", bin.display());
    for (name, script) in [("claude", CLAUDE), ("codex", CODEX), ("shell", &shell)] {
        fs::write(bin.join(name), script).unwrap();
        fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    // SAFETY: this is the only test in this program and no thread is running yet.
    unsafe {
        std::env::set_var("FAKE", &root);
        std::env::set_var("SHELL", bin.join("shell"));
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    }
    for args in ["init -q", "-c user.name=a -c user.email=a -c commit.gpgsign=false commit -q --allow-empty -m start"] {
        assert!(Command::new("git").args(args.split(' ')).current_dir(&shop).status().unwrap().success());
    }
    fs::write(shop.join("cart.rs"), "let cents = 0;\n").unwrap();

    let cwd = shop.to_str().unwrap();
    fs::write(
        project.join(format!("{ASKS}.jsonl")),
        format!(
            r#"{{"type":"user","timestamp":"2026-01-02T03:04:05Z","cwd":"{cwd}","message":{{"content":"Add coupons with password=zebrafish1"}}}}
{{"type":"assistant","timestamp":"2026-01-02T03:05:05Z","message":{{"content":[{{"type":"tool_use","id":"e","name":"Edit","input":{{"file_path":"{cwd}/cart.rs"}}}}]}}}}
"#
        ),
    )
    .unwrap();
    let rollout = day.join(format!("rollout-2026-01-02T03-04-05-{OPEN}.jsonl"));
    let said = |time: &str, text: &str| {
        let content = format!(r#"[{{"text":"{text}"}}]"#);
        format!(r#"{{"type":"response_item","timestamp":"2026-01-02T{time}Z","payload":{{"type":"message","role":"user","content":{content}}}}}"#) + "\n"
    };
    let meta = format!(r#"{{"type":"session_meta","payload":{{"cwd":"{cwd}","source":"cli"}}}}"#);
    fs::write(&rollout, format!("{meta}\n{}", said("03:04:05", "Fix the login"))).unwrap();
    let lock = fs::File::create(locks.join(format!("{OPEN}.lock"))).unwrap();
    lock.lock().unwrap();
    fs::write(root.join("claude-agents"), format!(r#"[{{"pid":1,"sessionId":"{ASKS}","cwd":"{cwd}","status":"waiting","waitingFor":"input needed"}}]"#)).unwrap();
    // It comes first and cannot be read.
    let broken = project.join("00000000-0000-0000-0000-000000000000.jsonl");
    fs::write(&broken, "x").unwrap();
    fs::set_permissions(&broken, fs::Permissions::from_mode(0o000)).unwrap();

    let app = Arc::new(App::open(folders.clone()).unwrap());
    assert!(App::open(folders.clone()).is_err_and(|e| e.contains("already running")));
    let (changed, changes) = channel();
    app.start(move || changed.send(()).unwrap_or_default());

    // The window works like this: it reads again whenever the engine says that something changed.
    let until = |limit: u64, right: &dyn Fn(Find) -> bool| {
        let begun = Instant::now();
        loop {
            let all = app.overview().unwrap().sessions;
            if right(&|id: &str| all.iter().find(|s| s.id == format!("session:{id}")).cloned()) {
                return;
            }
            assert!(begun.elapsed() < Duration::from_secs(limit), "{all:#?}");
            let _ = changes.recv_timeout(Duration::from_secs(limit));
        }
    };
    until(10, &|find| {
        find(ASKS).is_some_and(|s| s.needs_you.as_deref() == Some("It asked you a question."))
            && find(OPEN).is_some_and(|s| s.state == State::Open && s.blocked.is_none())
    });
    let (asks, open) = (format!("session:{ASKS}"), format!("session:{OPEN}"));
    let messages = app.messages(&asks, Place::Latest).unwrap().messages;
    assert_eq!(messages[0].body, "Add coupons with password=[secret removed: password]");
    let files = app.changed_files(&asks, &Compare::Session).unwrap();
    assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["cart.rs"]);
    assert!(app.diff(&asks, &Compare::Session, &files[0]).unwrap().text.contains("+let cents = 0;"));
    assert_eq!(app.size(&asks).unwrap().added, 1);
    assert!(app.changed_files("session:unknown", &Compare::Session).is_err());

    // An agent that does not answer holds up neither the other one nor the reader.
    fs::write(root.join("hang"), "").unwrap();
    fs::write(&rollout, fs::read_to_string(&rollout).unwrap() + &said("03:06:05", "And the logout")).unwrap();
    until(8, &|find| find(OPEN).is_some_and(|s| s.latest.line == "And the logout"));
    app.send(&open, "use password=zebrafish1").unwrap();
    until(8, &|find| find(OPEN).is_some_and(|s| s.queued == 0));
    assert_eq!(fs::read_to_string(root.join("codex-got")).unwrap(), format!("queue|--thread|{OPEN}|--message=use password=zebrafish1|"));

    fs::write(root.join("refuse"), "").unwrap();
    app.send(&open, "one more").unwrap();
    until(8, &|find| find(OPEN).is_some_and(|s| s.failed));
    let queue = app.detail(&open).unwrap().queue;
    assert_eq!(queue[0].failed.as_deref(), Some("codex refused: made-up reason"));

    fs::remove_file(root.join("refuse")).unwrap();
    app.send_again(&open, queue[0].id).unwrap();
    until(8, &|find| find(OPEN).is_some_and(|s| !s.failed && s.queued == 0));

    let begun = Instant::now();
    app.stop();
    assert!(begun.elapsed() < Duration::from_secs(5), "an agent that does not answer does not hold up the end");
    let got = fs::read_to_string(root.join("codex-got")).unwrap();
    app.send(&open, "after the end").unwrap();
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(fs::read_to_string(root.join("codex-got")).unwrap(), got, "a stopped engine sends nothing");
    drop(app);
    assert!(App::open(folders).is_ok());
    fs::remove_dir_all(root).unwrap();
}
