//! Starts the real `agentmind run`, in a made-up home without agents.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

#[test]
fn one_engine_runs_for_each_folder_and_stops_when_asked() {
    let home = std::env::temp_dir().join(format!("agentmind-run-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let run = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_agentmind"));
        // No agent can be found, and the person's own folders are out of reach.
        command.arg("run").env("PATH", &home).env("SHELL", home.join("none")).env("HOME", &home).env("USERPROFILE", &home);
        command.env("AGENTMIND_HOME", home.join("data")).env("CLAUDE_CONFIG_DIR", &home).env("CODEX_HOME", &home);
        command.stderr(Stdio::piped());
        command
    };
    let start = || {
        let mut engine = run().spawn().unwrap();
        let mut line = String::new();
        BufReader::new(engine.stderr.as_mut().unwrap()).read_line(&mut line).unwrap();
        assert!(line.contains("running. Press Ctrl+C"), "{line}");
        engine
    };
    let mut engine: Child = start();
    let second = run().output().unwrap();
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running on this computer"));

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
    std::fs::remove_dir_all(home).unwrap();
}
