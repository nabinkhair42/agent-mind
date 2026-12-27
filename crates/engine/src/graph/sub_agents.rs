//! The agents that a session started, and which of them work.

use super::{Doing, LiveMap};
use agentmind::live::LONGEST_TOOL;
use agentmind::subagents;
use agentmind_sync::LiveSession;
use rusqlite::{Connection, Result, params_from_iter};
use std::collections::HashMap;

/// An agent that a session started. Its id also opens its conversation, files and commits.
#[derive(Clone, PartialEq, Debug)]
pub struct SubAgent {
    pub id: String,
    pub task: String,
    /// What it was started as, such as `Explore`. Can be empty.
    pub role: String,
    pub state: SubAgentState,
    /// In seconds since 1970, or 0 when not known.
    pub started: i64,
    /// Last activity, in the same way.
    pub at: i64,
    /// Both again, in local time as `2026-01-31 14:05`, or empty.
    pub started_on: String,
    pub last_on: String,
    /// The sub-agent in the same list that started it. None when the session did.
    pub parent: Option<String>,
    pub files: usize,
    pub commits: usize,
    /// What it does at this moment, when it works and that is known.
    pub doing: Option<Doing>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SubAgentState {
    Working,
    /// It ended, also when it failed or was stopped.
    Finished,
    /// Nothing says that it ended, and nothing says that it still works.
    Unknown,
}

/// How long a model may be silent between two rows of a sub-agent's transcript and still count as working.
pub(crate) const SILENT: i64 = 10 * 60;

/// `open` is the session, when it is open, and `at` the sub-agent's last activity.
// shortcut: a sub-agent that a crash cut off in the last ten minutes still counts as working when nobody knows when its
// session was opened: in OpenCode and VS Code, whose lists can miss an open one, and in Codex when AgentMind did not see it
// closed. Ask OpenCode for the sub-agent itself if that matters.
pub(crate) fn agent_state(body: &str, at: i64, now: i64, open: Option<&LiveSession>) -> SubAgentState {
    let Some(tools) = subagents::state(body).0 else { return SubAgentState::Finished };
    let Some(open) = open else { return SubAgentState::Unknown };
    match open.started_at.map(|opened| at >= opened) {
        Some(false) => SubAgentState::Unknown, // Left over from before the session was closed and opened again.
        // A tool can take hours, as long as the session waits for it.
        Some(true) if tools > 0 && (open.busy != Some(false) || now - at < LONGEST_TOOL) => SubAgentState::Working,
        _ if now - at < SILENT => SubAgentState::Working,
        _ => SubAgentState::Unknown,
    }
}

/// The sub-agents of a session: working ones first, then by when they started, latest first.
pub fn sub_agents(conn: &Connection, session: &str, open: Option<&LiveSession>) -> Result<Vec<SubAgent>> {
    let mut agents = conn
        .prepare_cached(
            "SELECT n.id, n.label, n.body, coalesce(unixepoch(e.at), 0), coalesce(unixepoch(n.at), 0), unixepoch('now'),
               (SELECT p.src FROM edge s JOIN edge p ON p.src = s.dst AND p.rel = 'part_of' AND p.dst = ?1 WHERE s.src = n.id AND s.rel = 'started_by'),
               (SELECT count(*) FROM edge WHERE src = n.id AND rel = 'edited'), (SELECT count(*) FROM edge WHERE src = n.id AND rel = 'committed'),
               coalesce(strftime('%Y-%m-%d %H:%M', e.at, 'localtime'), ''), coalesce(strftime('%Y-%m-%d %H:%M', n.at, 'localtime'), '')
             FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'part_of' ORDER BY e.at DESC, n.id",
        )?
        .query_map([session], |r| {
            let (body, at): (String, i64) = (r.get(2)?, r.get(4)?);
            Ok(SubAgent {
                id: r.get(0)?,
                task: r.get(1)?,
                role: subagents::state(&body).1.into(),
                state: agent_state(&body, at, r.get(5)?, open),
                started: r.get(3)?,
                at,
                started_on: r.get(9)?,
                last_on: r.get(10)?,
                parent: r.get(6)?,
                files: r.get::<_, i64>(7)? as usize,
                commits: r.get::<_, i64>(8)? as usize,
                doing: None,
            })
        })?
        .collect::<Result<Vec<_>>>()?;
    agents.sort_by_key(|agent| agent.state != SubAgentState::Working);
    Ok(agents)
}

/// How many sub-agents work in each open session that has any. One query for all.
pub fn agents_working(conn: &Connection, live: &LiveMap) -> Result<HashMap<String, usize>> {
    let mut working = HashMap::new();
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT e.dst, n.body, coalesce(unixepoch(n.at), 0), unixepoch('now') FROM edge e JOIN node n ON n.id = e.src
         WHERE e.dst IN ({}) AND e.rel = 'part_of'",
        vec!["?"; live.len()].join(", ")
    ))?;
    let mut rows = stmt.query(params_from_iter(live.keys()))?;
    while let Some(row) = rows.next()? {
        let (session, body): (String, String) = (row.get(0)?, row.get(1)?);
        if agent_state(&body, row.get(2)?, row.get(3)?, live.get(&session)) == SubAgentState::Working {
            *working.entry(session).or_default() += 1;
        }
    }
    Ok(working)
}
