//! How large the context window of an OpenCode or a Copilot session is. Both write down only what stands in it, and their
//! servers tell the size with the model.

use crate::{Agent, Homes, LiveSession, Res, opencode, vscode};
use agentmind::store::{Store, held};
use agentmind::usage;
use rusqlite::OptionalExtension;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The time of the answer after which the size of a session was asked for. The next one can come from another model.
static ASKED: Mutex<BTreeMap<String, i64>> = Mutex::new(BTreeMap::new());

/// Keeps the sizes for those of the open sessions that answered since the last time.
pub fn note_sizes(store: &Store, homes: &Homes, agent: Agent, open: &[LiveSession]) -> Res<()> {
    if !matches!(agent, Agent::OpenCode | Agent::Copilot) {
        return Ok(());
    }
    let mut new = Vec::new();
    // The program of a session that AgentMind runs tells the size itself.
    for session in open.iter().filter(|session| !crate::line::has(&session.session)) {
        let sql = "SELECT at FROM context WHERE session = 'session:' || ?1 AND used > 0";
        let at: Option<i64> = store.conn.prepare_cached(sql)?.query_row([&session.session], |r| r.get(0)).optional()?;
        if let Some(at) = at
            && held(&ASKED).insert(session.session.clone(), at) != Some(at)
        {
            new.push((session.session.clone(), session.cwd.clone()));
        }
    }
    if new.is_empty() {
        return Ok(());
    }
    let sizes = if agent == Agent::OpenCode {
        opencode::sizes(&homes.opencode, &new)
    } else {
        vscode::sizes(&homes.vscode, new)
    };
    for (session, size) in sizes {
        usage::sized(&store.conn, &format!("session:{session}"), size)?;
    }
    Ok(())
}
