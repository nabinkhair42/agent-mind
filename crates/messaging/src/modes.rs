//! Which mode a session of this computer is in, and which ones a follow-up can choose for it.

use crate::queue::chosen;
use crate::{Agent, Homes, Res, SCHEMA, acp, claude, codex, here, line, opencode, source, vscode};
use agentmind::ingest;
use agentmind::modes::{self, Modes};
use agentmind::store::Store;
use serde_json::Value;
use std::io::BufRead;
use std::path::Path;

/// For whoever is no person and no control room of the session.
pub const NOT_YOURS: &str = "Only the person at that computer can choose the mode.";

const ELSEWHERE: &str = "Open in a program that keeps its mode. Change it there.";

/// Can take ten seconds. Whether a follow-up still can is looked at again when it goes.
pub fn session_modes(store: &Store, homes: &Homes, session: &str) -> Res<Modes> {
    let found = modes_now(store, homes, session)?;
    if !here::is_waiting(store, session)? {
        return Ok(found);
    }
    // The other program lets go of it before the next message goes, so that can choose any of them.
    let agent = source(store, session)?.map(|(path, _)| Agent::of_source(&path));
    let all = agent.map_or(Vec::new(), modes::offered);
    Ok(Modes { all: if found.note.is_empty() { found.all } else { all }, note: String::new(), ..found })
}

fn modes_now(store: &Store, homes: &Homes, session: &str) -> Res<Modes> {
    let Some((path, _)) = source(store, session)? else { return Err("That session is not on this computer.".into()) };
    let (agent, path) = (Agent::of_source(&path), Path::new(&path));
    let modes = |now: Option<&str>, can: bool| Modes {
        now: now.and_then(|id| modes::known(agent, id)),
        all: if can { modes::offered(agent) } else { Vec::new() },
        ..Modes::default()
    };
    match agent {
        Agent::Claude => {
            let ours = claude::line::ours(session);
            let for_turn = ours.as_ref().is_some_and(|ours| ours.lends());
            Ok(Modes { at_once: ours.is_some(), for_turn, ..claude::choices(&homes.data, session, path) })
        }
        Agent::Codex => {
            let place = homes.codex_of(&path.to_string_lossy())?;
            let can = codex::can_choose(&place, session).map_err(|why| why.to_string());
            let turn = last(path, "turn_context").unwrap_or_default();
            let began = went_with(store, session, turn["timestamp"].as_str())?;
            let found = modes(began.as_deref().or(codex::mode_of(&turn)), can.is_ok());
            let open = can.is_err_and(|why| why == codex::ELSEWHERE);
            Ok(if open {
                Modes { all: found.now.iter().cloned().collect(), note: ELSEWHERE.into(), ..found }
            } else {
                found
            })
        }
        Agent::OpenCode => opencode::modes(&homes.opencode, session),
        Agent::Copilot => {
            let last = last(path, "session.mode_changed")
                .and_then(|row| modes::known(agent, row["data"]["newMode"].as_str()?));
            if vscode::wrote(path) {
                let closed = |_| Modes {
                    all: last.iter().cloned().collect(),
                    now: last,
                    note: "Open it in VS Code to change the mode.".into(),
                    ..Modes::default()
                };
                return Ok(vscode::modes(&homes.vscode, session).unwrap_or_else(closed));
            }
            let all = acp::session_modes(&homes.data, agent, session);
            Ok(Modes { now: all.now.or(last), ..all })
        }
        Agent::Grok if !line::has(session) && path.ends_with("updates.jsonl") => Ok(Modes::default()),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok if acp::takes(&path.to_string_lossy()) => {
            Ok(acp::session_modes(&homes.data, agent, session))
        }
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok | Agent::Cline => {
            Ok(Modes { note: "The mode of this session can only be changed where it runs.".into(), ..Modes::default() })
        }
    }
}

/// The mode of the last text that went out after the last turn of the record, which began at `turn`. Codex writes down a turn,
/// and the mode of it, only seconds after it began.
fn went_with(store: &Store, session: &str, turn: Option<&str>) -> Res<Option<String>> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT choice FROM follow_up WHERE session = ?1 AND computer IS NULL AND choice IS NOT NULL
                 AND status IN ('sending', 'given', 'sent') AND claimed_at >= coalesce(unixepoch(?2), 0) ORDER BY claimed_at DESC, id DESC";
    let mut stmt = store.conn.prepare_cached(sql)?;
    let all = stmt.query_map([Some(session), turn], |r| Ok(chosen(r.get(0)?).mode))?;
    Ok(all.collect::<Result<Vec<_>, _>>()?.into_iter().flatten().next())
}

pub(crate) fn last(transcript: &Path, kind: &str) -> Option<Value> {
    let mut found = None;
    for line in ingest::open(transcript, 0).ok()?.split(b'\n') {
        let line = line.ok()?;
        // Its type stands at the beginning, so the long ones are not read as JSON.
        if line[..line.len().min(400)].windows(kind.len()).any(|part| part == kind.as_bytes()) {
            found = serde_json::from_slice(&line).ok().filter(|row: &Value| row["type"] == kind).or(found);
        }
    }
    found
}
