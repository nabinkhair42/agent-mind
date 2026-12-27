//! Starts the real `agentmind run`, in a made-up home without agents.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

#[test]
fn one_engine_runs_for_each_folder_and_stops_when_asked() {
    let home = std::env::temp_dir().join(format!("agentmind-run-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let call = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_agentmind"));
        // No agent can be found, and the person's own folders are out of reach.
        command
            .args(args)
            .env("PATH", &home)
            .env("SHELL", home.join("none"))
            .env("HOME", &home)
            .env("USERPROFILE", &home);
        command.env("AGENTMIND_HOME", home.join("data")).env("CLAUDE_CONFIG_DIR", &home).env("CODEX_HOME", &home);
        for folder in [
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "XDG_CONFIG_HOME",
            "COPILOT_HOME",
            "KIRO_HOME",
            "GROK_HOME",
            "CLINE_SESSION_DATA_DIR",
            "APPDATA",
        ] {
            command.env(folder, &home);
        }
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        command
    };
    let start = || {
        let mut engine = call(&["run"]).spawn().unwrap();
        let mut line = String::new();
        BufReader::new(engine.stderr.as_mut().unwrap()).read_line(&mut line).unwrap();
        assert!(line.contains("running. Press Ctrl+C"), "{line}");
        engine
    };
    // A path of another system must not become a folder where the program was started.
    let foreign = if cfg!(windows) { "/made/up" } else { r"Z:\made\up" };
    let only_here = match std::env::consts::OS {
        "macos" => None,
        "windows" => Some("APPDATA"),
        _ => Some("XDG_CONFIG_HOME"),
    };
    let everywhere = [
        "AGENTMIND_HOME",
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
        "COPILOT_HOME",
        "KIRO_HOME",
        "GROK_HOME",
        "CLINE_SESSION_DATA_DIR",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
    ];
    for var in everywhere.into_iter().chain(only_here) {
        let refused = call(&["team"]).current_dir(&home).env(var, foreign).output().unwrap();
        let says = String::from_utf8_lossy(&refused.stderr).into_owned();
        assert!(
            !refused.status.success() && says.contains(&format!("{var} is set to {foreign}, which is not a full path")),
            "{says}"
        );
    }
    assert_eq!(std::fs::read_dir(&home).unwrap().count(), 0, "nothing was made");
    assert!(call(&["team"]).env("CODEX_HOME", "").output().unwrap().status.success(), "empty counts as not set");
    let mut engine: Child = start();
    for second in [&["run"][..], &["invite"], &["join", "x"]] {
        let second = call(second).output().unwrap();
        assert!(!second.status.success());
        assert!(String::from_utf8_lossy(&second.stderr).contains("already running on this computer. Close it first"));
    }

    engine.kill().unwrap(); // Like a crash: nothing is cleaned up.
    engine.wait().unwrap();
    let mut engine = start();
    #[cfg(unix)]
    for signal in ["-INT", "-TERM"] {
        Command::new("/bin/kill").args([signal, &engine.id().to_string()]).status().unwrap();
        assert!(engine.wait().unwrap().success(), "{signal}");
        engine = start();
    }
    engine.kill().unwrap();
    engine.wait().unwrap();

    // No engine runs from here on, because one with a team would look for it on the internet.
    let says = |args: &[&str]| {
        let out = call(args).output().unwrap();
        (out.status.success(), String::from_utf8([out.stdout, out.stderr].concat()).unwrap())
    };
    assert!(says(&["team"]).1.contains("No other computer"));
    let ids = ["a".repeat(64), "b".repeat(64)];
    let mut store = agentmind::store::Store::open(&home.join("data/graph.db")).unwrap();
    store.update_team(&ids, &[]).unwrap();
    for id in &ids {
        store.name_peer(id, "Studio Mac").unwrap();
    }
    assert!(!says(&["remove", "Studio", "Mac"]).0, "two have this name");
    assert!(says(&["remove", "aaaaaaaa"]).0);
    assert_eq!(says(&["team"]).1, "bbbbbbbb  Studio Mac  last synced: never\n");
    store.note_refusal(&ids[1], true).unwrap();
    assert!(
        says(&["team"])
            .1
            .contains("Studio Mac  last synced: never  no longer knows this computer: ask for a new invite")
    );
    assert!(says(&["remove", "Studio", "Mac"]).0);
    assert!(!says(&["remove", "Studio", "Mac"]).0 && !says(&["remove"]).0);
    let tx = store.conn.transaction().unwrap();
    agentmind::store::put_node(&tx, "session:@1/theirs", "session", "Fix the coupon", "", "2026-01-01T00:00:00Z")
        .unwrap();
    tx.commit().unwrap();
    let (done, told) = says(&["ask", "theirs", "What", "was", "wrong?"]);
    assert!(
        done && told
            .contains("The session itself did not answer. It is on another computer, and AgentMind does not run here")
            && told.contains("Fix the coupon"),
        "{told}"
    );
    assert!(!says(&["tell", "theirs", "Look", "again"]).0, "that computer left the team");
    assert!(says(&["ask", "Fix the coupon", "Why?"]).0, "a name does");
    let (done, told) = says(&["ask", "coupons", "Why?"]);
    assert!(
        !done
            && told.contains("No session has exactly that name. This one comes closest. Nothing was sent.")
            && told.contains("## session:@1/theirs\n> title: Fix the coupon\n"),
        "{told}"
    );
    for (look, messages) in [
        (&["read", "theirs"][..], false),
        (&["read", "the", "coupon", "session"], false),
        (&["read", "coupon", "5"], true),
    ] {
        let (done, told) = says(look);
        assert!(
            done && told.contains("> title: Fix the coupon\n> project: unknown\n")
                && told.contains("The last messages") == messages,
            "{told}"
        );
    }
    assert!(says(&["read", "tell:7"]).1.contains("There is no tell:7."));
    for id in ["gone", "--help", ""] {
        assert!(!says(&["ask", id, "What?"]).0 && !says(&["tell", id, "Go on"]).0, "{id}");
    }
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(home).unwrap();
}
