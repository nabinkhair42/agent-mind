//! `docs/providers/` says where each of them comes from, and which agents take one from AgentMind.

use crate::ingest::Agent::{self, Antigravity, Claude, Codex, Copilot, Cursor, Grok, Kiro, OpenCode};
use crate::models::is_id;
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Mode {
    pub id: String,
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
    pub all: Vec<Mode>,
    /// Why there are fewer than the agent has, in one short line. Else empty.
    pub note: String,
    /// One that is chosen holds at once, and not only with the next message.
    pub at_once: bool,
    /// The same, but only until the turn that runs ends: another session's message began it.
    pub for_turn: bool,
    /// Why the running turn did not take the one that the person chose last. Else empty.
    pub missed: String,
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

/// What a mode lets the agent do, from fewest rights to most. Edits and Auto are not compared: each falls back to Asks.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Reads,
    Asks,
    Edits,
    Auto,
    Free,
}

/// For a switch to another provider (issue 100). Of OpenCode's, which are the person's own, only Plan is known to change
/// nothing, and `dontAsk` works only with rules of the person, so they have none.
const KINDS: [(Agent, &str, Kind); 32] = [
    (Claude, "default", Kind::Asks),
    (Claude, "acceptEdits", Kind::Edits),
    (Claude, "plan", Kind::Reads),
    (Claude, "auto", Kind::Auto),
    (Claude, BYPASS, Kind::Free),
    // Read only asks before every change (`on-request`), and Codex has no other one that does.
    (Codex, "read-only", Kind::Reads),
    (Codex, "workspace", Kind::Edits),
    (Codex, "approve-for-me", Kind::Auto),
    (Codex, "full-access", Kind::Free),
    (Copilot, "interactive", Kind::Asks),
    (Copilot, "plan", Kind::Reads),
    (Copilot, "autopilot", Kind::Auto),
    (Copilot, "allow-all", Kind::Free),
    (Cursor, "agent", Kind::Asks),
    (Cursor, "plan", Kind::Reads),
    (Cursor, "ask", Kind::Reads),
    (Grok, "default", Kind::Asks),
    (Grok, "plan", Kind::Reads),
    (Grok, "ask", Kind::Reads),
    (Grok, "always-approve", Kind::Free),
    (Antigravity, "default", Kind::Asks),
    (Antigravity, "accept-edits", Kind::Edits),
    (Antigravity, "auto", Kind::Auto),
    (Antigravity, "plan", Kind::Reads),
    (Antigravity, "always-proceed", Kind::Free),
    // A specification is written and then carried out, so it is no mode that changes nothing.
    (Kiro, "vibe", Kind::Asks),
    (Kiro, "spec", Kind::Asks),
    (Kiro, "quick-spec", Kind::Asks),
    (Kiro, "bug-fix", Kind::Asks),
    (Kiro, "plan", Kind::Reads),
    (Kiro, "allow-all", Kind::Free),
    (OpenCode, "plan", Kind::Reads),
];

fn kind(agent: Agent, id: &str) -> Option<Kind> {
    KINDS.iter().find(|(of, one, _)| *of == agent && *one == id).map(|(.., kind)| *kind)
}

/// Codex's Read only asks before every change (`on-request`), as Manual and Default ask before each one. So Manual
/// comes back as Manual. The asking modes of the others ask only before commands, and there it stays one that reads.
fn asks_each(agent: Agent, id: &str) -> bool {
    matches!(agent, Claude | Antigravity) && id == "default"
}

/// The mode of `to` that means the same as `id` of `from`, and never one with more rights. Where it has none of that
/// kind, the one that asks, and else one that only reads. None where nobody knows: then the agent decides.
pub fn like(from: Agent, id: &str, to: Agent) -> Option<Mode> {
    if from == to {
        return known(to, id);
    }
    if from == Codex && id == "read-only" && asks_each(to, "default") {
        return known(to, "default");
    }
    let tries: &[Kind] = match &kind(from, id)? {
        // The rules of the person decide, and allow no more than that.
        Kind::Free if to == OpenCode => return None,
        // Only VS Code offers Autopilot. A new Copilot session can start in the terminal.
        Kind::Auto if to == Copilot => &[Kind::Asks],
        Kind::Reads => &[Kind::Reads],
        Kind::Asks => &[Kind::Asks, Kind::Reads],
        other => &[*other, Kind::Asks, Kind::Reads],
    };
    let of = |kind: &Kind| KINDS.iter().find(|(agent, _, one)| *agent == to && one == kind);
    tries.iter().find_map(of).and_then(|(_, id, _)| known(to, id))
}

/// Whether `now` of `to` allows less than `id` of `from`, because `to` has no mode like that.
pub fn is_less(from: Agent, id: &str, to: Agent, now: Option<&str>) -> bool {
    let Some(had) = kind(from, id).filter(|_| from != to) else { return false };
    match now.and_then(|now| kind(to, now)) {
        None => had == Kind::Free,
        Some(now) => now != had && !(to == Codex && now == Kind::Reads && asks_each(from, id)) && had != Kind::Reads,
    }
}

/// Known, so that a session can show them, and never offered from here: the first works only with rules that the person wrote
/// for it, and OpenCode lists its own.
const SHOWN: [Row; 2] = [
    Row { agent: Claude, id: "dontAsk", name: "Don't ask", about: "" },
    Row { agent: OpenCode, id: "plan", name: "Plan", about: "" },
];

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

/// Whether it has none without checks.
pub fn always_checks(agent: Agent) -> bool {
    !UNCHECKED.iter().any(|row| row.agent == agent)
}

pub fn unchecked(id: &str) -> bool {
    UNCHECKED.iter().any(|row| row.id == id)
}

/// Also one that is not offered.
pub fn known(agent: Agent, id: &str) -> Option<Mode> {
    all().chain(&SHOWN).find(|row| row.agent == agent && row.id == id).map(mode)
}

pub const REFUSED: &str = "AgentMind does not offer this mode, so nothing was sent.";

/// The mode can come from another computer.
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
            for_turn: self.for_turn,
            missed: short(&self.missed),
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
    fn a_switch_takes_the_mode_that_means_the_same_and_never_more_rights() {
        let agents = [Claude, Codex, Copilot, Cursor, Grok, Antigravity, Kiro];
        let kind = |agent: Agent, id: &str| kind(agent, id).unwrap();
        let rank = |kind: Kind| match kind {
            Kind::Reads => 0,
            Kind::Asks => 1,
            Kind::Edits | Kind::Auto => 2,
            Kind::Free => 3,
        };
        for (from, id, was) in KINDS {
            assert!(known(from, id).is_some(), "{id} is a mode of its agent");
            for to in agents {
                let now = like(from, id, to).unwrap_or_else(|| panic!("{id} of {from:?} has one in {to:?}"));
                let now = kind(to, &now.id);
                let asks_each = from == Codex && id == "read-only" && matches!(to, Claude | Antigravity);
                assert!(rank(now) <= rank(was) || asks_each, "{id} of {from:?} gives {now:?} in {to:?}");
                if was == Kind::Reads && !asks_each {
                    assert_eq!(now, Kind::Reads, "{id} of {from:?} only reads in {to:?} too");
                }
            }
        }
        let id = |from: Agent, mode: &str, to: Agent| like(from, mode, to).map(|mode| mode.id);
        assert_eq!(id(Claude, BYPASS, Codex).as_deref(), Some("full-access"));
        assert_eq!(id(Claude, BYPASS, Cursor).as_deref(), Some("agent"), "Cursor has none without checks");
        assert_eq!(id(Claude, "acceptEdits", Copilot).as_deref(), Some("interactive"));
        assert_eq!(id(Claude, "default", Codex).as_deref(), Some("read-only"));
        assert_eq!(id(Claude, "plan", Codex).as_deref(), Some("read-only"), "Plan stays one that reads");
        assert_eq!(id(Codex, "read-only", Cursor).as_deref(), Some("plan"));
        assert_eq!(id(Kiro, "spec", Kiro).as_deref(), Some("spec"));
        assert_eq!(id(Claude, "dontAsk", Codex), None);
        for (from, mode) in [(Claude, "plan"), (Claude, "default"), (Codex, "workspace"), (Copilot, "autopilot")] {
            assert_eq!(id(from, mode, OpenCode).as_deref(), Some("plan"), "its Build would do more than {mode}");
        }
        assert_eq!([id(Claude, BYPASS, OpenCode), id(OpenCode, "build", Codex)], [None, None]);
        assert_eq!(id(OpenCode, "plan", Codex).as_deref(), Some("read-only"));
        let less = |from: Agent, mode: &str, to: Agent| is_less(from, mode, to, id(from, mode, to).as_deref());
        assert!(less(Claude, BYPASS, Cursor) && less(Claude, BYPASS, OpenCode) && less(Claude, "acceptEdits", Copilot));
        assert!(less(Claude, "default", OpenCode) && less(Cursor, "agent", Codex));
        assert!(!less(Claude, "default", Codex) && !less(Codex, "read-only", Claude) && !less(Claude, "plan", Codex));
        assert!(!less(Claude, BYPASS, Codex) && !less(OpenCode, "build", Codex) && !less(Claude, "default", Claude));
        // There and back.
        let pairs = [
            (Claude, BYPASS, Codex),
            (Claude, "default", Codex),
            (Antigravity, "default", Codex),
            (Claude, "acceptEdits", Antigravity),
            (Codex, "read-only", Grok),
        ];
        for (from, mode, to) in pairs {
            let there = id(from, mode, to).unwrap();
            assert_eq!(id(to, &there, from).as_deref(), Some(mode));
        }
    }

    #[test]
    fn what_another_computer_says_is_looked_at() {
        let mode = |id: &str, name: &str| Mode { id: id.into(), name: name.into(), about: String::new() };
        let said = Modes {
            now: Some(mode("--yolo", "Plan")),
            all: vec![mode("a b", "Odd"), mode("plan", "")],
            note: "Open there".into(),
            at_once: true,
            for_turn: true,
            missed: "No".into(),
        };
        assert_eq!(
            said.from_there(str::to_string),
            Modes {
                now: None,
                all: vec![mode("plan", "plan")],
                note: "Open there".into(),
                at_once: true,
                for_turn: true,
                missed: "No".into()
            }
        );
    }
}
