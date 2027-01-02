//! The programs of the agents, played by a copy of the test under their names. What they get stands in the folder `FAKE`.

use crate::{acp, claude, codex, opencode, vscode};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const OVER_ACP: [&str; 5] = ["cursor-agent", "agy", "kiro-cli", "grok", "copilot"];

pub fn over_acp(name: &str) -> bool {
    OVER_ACP.contains(&name)
}

/// Whether `name` is one of them.
pub fn plays(name: &str, args: &[String]) -> bool {
    match name {
        "shell" => print!("{}", acp::root().join("bin").display()),
        "claude" => claude_code(args),
        "codex" => codex_cli(args),
        "opencode" => opencode::opencode(args),
        "code" => vscode::vscode(),
        name if over_acp(name) => acp::agent(name, args),
        _ => return false,
    }
    true
}

fn claude_code(args: &[String]) {
    let file = |name: &str| fs::read_to_string(acp::root().join(name)).unwrap();
    match args[0].as_str() {
        "--version" => println!("2.1.358 (Claude Code)"),
        "plugin" => println!("[]"),
        "auth" => println!("{}", json!({ "loggedIn": true, "orgId": file("signed") })),
        "agents" => println!("{}", file("rows")),
        "-p" => claude::claude(args),
        // It is asked for its models alone.
        "--safe-mode" => {
            let model = |id: &str| json!({ "value": id, "resolvedModel": format!("claude-{id}"), "displayName": id, "supportedEffortLevels": ["high"] });
            let models = json!({ "models": [model("small"), model("big")] });
            println!(
                "{}",
                json!({ "type": "control_response", "response": { "subtype": "success", "response": models } })
            );
        }
        other => panic!("{other}"),
    }
}

fn codex_cli(args: &[String]) {
    match args[0].as_str() {
        "--version" => println!("codex-cli 0.180.0"),
        "login" => {}
        "queue" => fs::write(acp::root().join("queue"), args.join("|")).unwrap(),
        "app-server" => codex::app_server(args, env::var("CODEX_HOME").unwrap().into()),
        other => panic!("{other}"),
    }
}

pub fn prepare(root: &Path, program: &str) {
    let _ = fs::remove_dir_all(root);
    for folder in ["bin", "shop", "data", "home/projects/shop"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    for name in [program, "shell"] {
        let copy = root.join("bin").join(format!("{name}{}", env::consts::EXE_SUFFIX));
        fs::copy(env::current_exe().unwrap(), copy).unwrap();
    }
}

/// The agents are found by the environment, so it has only what was made up.
pub fn surround(run: &mut Command, root: &Path, program: &str) {
    let (bin, home) = (root.join("bin"), root.join("home"));
    run.env("FAKE", root).env("PATH", &bin);
    // Only Agent Client Protocol programs are looked for in the person's shell too.
    run.env("SHELL", bin.join(if over_acp(program) { "shell" } else { "none" }));
    for var in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "CLAUDE_CONFIG_DIR"] {
        run.env(var, &home);
    }
    run.env("CODEX_HOME", home.join(".codex")).env_remove("XAI_API_KEY").env_remove("CODEX_INSTALL_DIR");
}

/// Where a session of the program has its transcript, also one whose stand-in writes none.
pub fn transcript(root: &Path, program: &str, id: &str) -> PathBuf {
    let home = root.join("home");
    match program {
        "claude" => home.join("projects/shop").join(format!("{id}.jsonl")),
        "codex" => codex::transcript(&home.join(".codex"), id),
        "opencode" => root.join("opencode.db"),
        "code" | "copilot" => home.join(".copilot/session-state").join(id).join("events.jsonl"),
        // AgentMind writes it, because Cursor does not.
        "cursor-agent" => {
            let project = root.join("data").join("cursor/projects/agentmind-acp/agent-transcripts");
            project.join(id).join(format!("{id}.jsonl"))
        }
        "agy" => home.join(".gemini/antigravity-cli/brain").join(id).join(".system_generated/logs/transcript.jsonl"),
        "kiro-cli" => home.join(".kiro/sessions/0a").join(id).join("messages.jsonl"),
        "grok" => home.join(".grok/sessions/w").join(id).join("updates.jsonl"),
        _ => home.join(".cline/data/sessions").join(id).join(format!("{id}.messages.json")),
    }
}
