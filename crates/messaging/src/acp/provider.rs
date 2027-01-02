//! What differs between the providers that speak the Agent Client Protocol. `docs/providers/acp.md` has the sources.

use crate::agents::{QUICK, SIGNED_OUT, run};
use crate::link::{Failed, USED_UP};
use crate::{Agent, Blocked, Res, vscode};
use agentmind::ingest::output;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Provider {
    pub agent: Agent,
    pub name: &'static str,
    pub program: &'static str,
    pub args: &'static [&'static str],
    /// Where its installer puts it on Windows, below the local data folder of the person. Empty: only the PATH has it.
    #[cfg_attr(not(windows), expect(dead_code, reason = "only Windows has that folder"))]
    windows: &'static str,
    pub sign_in: &'static str,
}

const ALL: [Provider; 5] = [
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
    Provider {
        agent: Agent::Grok,
        name: "Grok Build",
        program: "grok",
        args: &["--no-auto-update", "agent", "stdio"],
        windows: "",
        sign_in: "grok login",
    },
];

pub fn provider(agent: Agent) -> Option<&'static Provider> {
    ALL.iter().find(|provider| provider.agent == agent)
}

pub fn of_program(program: &str) -> Option<&'static Provider> {
    ALL.iter().find(|provider| provider.program == program)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Steers {
    No,
    Asks,
    /// Only Copilot. A second prompt would cut its turn off.
    Injects,
    Interjects,
    Prompts,
}

impl Provider {
    /// Its folder there is looked in with the PATH, and the newest of all runs (`agents::run`).
    pub fn place(&self) -> String {
        self.program.into()
    }

    /// Where its installer puts it on Windows.
    #[cfg(windows)]
    pub fn installed(&self, local: &Path) -> Option<PathBuf> {
        Some(local.join(Path::new(self.windows).parent().filter(|_| !self.windows.is_empty())?))
    }

    /// It offers neither files nor a terminal: the agent has its own.
    pub fn hello(&self) -> Value {
        let mut can = json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false, "elicitation": {"form": {}}});
        if self.agent == Agent::Cursor {
            // Then its models have plain names, and the strength is an option of its own.
            can["_meta"] = json!({"parameterizedModelPicker": true});
        }
        if self.agent == Agent::Kiro {
            // Else a question of its agent comes as a permission that nobody can answer.
            can["_meta"] = json!({"kiro": {"userInput": true}});
        }
        json!({"protocolVersion": 1, "clientCapabilities": can, "clientInfo": {"name": "agentmind", "title": "AgentMind", "version": env!("CARGO_PKG_VERSION")}})
    }

    pub fn steers(&self, hello: &Value) -> Steers {
        match self.agent {
            Agent::Kiro => Steers::Asks,
            Agent::Grok => Steers::Interjects,
            Agent::Antigravity => Steers::Prompts,
            Agent::Copilot if hello["_meta"]["steering"]["supported"] == true => Steers::Injects,
            _ => Steers::No,
        }
    }

    /// Whether the mode without checks belongs to the program from its start, or to the session from its opening.
    /// Copilot has an option for it that can change at any time.
    pub fn opens_free(&self) -> bool {
        matches!(self.agent, Agent::Antigravity | Agent::Kiro | Agent::Grok)
    }

    /// What a session is opened with for the mode without checks, where the program has no option for it.
    pub fn preset(&self) -> Value {
        match self.agent {
            Agent::Kiro => json!({"kiro": {"policyPreset": ["allow-all"]}}),
            Agent::Grok => json!({"yoloMode": true}),
            _ => Value::Null,
        }
    }

    pub fn freeing(&self) -> &'static [&'static str] {
        if self.agent == Agent::Antigravity { &["--dangerously-skip-permissions"] } else { &[] }
    }

    pub fn mode<'a>(&self, id: &'a str) -> &'a str {
        match (self.agent, id.rsplit('#').next().unwrap_or(id)) {
            (Agent::Copilot, "agent") => "interactive",
            (Agent::Copilot, id) => id,
            _ => id,
        }
    }

    /// Only for a program that waits for that before its first session, and only with what it knows already. The other
    /// ways open a browser, so they are left to the person.
    /// `added` is for an account that the person added.
    pub fn signs_in(&self, hello: &Value, added: bool) -> Res<Option<&'static str>> {
        let ways: Vec<&str> =
            hello["authMethods"].as_array().into_iter().flatten().filter_map(|way| way["id"].as_str()).collect();
        if self.agent != Agent::Grok || ways.is_empty() {
            return Ok(None);
        }
        let key = !added && std::env::var_os("XAI_API_KEY").is_some_and(|key| !key.is_empty());
        let known = [("xai.api_key", key), ("cached_token", true)];
        let known = known.into_iter().find(|(way, there)| *there && ways.contains(way));
        known.map(|(way, _)| Some(way)).ok_or_else(|| if added { SIGNED_OUT.into() } else { self.signed_out().into() })
    }

    fn signed_out(&self) -> String {
        format!("{} is not signed in on this device. Run {} in a terminal, then try again.", self.name, self.sign_in)
    }

    /// Why a request failed, for a person. `what` is what did not happen.
    pub fn why(&self, failed: Failed, what: &str) -> String {
        let name = self.name;
        match failed {
            Failed::Refused(code, words) if code == -32000 && !words.contains("not found") => self.signed_out(),
            Failed::Refused(_, words) => format!("{name} could not {what}: {words}"),
            Failed::Silent => format!("{name} did not answer in time, so it did not {what}. Try again in a moment."),
            Failed::Gone => format!("{name} ended before it could {what}. Update {} and try again.", self.program),
        }
    }

    /// How a turn failed that ends like a good one. These three say it only in words of the agent, of which `last` is the
    /// last piece (`docs/providers/acp.md`, "A failed turn can look good").
    pub fn failure(&self, last: &str, end: &Value) -> Option<Failed> {
        let (sign, used_up) = match self.agent {
            // An agent can write such words itself, but then the answer counts its tokens.
            Agent::Antigravity if end["usage"].is_null() => ("⚠ agent executor error:", "RESOURCE_EXHAUSTED"),
            Agent::Cursor => ("\n\nError: ", "[resource_exhausted]"),
            Agent::Copilot => ("Error: ", "402 "),
            _ => return None,
        };
        let words = last.strip_prefix(sign)?.trim();
        Some(Failed::Refused(if words.contains(used_up) { USED_UP } else { 0 }, words.into()))
    }

    /// Refuses a session that is open in the provider's own window, or of which that cannot be known. Only AgentMind
    /// has those of Cursor.
    pub fn alone(&self, data: &Path, session: &str, transcript: &Path) -> Res<()> {
        match self.agent {
            Agent::Copilot if locks(transcript).into_iter().any(runs) => Err(Blocked::OpenElsewhere.into()),
            Agent::Kiro if leased(transcript, session) => Err(Blocked::OpenElsewhere.into()),
            Agent::Grok if transcript.ends_with("updates.jsonl") => {
                if opened(transcript, session).is_none_or(|open| open.into_iter().any(runs)) {
                    return Err(Blocked::OpenElsewhere.into());
                }
                Ok(())
            }
            Agent::Grok if !began_grok(data, session) => Err(
                "Grok Build 2 does not say whether this session is open in a terminal, so only those that began in AgentMind go on here. Nothing was sent. Go on there, or continue in another agent.".into(),
            ),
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
        Agent::Grok => true,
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

/// Whether another program has a session of Kiro open. Kiro itself loads it all the same, and what both write gets
/// mixed up.
// shortcut: the file is not documented (seen with 3.14.0), use a list of open sessions when Kiro has one.
fn leased(transcript: &Path, session: &str) -> bool {
    // The transcript is `sessions/<folder>/<id>/messages.jsonl`.
    let lease = transcript.ancestors().nth(4).map(|home| home.join("session-leases").join(format!("{session}.lease")));
    let Some(text) = lease.and_then(|lease| std::fs::read(lease).ok()) else { return false };
    let lease: Value = serde_json::from_slice(&text).unwrap_or_default();
    // One that cannot be read could be held.
    lease["pid"].as_u64().and_then(|pid| pid.try_into().ok()).is_none_or(runs)
}

/// The programs in which version 1 of Grok Build has a session open, from its own list of them.
/// None when there is a list that cannot be read: then it could be open.
fn opened(transcript: &Path, session: &str) -> Option<Vec<u32>> {
    // The transcript is `sessions/<folder>/<id>/updates.jsonl`.
    let list = transcript.ancestors().nth(4).map(|home| home.join("active_sessions.json"));
    let Some(text) = list.and_then(|list| std::fs::read(list).ok()) else { return Some(Vec::new()) };
    let list: Vec<Value> = serde_json::from_slice(&text).ok()?;
    let here = list.iter().filter(|one| one["session_id"] == session);
    Some(here.filter_map(|one| one["pid"].as_u64()?.try_into().ok()).collect())
}

/// Whether a program with this number runs. A crash leaves the file of one behind. Without an answer it could run.
fn runs(program: u32) -> bool {
    running(program) != Some(false)
}

/// None without an answer.
pub fn running(program: u32) -> Option<bool> {
    if cfg!(windows) {
        let filter = format!("PID eq {program}");
        let listed = output(Command::new("tasklist").args(["/NH", "/FO", "CSV", "/FI", &filter]), QUICK);
        return Some(String::from_utf8_lossy(&listed.ok()?.stdout).contains(&format!("\"{program}\"")));
    }
    Some(output(Command::new("/bin/kill").args(["-0", &program.to_string()]), QUICK).ok()?.status.success())
}

/// `listed` is Antigravity's own list. None when it does not say.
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

/// The modes in which nobody would stop a mistake. A server can name one that AgentMind does not know, so this looks at
/// its words, in its id as in its name.
pub fn unchecked(mode: &str) -> bool {
    let plain: String = mode.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    [
        "autopilot",
        "autonomous",
        "yolo",
        "bypass",
        "allowall",
        "alwaysallow",
        "alwaysapprove",
        "alwaysproceed",
        "approveall",
        "autoapprove",
        "trustall",
        "fullaccess",
        "runeverything",
        "skippermission",
        "dontask",
        "danger",
        "unrestricted",
    ]
    .iter()
    .any(|words| plain.contains(words))
}

/// The commands that change what the agent may do without a question.
pub fn frees(command: &str) -> bool {
    matches!(
        command,
        "allow-all"
            | "always-approve"
            | "auto-review"
            | "yolo"
            | "permissions"
            | "autopilot"
            | "trust"
            | "tools"
            | "trust-all"
    )
}

pub fn notes(data: &Path) -> PathBuf {
    data.join("acp")
}

/// Where it stands that AgentMind began a session, or went on with it.
fn ours(data: &Path, agent: Agent, session: &str) -> PathBuf {
    notes(data).join(agent.name()).join(session)
}

pub fn began_grok(data: &Path, session: &str) -> bool {
    crate::is_id(session) && ours(data, Agent::Grok, session).exists()
}

/// Notes that, for the one provider of which nothing else tells it.
pub fn note_ours(data: &Path, agent: Agent, session: &str) -> Res<()> {
    if agent == Agent::Grok {
        std::fs::create_dir_all(notes(data).join(agent.name()))?;
        std::fs::write(ours(data, agent, session), "")?;
    }
    Ok(())
}

pub fn forget_ours(data: &Path, session: &str) {
    if crate::is_id(session) {
        let _ = std::fs::remove_file(ours(data, Agent::Grok, session));
    }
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
            copilot.alone(&folder, "a", &folder.join("events.jsonl")).is_err()
        };
        assert_eq!([open(3_999_999), open(std::process::id())], [false, true], "a crash leaves the file behind");
        let (kiro, log) =
            (provider(Agent::Kiro).unwrap(), folder.join("sessions").join("x").join("sess_a").join("messages.jsonl"));
        std::fs::create_dir_all(folder.join("session-leases")).unwrap();
        let open = |lease: &str| {
            std::fs::write(folder.join("session-leases").join("sess_a.lease"), lease).unwrap();
            kiro.alone(&folder, "sess_a", &log).is_err()
        };
        let held = |program: u32| json!({"pid": program, "clientName": "made up"}).to_string();
        assert_eq!([open(&held(3_999_999)), open(&held(std::process::id())), open("{")], [false, true, true]);
        assert!(kiro.alone(&folder, "sess_b", &log).is_ok(), "nobody has it");
        let (grok, log) =
            (provider(Agent::Grok).unwrap(), folder.join("sessions").join("x").join("a").join("updates.jsonl"));
        let open = |program: u32| {
            let list = json!([{"session_id": "b", "pid": std::process::id()}, {"session_id": "a", "pid": program}]);
            std::fs::write(folder.join("active_sessions.json"), list.to_string()).unwrap();
            grok.alone(&folder, "a", &log).is_err()
        };
        assert_eq!([open(3_999_999), open(std::process::id())], [false, true]);
        std::fs::write(folder.join("active_sessions.json"), "{").unwrap();
        assert!(grok.alone(&folder, "a", &log).is_err(), "it could be open");
        let second = |session| grok.alone(&folder, session, Path::new("/h/.grok/agent-host/a.jsonl")).is_ok();
        note_ours(&folder, Agent::Grok, "a").unwrap();
        assert_eq!([second("a"), second("b")], [true, false], "version 2 does not say it");
        let keeps = |id, path| crate::accounts::keeps_session(&folder, id, path);
        let v2 = "/made/.grok/agent-host/projects/w/agent-transcripts/a/a.jsonl";
        assert!(keeps("a", v2) && !keeps("b", v2));
        assert!(keeps("b", "/made/.grok/sessions/w/b/updates.jsonl"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_a_session_that_the_protocol_finds_goes_on() {
        let goes = [
            "/d/cursor/projects/agentmind-acp/agent-transcripts/a/a.jsonl",
            "/h/.kiro/sessions/0a/sess_a/messages.jsonl",
            "/h/.gemini/antigravity-cli/brain/a/.system_generated/logs/transcript.jsonl",
            "/h/.grok/sessions/%2Fw/a/updates.jsonl",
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
