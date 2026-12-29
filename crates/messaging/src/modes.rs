//! Which mode a session of this computer is in, and which ones a follow-up can choose for it.

use crate::{Agent, Homes, Res, acp, claude, codex, here, line, opencode, source, vscode};
use agentmind::ingest;
use agentmind::modes::{self, Modes};
use agentmind::store::Store;
use serde_json::Value;
use std::io::BufRead;
use std::path::Path;

/// What a teammate gets who chooses one. Their words go by the rules of ADR 0003, and those know no other mode.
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
            let at_once = line::ours(session).is_some();
            Ok(Modes { at_once, ..claude::choices(&homes.data, session, path) })
        }
        Agent::Codex => {
            let place = homes.codex_of(&path.to_string_lossy())?;
            let can = codex::can_choose(&place, session).map_err(|why| why.to_string());
            let found = modes(codex::present(path), can.is_ok());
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
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok if acp::takes(&path.to_string_lossy()) => {
            Ok(acp::session_modes(&homes.data, agent, session))
        }
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok | Agent::Cline => {
            Ok(Modes { note: "The mode of this session can only be changed where it runs.".into(), ..Modes::default() })
        }
    }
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
