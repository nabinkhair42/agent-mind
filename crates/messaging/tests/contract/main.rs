//! One list of checks for every agent that AgentMind runs or talks to. The same code drives them all, against the
//! stand-ins for their programs and servers: copies of this program. `ELSE` has what came of it.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

#[path = "../acp/stand_in.rs"]
mod acp;
mod checks;
#[path = "../claude_line/stand_in.rs"]
mod claude;
#[path = "../codex_line/stand_in.rs"]
mod codex;
mod lab;
mod opencode;
mod programs;
mod servers;
mod vscode;

use agentmind_messaging::{Agent, end_ours};
use checks::CHECKS;
use lab::Lab;
use programs::{plays, prepare, surround};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::{env, fs};

/// Its name in the window, and its program. VS Code runs by itself.
const AGENTS: [(&str, Agent, &str); 10] = [
    ("Claude Code", Agent::Claude, "claude"),
    ("Codex", Agent::Codex, "codex"),
    ("OpenCode", Agent::OpenCode, "opencode"),
    ("Copilot in VS Code", Agent::Copilot, "code"),
    ("Copilot in a terminal", Agent::Copilot, "copilot"),
    ("Cursor", Agent::Cursor, "cursor-agent"),
    ("Antigravity", Agent::Antigravity, "agy"),
    ("Kiro", Agent::Kiro, "kiro-cli"),
    ("Grok Build", Agent::Grok, "grok"),
    ("Cline", Agent::Cline, "cline"),
];

const WORKS: &str = "works";
/// The reason after it is what the code gives to the window.
const CANNOT: &str = "cannot: ";
const FAULT: &str = "fault: ";

/// What does not work, by agent and check. All that is not here works.
const ELSE: &[(&str, &str, &str)] = &[
    ("Claude Code", "open elsewhere", "cannot: Claude Code needs the AgentMind add-on to take what you write here."),
    ("Copilot in a terminal", "open elsewhere", OPEN),
    (
        "Copilot in a terminal",
        "a command in the background",
        "cannot: Copilot lets only its agent end this. Ask it to.",
    ),
    ("Cursor", "send now", "cannot: Cursor takes nothing into a running turn"),
    (
        "Cursor",
        "open elsewhere",
        "cannot: Only Cursor sessions that began in AgentMind go on here. Cursor opens those of its own window for nobody else. Go on there, or continue in another agent.",
    ),
    ("Cursor", "a command in the background", "cannot: Cursor does not tell what it runs in the background."),
    ("Antigravity", "open elsewhere", OPEN),
    (
        "Antigravity",
        "a command in the background",
        "cannot: Antigravity ends these only all together, with a stop while it works.",
    ),
    ("Kiro", "open elsewhere", OPEN),
    (
        "Kiro",
        "a command in the background",
        "cannot: Kiro ends each command with its turn, so nothing runs in the background.",
    ),
    ("Grok Build", "open elsewhere", OPEN),
    ("Cline", "a task", "cannot: AgentMind cannot start a task with Cline."),
    ("Cline", "a follow-up", IN_CLINE),
    ("Cline", "send now", IN_CLINE),
    ("Cline", "a stop while it answers", IN_CLINE),
    ("Cline", "a stop while a command runs", IN_CLINE),
    ("Cline", "a yes", IN_CLINE),
    ("Cline", "a no", IN_CLINE),
    ("Cline", "a question", IN_CLINE),
    ("Cline", "its own rules say no", IN_CLINE),
    ("Cline", "an error 400", IN_CLINE),
    ("Cline", "a used-up limit", IN_CLINE),
    ("Cline", "silence", IN_CLINE),
    ("Cline", "its program is killed", IN_CLINE),
    ("Cline", "open elsewhere", IN_CLINE),
    ("Cline", "another model", "cannot: The model of this session can only be changed where it runs."),
    ("Cline", "another mode", "cannot: The mode of this session can only be changed where it runs."),
    ("Cline", "AgentMind starts again", IN_CLINE),
    ("Cline", "a command in the background", "cannot: Cline does not tell what it runs in the background."),
];

const OPEN: &str = "cannot: This session is open somewhere else, so your message was not added to it. Write there, or close it and send this again.";
const IN_CLINE: &str = "cannot: Go on with this session in Cline.";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match env::current_exe().unwrap().file_stem().unwrap().to_str().unwrap() {
        name if plays(name, &args) => {}
        _ if args.iter().any(|a| a == "--list") => println!("every_agent_does_the_same: test"),
        _ => match env::var("CHECKS_OF") {
            Ok(name) => checks_of(&name),
            Err(_) => every_agent_does_the_same(&args),
        },
    }
}

/// Each in a program of its own, because the agents are found by the environment and much is kept for all sessions
/// of a program. They run at the same time. `only` can name some of the programs.
fn every_agent_does_the_same(only: &[String]) {
    let root = env::temp_dir().join(format!("agentmind-contract-{}", std::process::id()));
    let named = |program: &str| only.iter().any(|one| one == program);
    let all = !AGENTS.iter().any(|one| named(one.2));
    let begun: Vec<_> = AGENTS
        .into_iter()
        .filter(|one| all || named(one.2))
        .map(|(name, _, program)| {
            let root = root.join(program);
            prepare(&root, program);
            let mut checks = Command::new(env::current_exe().unwrap());
            surround(checks.env("CHECKS_OF", name), &root, program);
            (name, checks.stdout(Stdio::piped()).spawn().unwrap())
        })
        .collect();
    let mut found = Vec::new();
    for (name, checks) in begun {
        let done = checks.wait_with_output().unwrap();
        let rows = String::from_utf8(done.stdout).unwrap();
        let rows: Vec<Value> = rows.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        for (at, (check, _)) in CHECKS.iter().enumerate() {
            let is = rows.get(at).and_then(Value::as_str).unwrap_or("fault: the test broke off").to_string();
            found.push((name, *check, is));
        }
    }
    let _ = fs::remove_dir_all(&root);
    let usual =
        |name: &str, check: &str| ELSE.iter().find(|row| (row.0, row.1) == (name, check)).map_or(WORKS, |row| row.2);
    let new = found.iter().filter(|(name, check, is)| is != usual(name, check)).count();
    if new > 0 {
        for (name, check, is) in found.iter().filter(|row| row.2 != WORKS) {
            let mark = if is == usual(name, check) { "   " } else { "NEW" };
            println!("{mark} ({name:?}, {check:?}, {is:?}),");
        }
        for (name, check, was) in ELSE {
            if found.iter().any(|row| (row.0, row.1) == (*name, *check) && row.2 == WORKS) {
                println!("NEW {name}, {check}: works. It was {was:?}");
            }
        }
        panic!("{new} of {} differ from the table", found.len());
    }
}

fn checks_of(name: &str) {
    let (_, agent, program) = AGENTS.into_iter().find(|known| known.0 == name).unwrap();
    let mut lab = Lab::new(PathBuf::from(env::var("FAKE").unwrap()), agent, program);
    for (check, run) in CHECKS {
        let is = run(&mut lab);
        eprintln!("{name}, {check}: {is:?}");
        println!("{}", json!(is.map_or_else(|why| why.to_string(), |()| WORKS.into())));
        lab.clears();
    }
    end_ours();
}
