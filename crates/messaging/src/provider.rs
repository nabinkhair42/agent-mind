//! A name or an archive that the person sets in AgentMind also stands at the provider, where the provider documents a
//! way and the person can undo it there (ADR 0021, note of 3 January 2027). Nothing of it deletes.

use crate::{Agent, Homes, Res, codex, opencode, source};
use agentmind::secrets::clean;
use agentmind::store::Store;
use serde_json::json;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Rename,
    Archive,
}

/// What the person set. An empty name is never sent: OpenCode would write a new one, and a name is not taken away.
#[derive(Clone, PartialEq, Debug)]
pub enum Set {
    Name(String),
    Archive(bool),
}

impl Set {
    pub fn change(&self) -> Change {
        if matches!(self, Self::Name(_)) { Change::Rename } else { Change::Archive }
    }
}

/// Why the provider cannot take it from outside, in a sentence for the tooltip after "Only in AgentMind: ". None where
/// it can. The table in `docs/providers/README.md` says the same, and a test reads it.
///
/// None of the ACP programs that were asked (Antigravity 1.6.5, Kiro 3.14.0, Cursor 2026.11.22, Grok Build 2.0.25)
/// names `title` in `sessionCapabilities`, so `session/set_title` goes nowhere yet.
pub fn only_here(agent: Agent, change: Change) -> Option<String> {
    let rename = change == Change::Rename;
    match agent {
        Agent::Codex | Agent::OpenCode => None,
        Agent::Claude if rename => Some("Claude Code takes a name only when a session starts.".into()),
        Agent::Claude => Some("Claude Code archives a session only by hand, in its own list.".into()),
        Agent::Copilot if rename => Some("Copilot takes a name only when a session starts.".into()),
        Agent::Cline => Some("AgentMind only reads Cline.".into()),
        _ => Some(format!(
            "{} has no way to {} a session from outside.",
            agent.title(),
            if rename { "rename" } else { "archive" }
        )),
    }
}

/// The agent of a session of this device, as its transcript says. None for one without a transcript.
pub fn agent_of(store: &Store, session: &str) -> Option<Agent> {
    let (path, _) = source(store, session.trim_start_matches("session:")).ok()??;
    Some(Agent::of_source(&path))
}

/// Can take half a minute. An error says why the provider did not take it. Nothing here is a reason to undo what
/// stands in AgentMind.
pub fn set(agent: Agent, homes: &Homes, session: &str, what: &Set) -> Res<()> {
    let session = session.trim_start_matches("session:");
    if only_here(agent, what.change()).is_some() || matches!(what, Set::Name(name) if name.trim().is_empty()) {
        return Ok(());
    }
    match (agent, what) {
        (Agent::Codex, Set::Name(name)) => codex::set_there(homes, session, "thread/name/set", json!({ "name": name })),
        (Agent::Codex, Set::Archive(on)) => {
            codex::set_there(homes, session, if *on { "thread/archive" } else { "thread/unarchive" }, json!({}))
        }
        (Agent::OpenCode, Set::Name(title)) => opencode::update(&homes.opencode, session, json!({ "title": title })),
        (Agent::OpenCode, Set::Archive(on)) => opencode::update(&homes.opencode, session, json!({ "archived": on })),
        _ => Ok(()),
    }
}

/// For the log of AgentMind: one line, through the secret filter.
pub fn line(session: &str, what: &Set, why: &dyn std::fmt::Display) -> String {
    let what = if what.change() == Change::Rename { "name" } else { "archive" };
    let said =
        clean(&format!("agentmind: the {what} of {session} stands here only, its provider did not take it: {why}"));
    said.lines().next().unwrap_or_default().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table of the docs has the same yes and no as `only_here`.
    #[test]
    fn the_table_of_the_docs_says_what_only_here_says() {
        let page =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/providers/README.md")).unwrap();
        // Claude Code, Codex, OpenCode, Copilot in VS Code, Copilot in a terminal, Cursor, Antigravity, Kiro, Grok Build, Cline.
        let columns = [
            Agent::Claude,
            Agent::Codex,
            Agent::OpenCode,
            Agent::Copilot,
            Agent::Copilot,
            Agent::Cursor,
            Agent::Antigravity,
            Agent::Kiro,
            Agent::Grok,
            Agent::Cline,
        ];
        for (row, change) in [
            ("| A name set in AgentMind stands there too |", Change::Rename),
            ("| The archive of AgentMind stands there too |", Change::Archive),
        ] {
            let cells: Vec<_> = page.lines().find_map(|line| line.strip_prefix(row)).unwrap().split('|').collect();
            for (agent, cell) in columns.iter().zip(&cells) {
                assert_eq!(cell.trim() == "yes", only_here(*agent, change).is_none(), "{} {row}", agent.title());
            }
        }
    }

    #[test]
    fn a_reason_reads_after_only_in_agentmind() {
        let cursor = only_here(Agent::Cursor, Change::Rename).unwrap();
        assert_eq!(cursor, "Cursor has no way to rename a session from outside.");
    }

    #[test]
    fn the_log_says_it_in_one_line() {
        let said = line("a", &Set::Name("x".into()), &"no\nmore");
        assert!(!said.contains('\n') && said.starts_with("agentmind: the name of a stands here only"), "{said}");
    }
}
