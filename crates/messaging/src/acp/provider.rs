//! What differs between the providers that speak the Agent Client Protocol. `docs/agents.md` has the sources.

use super::link::Failed;
use crate::agents::{QUICK, run};
use crate::{Agent, Blocked, Res, vscode};
use agentmind::ingest::output;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Provider {
    pub agent: Agent,
    /// Its name for a person.
    pub name: &'static str,
    pub program: &'static str,
    pub args: &'static [&'static str],
    /// Where its installer puts it on Windows, below the local data folder of the person. Empty: only the PATH has it.
    windows: &'static str,
    /// What the person types in a terminal to sign in.
    sign_in: &'static str,
}

const ALL: [Provider; 4] = [
    Provider {
        agent: Agent::Cursor,
        name: "Cursor",
        program: "cursor-agent",
        args: &["acp"],
        windows: r"cursor-agent\cursor-agent.cmd",
        sign_in: "cursor-agent login",
    },
    Provider {
        agent: Agent::Antigravity,
        name: "Antigravity",
        program: "agy",
        args: &["acp"],
        windows: "",
        sign_in: "agy login",
    },
    Provider {
        agent: Agent::Kiro,
        name: "Kiro",
        program: "kiro-cli",
        args: &["acp", "--agent-engine=v3"],
        windows: r"Kiro-Cli\kiro-cli.exe",
        sign_in: "kiro-cli login",
    },
    Provider {
        agent: Agent::Copilot,
        name: "GitHub Copilot",
        program: "copilot",
        args: &["--acp", "--stdio"],
        windows: "",
        sign_in: "copilot login",
    },
];

pub fn provider(agent: Agent) -> Option<&'static Provider> {
    ALL.iter().find(|provider| provider.agent == agent)
}

/// How a message gets into the turn that runs.
#[derive(Clone, Copy, PartialEq)]
pub enum Steers {
    No,
    /// By a request of its own.
    Asks,
    /// As the next prompt.
    Prompts,
}

impl Provider {
    /// What to start: the whole path where it is known, and else the name for the PATH.
    pub fn place(&self) -> String {
        let installed = |local| Path::new(&local).join(self.windows);
        let place =
            std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows) && !self.windows.is_empty()).map(installed);
        place.filter(|place| place.is_file()).map_or(self.program.into(), |place| place.to_string_lossy().into_owned())
    }

    /// What AgentMind says about itself. It offers neither files nor a terminal: the agent has its own.
    pub fn hello(&self) -> Value {
        let mut can = json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false});
        if self.agent == Agent::Cursor {
            // Then its models have plain names, and the strength is an option of its own.
            can["_meta"] = json!({"parameterizedModelPicker": true});
        }
        json!({"protocolVersion": 1, "clientCapabilities": can, "clientInfo": {"name": "agentmind", "title": "AgentMind", "version": env!("CARGO_PKG_VERSION")}})
    }

    /// `version` is what the program says about itself.
    pub fn steers(&self, version: &str) -> Steers {
        match self.agent {
            Agent::Kiro => Steers::Asks,
            Agent::Antigravity => Steers::Prompts,
            // Before that version a second prompt cut the turn off.
            Agent::Copilot if !version.is_empty() && !crate::agents::older(version, "1.0.125") => Steers::Prompts,
            _ => Steers::No,
        }
    }

    /// Whether the mode without checks belongs to the program from its start, or to the session from its opening. Copilot has
    /// an option for it that can change at any time.
    pub fn opens_free(&self) -> bool {
        matches!(self.agent, Agent::Antigravity | Agent::Kiro)
    }

    /// The options that turn it on for the whole program.
    pub fn freeing(&self) -> &'static [&'static str] {
        if self.agent == Agent::Antigravity { &["--dangerously-skip-permissions"] } else { &[] }
    }

    /// The name that AgentMind has for a mode of this provider.
    pub fn mode<'a>(&self, id: &'a str) -> &'a str {
        match (self.agent, id.rsplit('#').next().unwrap_or(id)) {
            (Agent::Copilot, "agent") => "interactive",
            (Agent::Copilot, id) => id,
            _ => id,
        }
    }

    /// Why a request failed, for a person. `what` is what did not happen.
    pub fn why(&self, failed: Failed, what: &str) -> String {
        let name = self.name;
        match failed {
            Failed::Refused(code, words) if code == -32000 && !words.contains("not found") => {
                format!("{name} is not signed in on this device. Run {} in a terminal, then try again.", self.sign_in)
            }
            Failed::Refused(_, words) => format!("{name} could not {what}: {words}"),
            Failed::Silent => format!("{name} did not answer in time, so it did not {what}. Try again in a moment."),
            Failed::Gone => format!("{name} ended before it could {what}. Update {} and try again.", self.program),
        }
    }

    /// Refuses a session that is open in the provider's own window, or of which that cannot be known. Kiro refuses such a
    /// session itself, and only AgentMind has those of Cursor.
    pub fn alone(&self, session: &str, transcript: &Path) -> Res<()> {
        match self.agent {
            Agent::Copilot if locks(transcript).into_iter().any(runs) => Err(Blocked::OpenElsewhere.into()),
            Agent::Antigravity => {
                let listed = run(&self.place(), &["conversations", "list", "--limit", "0"], None, QUICK)?.checked()?;
                match state(&listed, session) {
                    Some(true) => Err(Blocked::OpenElsewhere.into()),
                    Some(false) => Ok(()),
                    None => Err("Antigravity does not say whether this session is open, so nothing was sent.".into()),
                }
            }
            _ => Ok(()),
        }
    }
}

/// Whether a session goes on over the protocol, from the path of its transcript.
pub fn takes(path: &str) -> bool {
    let has = |folder: &str| path.split(['/', '\\']).any(|part| part == folder);
    match Agent::of_source(path) {
        // It finds only those that began over the protocol.
        Agent::Cursor => has(super::log::PROJECT),
        // Not those of version 2.
        Agent::Kiro => path.ends_with("messages.jsonl"),
        // The App and the editor keep theirs to themselves.
        Agent::Antigravity => has("antigravity-cli"),
        Agent::Copilot => !vscode::wrote(Path::new(path)),
        _ => false,
    }
}

/// The programs that Copilot notes beside a transcript that they have open, as `inuse.<process>.lock`.
// shortcut: these files are not documented, use a list of open sessions when Copilot has one.
fn locks(transcript: &Path) -> Vec<u32> {
    let files = transcript.parent().and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten();
    files
        .filter_map(|file| file.file_name().to_str()?.strip_prefix("inuse.")?.strip_suffix(".lock")?.parse().ok())
        .collect()
}

/// Whether a program with this number runs. A crash leaves the file of one behind.
fn runs(program: u32) -> bool {
    if cfg!(windows) {
        let filter = format!("PID eq {program}");
        let listed = output(Command::new("tasklist").args(["/NH", "/FO", "CSV", "/FI", &filter]), QUICK);
        // Without an answer it could run.
        return listed.map_or(true, |out| String::from_utf8_lossy(&out.stdout).contains(&format!("\"{program}\"")));
    }
    output(Command::new("/bin/kill").args(["-0", &program.to_string()]), QUICK).map_or(true, |out| out.status.success())
}

/// Whether Antigravity's list has a conversation as open. None when it does not say.
fn state(listed: &str, session: &str) -> Option<bool> {
    let row = listed.lines().find(|line| line.split_whitespace().next() == Some(session))?;
    // The title comes last and can hold any word.
    match row
        .split_whitespace()
        .find(|word| matches!(word.to_lowercase().as_str(), "active" | "idle"))?
        .to_lowercase()
        .as_str()
    {
        "active" => Some(true),
        _ => Some(false),
    }
}

/// The modes in which nobody would stop a mistake, by the names of all four.
pub fn unchecked(mode: &str) -> bool {
    matches!(mode, "autopilot" | "autonomous" | "yolo" | "bypass" | "bypassPermissions")
}

/// The commands that change what the agent may do without a question.
pub fn frees(command: &str) -> bool {
    matches!(command, "allow-all" | "yolo" | "permissions" | "autopilot" | "trust" | "tools" | "trust-all")
}

/// Where AgentMind keeps its own notes about these providers.
pub fn notes(data: &Path) -> PathBuf {
    data.join("acp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_that_is_open_there_is_seen() {
        let list = "ID    SIZE  MODIFIED  STATUS  TITLE\nab-1  2 KB  1h ago    active  Fix\nab-2  2 KB  1h ago    idle    Keep it active\n";
        assert_eq!(
            [state(list, "ab-1"), state(list, "ab-2"), state(list, "ab"), state("", "ab-1")],
            [Some(true), Some(false), None, None]
        );
        let folder = std::env::temp_dir().join(format!("agentmind-locks-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let copilot = provider(Agent::Copilot).unwrap();
        let open = |program: u32| {
            std::fs::write(folder.join(format!("inuse.{program}.lock")), "").unwrap();
            copilot.alone("a", &folder.join("events.jsonl")).is_err()
        };
        assert_eq!([open(3_999_999), open(std::process::id())], [false, true], "a crash leaves the file behind");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_a_session_that_the_protocol_finds_goes_on() {
        let goes = [
            "/d/cursor/projects/agentmind-acp/agent-transcripts/a/a.jsonl",
            "/h/.kiro/sessions/0a/sess_a/messages.jsonl",
            "/h/.gemini/antigravity-cli/brain/a/.system_generated/logs/transcript.jsonl",
        ];
        let stays = [
            "/h/.cursor/projects/shop/agent-transcripts/a/a.jsonl",
            "/h/.kiro/sessions/cli/a.jsonl",
            "/h/.gemini/antigravity/brain/a/.system_generated/logs/transcript.jsonl",
            "/h/.claude/projects/x/a.jsonl",
        ];
        assert!(goes.into_iter().all(takes) && !stays.into_iter().any(takes));
    }
}
