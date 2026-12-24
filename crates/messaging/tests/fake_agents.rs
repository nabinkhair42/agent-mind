//! Runs the real delivery and start code against fake `claude` and `codex` programs.
#![cfg(unix)]

use agentmind::store::Store;
use agentmind_messaging::{Agent, Blocked, deliver, enqueue, live_sessions, queued, start};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

const CLAUDE: &str = r#"#!/bin/sh
case "$1" in
auth) [ ! -e "$FAKE/signed-out" ] ;;
plugin) echo '[{"id":"agentmind@agentmind","enabled":true}]' ;;
agents) echo '[{"id":"7c5dcf5d","sessionId":"7c5dcf5d-full","cwd":"/w","kind":"background","pid":1,"state":"working","status":"busy"}]' ;;
--bg) printf '%s|' "$PWD" "$@" > "$FAKE/claude-start"
  sleep 5 & # Like the background service, this keeps the pipe open.
  printf 'Starting background service…\nbackgrounded · 7c5dcf5d · name\n  claude agents\n' ;;
esac
"#;

const CODEX: &str = r#"#!/bin/sh
case "$1" in
login) [ ! -e "$FAKE/signed-out" ] ;;
queue) printf '%s|' "$@" >> "$FAKE/codex-queue" ;;
exec) { printf '%s|' "$PWD" "$@"; cat; } > "$FAKE/codex-start"
  [ ! -e "$FAKE/broken" ] || { echo "not a git repository" >&2; exit 1; }
  echo '{"type":"thread.started","thread_id":"new-thread"}'
  sleep 1; echo '{"type":"turn.completed"}' && touch "$FAKE/finished" ;;
esac
"#;

// One test, because it changes this process's environment.
#[test]
fn fake_agents_receive_exactly_what_the_user_wrote() {
    let root = std::env::temp_dir().join(format!("agentmind-fake-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (bin, project, codex_home) = (root.join("bin"), root.join("project"), root.join("codex"));
    for dir in [&bin, &project, &codex_home.join("thread-writer-locks"), &codex_home.join("sessions/2026/01/02")] {
        fs::create_dir_all(dir).unwrap();
    }
    let project = project.canonicalize().unwrap();
    let install = |name: &str, script: &str| {
        fs::write(bin.join(name), script).unwrap();
        fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    };
    // The fake shell stands in for the user's, so a missing program can never lead to a real agent.
    install("shell", &format!("#!/bin/sh\nprintf 'welcome\\n%s' '{}:/usr/bin:/bin'\n", bin.display()));
    install("claude", CLAUDE);
    install("codex", CODEX);
    // SAFETY: this is the only test in this program and no thread is running yet.
    unsafe {
        std::env::set_var("FAKE", &root);
        std::env::set_var("AGENTMIND_HOME", &root);
        std::env::set_var("CODEX_HOME", &codex_home);
        std::env::set_var("SHELL", bin.join("shell"));
        std::env::set_var("PATH", "/usr/bin:/bin"); // Without the agents, like an app opened from the Dock.
    }
    let read = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    let (cwd, text) = (project.to_str().unwrap(), "--resume \"$(id)\"\nsecond line");

    let error = |agent, cwd: &str| start(agent, cwd, text).unwrap_err().to_string();
    assert!(error(Agent::Claude, cwd).contains("not found any projects"));
    let store = Store::open(&root.join("graph.db")).unwrap();
    assert!(error(Agent::Claude, cwd).contains("No agent has worked"));
    assert!(error(Agent::Claude, "/no/such/folder").contains("does not exist"));
    store.conn.execute("INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('t', 0, 's', ?1, '', 0)", [cwd]).unwrap();

    assert_eq!(start(Agent::Claude, cwd, text).unwrap(), "7c5dcf5d-full");
    assert_eq!(read("claude-start"), format!("{cwd}|--bg|--|{text}|"));
    assert_eq!(start(Agent::Codex, cwd, text).unwrap(), "new-thread");
    assert_eq!(read("codex-start"), format!("{cwd}|exec|--json|-|{text}"));
    std::thread::sleep(Duration::from_secs(2));
    assert!(root.join("finished").exists(), "the task keeps running after start returns");

    let id = "00000000-0000-7000-8000-000000000001";
    let row = r#"{"type":"session_meta","payload":{"cwd":"/w","source":"cli"}}"#;
    fs::write(codex_home.join(format!("sessions/2026/01/02/rollout-2026-01-02T03-04-05-{id}.jsonl")), format!("{row}\n")).unwrap();
    let lock = fs::File::create(codex_home.join(format!("thread-writer-locks/{id}.lock"))).unwrap();
    lock.lock().unwrap();
    enqueue(&store, id, text).unwrap();
    enqueue(&store, id, "two").unwrap();
    enqueue(&store, "7c5dcf5d-full", "for the plugin to collect").unwrap();
    let blocked = || live_sessions().iter().map(|s| s.blocked).collect::<Vec<_>>();
    assert_eq!(blocked(), [Some(Blocked::RestartSession), None]);
    fs::write(root.join("claude/7c5dcf5d-full.alive"), "").unwrap();
    assert_eq!(blocked(), [None, None]);
    assert_eq!(deliver(&store).unwrap(), 2);
    assert_eq!(read("codex-queue"), format!("queue|--thread|{id}|--message={text}|queue|--thread|{id}|--message=two|"));
    assert!(queued(&store, id).unwrap().iter().all(|q| q.status == "sent"));
    assert_eq!(queued(&store, "7c5dcf5d-full").unwrap()[0].status, "waiting");

    fs::write(root.join("broken"), "").unwrap();
    assert!(error(Agent::Codex, cwd).contains("not a git repository"));
    fs::write(root.join("signed-out"), "").unwrap();
    assert!(error(Agent::Claude, cwd).contains("not signed in"));
    assert!(error(Agent::Codex, cwd).contains("not signed in"));
    fs::remove_file(bin.join("claude")).unwrap();
    assert!(error(Agent::Claude, cwd).contains("was not found"));
    fs::remove_dir_all(&root).unwrap();
}
