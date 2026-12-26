//! The modes that an agent works in: what it may do without a question, or how it goes about its work. `docs/modes.md`
//! says where each of them comes from, and which agents take one from AgentMind.

use crate::ingest::Agent::{self, Antigravity, Claude, Codex, Copilot, Cursor, Kiro};
use crate::models::is_id;
use serde::{Deserialize, Serialize};

/// A mode as a menu shows it.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Mode {
    /// What the agent calls it, for `Choice::mode`.
    pub id: String,
    /// What the agent's own window calls it.
    pub name: String,
    /// What it allows, in one short line.
    pub about: String,
}

/// The modes of one session.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Modes {
    /// None when it is not known.
    pub now: Option<Mode>,
    /// Those that a follow-up can choose. Empty when it can choose none.
    pub all: Vec<Mode>,
}

type Row = (Agent, &'static str, &'static str, &'static str);

/// Those of OpenCode are the person's own agents, so its server lists them.
const OFFERED: [Row; 22] = [
    (Claude, "default", "Manual", "Asks before each change"),
    (Claude, "acceptEdits", "Accept edits", "Edits files without asking"),
    (Claude, "plan", "Plan", "Looks around and writes a plan"),
    (Claude, "auto", "Auto", "Asks only for what looks risky"),
    (Codex, "read-only", "Read only", "Changes nothing"),
    (Codex, "workspace", "Workspace", "Edits files in the project"),
    (Codex, "approve-for-me", "Approve for me", "A review allows it to do more"),
    (Copilot, "interactive", "Interactive", "Works step by step with you"),
    (Copilot, "plan", "Plan", "Plans first, then does it"),
    (Copilot, "autopilot", "Autopilot", "Goes on until it is done"),
    (Cursor, "agent", "Agent", "Asks before it runs commands"),
    (Cursor, "plan", "Plan", "Looks around and writes a plan"),
    (Cursor, "ask", "Ask", "Answers and changes nothing"),
    (Antigravity, "default", "Default", "Asks before each change"),
    (Antigravity, "accept-edits", "Accept edits", "Edits files without asking"),
    (Antigravity, "auto", "Auto", "Asks only for what looks risky"),
    (Antigravity, "plan", "Plan", "Looks around and writes a plan"),
    (Kiro, "vibe", "Default", "Works step by step with you"),
    (Kiro, "spec", "Spec", "Writes a specification first"),
    (Kiro, "quick-spec", "Quick spec", "A shorter specification first"),
    (Kiro, "bug-fix", "Bug fix", "Finds the cause before the fix"),
    (Kiro, "plan", "Plan", "Looks around and writes a plan"),
];

/// Known, so that a session can show them, and never offered: without any check nobody would stop a mistake, and
/// `dontAsk` works only with rules that the person wrote for it.
const SHOWN: [Row; 3] = [(Claude, "dontAsk", "Don't ask", ""), (Claude, "bypassPermissions", "Bypass permissions", ""), (Codex, "full-access", "Full access", "")];

fn mode(&(_, id, name, about): &Row) -> Mode {
    Mode { id: id.into(), name: name.into(), about: about.into() }
}

/// The modes that AgentMind can give this agent. Whether one session takes them is for `session_modes` of the messaging.
pub fn offered(agent: Agent) -> Vec<Mode> {
    OFFERED.iter().filter(|row| row.0 == agent).map(mode).collect()
}

/// The mode with this id, also one that is not offered.
pub fn known(agent: Agent, id: &str) -> Option<Mode> {
    OFFERED.iter().chain(&SHOWN).find(|row| row.0 == agent && row.1 == id).map(mode)
}

pub const REFUSED: &str = "AgentMind does not offer this mode, so nothing was sent.";

/// Refuses a mode that this agent is not offered. It can come from another computer.
pub fn check(agent: Agent, id: Option<&str>) -> Result<(), String> {
    if id.is_none_or(|id| OFFERED.iter().any(|row| row.0 == agent && row.1 == id)) { Ok(()) } else { Err(REFUSED.into()) }
}

impl Modes {
    /// What another computer says, with `short` for its words.
    pub fn from_there(self, short: impl Fn(&str) -> String) -> Self {
        let mode = |mode: Mode| is_id(&mode.id).then(|| Mode { name: Some(short(&mode.name)).filter(|name| !name.is_empty()).unwrap_or(mode.id.clone()), about: short(&mode.about), id: mode.id });
        Self { now: self.now.and_then(mode), all: self.all.into_iter().filter_map(mode).take(50).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_without_any_check_is_known_and_never_offered() {
        for (agent, open) in [(Claude, "bypassPermissions"), (Claude, "dontAsk"), (Codex, "full-access")] {
            assert!(known(agent, open).is_some() && check(agent, Some(open)).is_err());
            assert!(offered(agent).iter().all(|mode| mode.id != open));
        }
        assert!(check(Codex, Some("read-only")).is_ok() && check(Codex, None).is_ok());
        assert!(check(Codex, Some("plan")).is_err() && check(Cursor, Some("autopilot")).is_err() && check(Kiro, Some("autonomous")).is_err(), "each agent has its own");
    }

    #[test]
    fn what_another_computer_says_is_looked_at() {
        let mode = |id: &str, name: &str| Mode { id: id.into(), name: name.into(), about: String::new() };
        let said = Modes { now: Some(mode("--yolo", "Plan")), all: vec![mode("a b", "Odd"), mode("plan", "")] };
        assert_eq!(said.from_there(str::to_string), Modes { now: None, all: vec![mode("plan", "plan")] });
    }
}
