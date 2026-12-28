//! `docs/modes.md` says where each of them comes from, and which agents take one from AgentMind.

use crate::ingest::Agent::{self, Antigravity, Claude, Codex, Copilot, Cursor, Grok, Kiro};
use crate::models::is_id;
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Mode {
    pub id: String,
    /// What the agent's own window calls it.
    pub name: String,
    pub about: String,
}

impl Mode {
    /// A person is asked before they turn it on, whatever another computer says about it.
    pub fn is_unchecked(&self) -> bool {
        unchecked(&self.id)
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Modes {
    pub now: Option<Mode>,
    /// Those that a follow-up can choose. Empty when it can choose none.
    pub all: Vec<Mode>,
    /// Why there are fewer than the agent has, in one short line. Else empty.
    pub note: String,
    /// One that is chosen holds at once, and not only with the next message.
    pub at_once: bool,
}

struct Row {
    agent: Agent,
    id: &'static str,
    name: &'static str,
    about: &'static str,
}

/// Those of OpenCode are the person's own agents, so its server lists them.
const OFFERED: [Row; 25] = [
    Row { agent: Claude, id: "default", name: "Manual", about: "Asks before each change" },
    Row { agent: Claude, id: "acceptEdits", name: "Accept edits", about: "Edits files without asking" },
    Row { agent: Claude, id: "plan", name: "Plan", about: "Looks around and writes a plan" },
    Row { agent: Claude, id: "auto", name: "Auto", about: "Asks only for what looks risky" },
    Row { agent: Codex, id: "read-only", name: "Read only", about: "Changes nothing" },
    Row { agent: Codex, id: "workspace", name: "Workspace", about: "Edits files in the project" },
    Row { agent: Codex, id: "approve-for-me", name: "Approve for me", about: "A review allows it to do more" },
    Row { agent: Copilot, id: "interactive", name: "Interactive", about: "Works step by step with you" },
    Row { agent: Copilot, id: "plan", name: "Plan", about: "Plans first, then does it" },
    Row { agent: Copilot, id: "autopilot", name: "Autopilot", about: "Goes on until it is done" },
    Row { agent: Cursor, id: "agent", name: "Agent", about: "Asks before it runs commands" },
    Row { agent: Cursor, id: "plan", name: "Plan", about: "Looks around and writes a plan" },
    Row { agent: Cursor, id: "ask", name: "Ask", about: "Answers and changes nothing" },
    Row { agent: Grok, id: "default", name: "Agent", about: "Asks before it runs commands" },
    Row { agent: Grok, id: "plan", name: "Plan", about: "Looks around and writes a plan" },
    Row { agent: Grok, id: "ask", name: "Ask", about: "Answers and changes nothing" },
    Row { agent: Antigravity, id: "default", name: "Default", about: "Asks before each change" },
    Row { agent: Antigravity, id: "accept-edits", name: "Accept edits", about: "Edits files without asking" },
    Row { agent: Antigravity, id: "auto", name: "Auto", about: "Asks only for what looks risky" },
    Row { agent: Antigravity, id: "plan", name: "Plan", about: "Looks around and writes a plan" },
    Row { agent: Kiro, id: "vibe", name: "Default", about: "Works step by step with you" },
    Row { agent: Kiro, id: "spec", name: "Spec", about: "Writes a specification first" },
    Row { agent: Kiro, id: "quick-spec", name: "Quick spec", about: "A shorter specification first" },
    Row { agent: Kiro, id: "bug-fix", name: "Bug fix", about: "Finds the cause before the fix" },
    Row { agent: Kiro, id: "plan", name: "Plan", about: "Looks around and writes a plan" },
];

/// Those in which nobody stops a mistake. Only the person turns one on, after a question, and only for that session or
/// task (ADR 0016). Cursor documents none for its protocol.
const UNCHECKED: [Row; 6] = [
    Row { agent: Claude, id: BYPASS, name: "Bypass permissions", about: ASKS_NOTHING },
    Row { agent: Codex, id: "full-access", name: "Full access", about: ASKS_NOTHING },
    Row { agent: Copilot, id: "allow-all", name: "Allow all", about: ASKS_NOTHING },
    Row { agent: Antigravity, id: "always-proceed", name: "Always proceed", about: ASKS_NOTHING },
    Row { agent: Kiro, id: "allow-all", name: "Allow all", about: ASKS_NOTHING },
    Row { agent: Grok, id: "always-approve", name: "Always approve", about: ASKS_NOTHING },
];
const ASKS_NOTHING: &str = "Does everything without asking";
pub const BYPASS: &str = "bypassPermissions";

/// Known, so that a session can show it, and never offered: it works only with rules that the person wrote for it.
const SHOWN: Row = Row { agent: Claude, id: "dontAsk", name: "Don't ask", about: "" };

fn mode(&Row { id, name, about, .. }: &Row) -> Mode {
    Mode { id: id.into(), name: name.into(), about: about.into() }
}

fn all() -> impl Iterator<Item = &'static Row> {
    OFFERED.iter().chain(&UNCHECKED)
}

/// The one without checks last. Whether one session takes them is for `session_modes` of the messaging.
pub fn offered(agent: Agent) -> Vec<Mode> {
    all().filter(|row| row.agent == agent).map(mode).collect()
}

pub fn unchecked(id: &str) -> bool {
    UNCHECKED.iter().any(|row| row.id == id)
}

/// Also one that is not offered.
pub fn known(agent: Agent, id: &str) -> Option<Mode> {
    all().chain([&SHOWN]).find(|row| row.agent == agent && row.id == id).map(mode)
}

pub const REFUSED: &str = "AgentMind does not offer this mode, so nothing was sent.";

/// Refuses a mode that this agent is not offered. It can come from another computer.
pub fn check(agent: Agent, id: Option<&str>) -> Result<(), String> {
    if id.is_none_or(|id| all().any(|row| row.agent == agent && row.id == id)) { Ok(()) } else { Err(REFUSED.into()) }
}

impl Modes {
    /// From another computer, with `short` for its words.
    pub fn from_there(self, short: impl Fn(&str) -> String) -> Self {
        let mode = |mode: Mode| {
            is_id(&mode.id).then(|| Mode {
                name: Some(short(&mode.name)).filter(|name| !name.is_empty()).unwrap_or(mode.id.clone()),
                about: short(&mode.about),
                id: mode.id,
            })
        };
        Self {
            now: self.now.and_then(mode),
            all: self.all.into_iter().filter_map(mode).take(50).collect(),
            note: short(&self.note),
            at_once: self.at_once,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_without_any_check_stands_last() {
        for agent in [Claude, Codex, Copilot, Antigravity, Kiro, Grok] {
            let all = offered(agent);
            let (last, others) = all.split_last().unwrap();
            assert!(
                last.is_unchecked() && !others.iter().any(Mode::is_unchecked) && check(agent, Some(&last.id)).is_ok()
            );
        }
        assert!(!offered(Cursor).iter().any(Mode::is_unchecked));
        assert!(known(Claude, "dontAsk").is_some() && check(Claude, Some("dontAsk")).is_err());
        assert!(check(Codex, Some(BYPASS)).is_err());
        assert!(check(Codex, Some("read-only")).is_ok() && check(Codex, None).is_ok());
        assert!(
            check(Codex, Some("plan")).is_err()
                && check(Cursor, Some("autopilot")).is_err()
                && check(Kiro, Some("autonomous")).is_err(),
            "each agent has its own"
        );
    }

    #[test]
    fn what_another_computer_says_is_looked_at() {
        let mode = |id: &str, name: &str| Mode { id: id.into(), name: name.into(), about: String::new() };
        let said = Modes {
            now: Some(mode("--yolo", "Plan")),
            all: vec![mode("a b", "Odd"), mode("plan", "")],
            note: "Open there".into(),
            at_once: true,
        };
        assert_eq!(
            said.from_there(str::to_string),
            Modes { now: None, all: vec![mode("plan", "plan")], note: "Open there".into(), at_once: true }
        );
    }
}
