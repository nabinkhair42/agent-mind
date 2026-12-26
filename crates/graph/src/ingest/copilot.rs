//! Copilot writes what its sub-agents say and do into the transcript of their session. Here each row is read for the one
//! that it belongs to. Kiro has some rows about them in that of the session, too.

use super::rows::Event;
use super::{Pass, said};
use crate::store::clean_body;
use crate::subagents::Subagent;
use crate::turns::Turn;
use rusqlite::{Connection, OptionalExtension, Result};
use serde_json::Value;
use std::mem::replace;

/// What a pass knows of the session, or of one of its sub-agents, while it reads the row of another one.
#[derive(Default)]
pub(super) struct Aside {
    /// None for a helper that nobody started, and for the session.
    pub agent: Option<Subagent>,
    pub title: String,
    last: Turn,
    worked: bool,
}

/// The sub-agent that a row of Copilot belongs to, by its own id. Older versions name the call that started it instead.
pub fn helper(row: &Value) -> Option<String> {
    let d = &row["data"];
    let about = row["type"].as_str().is_some_and(|kind| kind.starts_with("subagent."));
    let id = row["agentId"].as_str().or(d[if about { "toolCallId" } else { "parentToolCallId" }].as_str())?;
    // It becomes part of an id of the graph.
    let id: String =
        id.chars().take(128).map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' }).collect();
    Some(id).filter(|id| !id.is_empty())
}

impl Pass {
    /// The next row belongs to this sub-agent, or to the session.
    pub(crate) fn turns_to(&mut self, conn: &Connection, who: Option<String>) -> Result<()> {
        let who = who.unwrap_or_default();
        if who == self.whose {
            return Ok(());
        }
        let next = match self.aside.remove(&who) {
            Some(next) => next,
            None => {
                let mut agent = Subagent::new(self.lead(), &who, None);
                if agent.load(conn)? {
                    let said = "SELECT min(n.body) FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' HAVING count(*) = 1";
                    let first = conn.prepare_cached(said)?.query_row([&agent.id], |r| r.get(0)).optional()?;
                    self.prompts.extend(first.map(|first| (who.clone(), first)));
                    Aside { title: agent.known.clone(), agent: Some(agent), ..Aside::default() }
                } else {
                    Aside::default()
                }
            }
        };
        let before = Aside {
            agent: replace(&mut self.agent, next.agent),
            title: replace(&mut self.src.title, next.title),
            last: replace(&mut self.last, next.last),
            worked: replace(&mut self.worked, next.worked),
        };
        self.subagent = !who.is_empty();
        self.aside.insert(replace(&mut self.whose, who), before);
        Ok(())
    }

    /// The agent's own id of the session.
    pub(crate) fn lead(&self) -> &str {
        self.session.trim_start_matches("session:")
    }

    /// A sub-agent starts. `asked` is the row of the call that started it, or null.
    pub(super) fn begins(&mut self, row: &Value) -> Option<Event> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let (asked, d) = (self.asked.take(), &row["data"]);
        let parent = helper(&asked).filter(|parent| *parent != self.whose);
        let new = Subagent::new(self.lead(), &self.whose, parent.as_deref());
        // One that goes on starts once more.
        let agent = self.agent.get_or_insert(new);
        agent.role = text(if d["agentDisplayName"].is_string() { &d["agentDisplayName"] } else { &d["agentName"] });
        agent.task = text(&asked["data"]["arguments"]["description"]);
        let prompt = text(&asked["data"]["arguments"]["prompt"]);
        self.prompts.insert(self.whose.clone(), clean_body(&prompt));
        said("user", &prompt, true)
    }
}

#[cfg(test)]
mod tests;
