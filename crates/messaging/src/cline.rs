//! Which sessions of Cline work, from the files that Cline writes itself. Nothing can be sent to them: its server is broken
//! in ways that matter, see `docs/agents.md`.

use crate::acp::running;
use crate::{Agent, LiveSession, Res};
use agentmind::cline::manifest;
use agentmind::live::{LONGEST_TOOL, now, seconds};
use agentmind::store::Store;
use serde_json::Value;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Why it takes nothing, and where the person can go on.
pub const ELSEWHERE: &str = "Go on with this session in Cline.";

/// Only those that work. An idle one can have no window any more: Cline's background program keeps it, and its files do not
/// tell that apart. A crash leaves `running` behind, so the program has to be there too, and to have written something in the
/// last hour.
pub fn sessions(store: &Store) -> Res<Vec<LiveSession>> {
    let sql = "SELECT s.session, s.path, s.cwd, (SELECT max(ended) FROM turn_time WHERE owner = 'session:' || s.session),
                 (SELECT max(e.at) FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = 'session:' || s.session AND e.rel = 'said_in' AND n.label = 'user')
               FROM source s WHERE s.modified > ?1 AND substr(s.path, -14) = '.messages.json'";
    let mut stmt = store.conn.prepare_cached(sql)?;
    let rows = stmt.query_map([(now() - LONGEST_TOOL) * 1_000_000_000], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })?;
    let mut live = Vec::new();
    for row in rows {
        let (session, path, cwd, ended, asked): (String, String, String, Option<String>, Option<String>) = row?;
        let file = manifest(Path::new(&path));
        // Beside a sub-agent it is about its session.
        if file.file_stem().is_some_and(|name| *name == *session) && works(&file, ended, asked) {
            live.push(LiveSession {
                agent: Agent::Cline,
                session,
                cwd,
                busy: Some(true),
                started_at: None,
                needs_you: None,
                can_send: false,
                blocked: None,
                joins: false,
            });
        }
    }
    Ok(live)
}

/// `ended` is when its last turn ended, and `asked` when the person last said something.
fn works(manifest: &Path, ended: Option<String>, asked: Option<String>) -> bool {
    let about: Value =
        std::fs::read(manifest).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    let written = manifest.metadata().and_then(|about| about.modified()).ok();
    let written = written.and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |at| at.as_secs() as i64);
    // An older Cline left `running` there after the last answer.
    let over = ended.is_some_and(|ended| {
        asked.is_none_or(|asked| asked < ended) && seconds(&ended).is_some_and(|ended| written <= ended)
    });
    let program = about["pid"].as_u64().and_then(|pid| pid.try_into().ok()).filter(|pid| *pid > 0);
    about["status"] == "running" && !over && program.and_then(running) == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::ingest::Ingester;
    use serde_json::json;

    #[test]
    fn only_a_session_whose_program_runs_works() {
        let dir = std::env::temp_dir().join(format!("agentmind-cline-works-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("sessions").join("17_a");
        std::fs::create_dir_all(&folder).unwrap();
        let mut store = Store::open(&dir.join("t.db")).unwrap();
        let log = folder.join("17_a.messages.json");
        let mut look = |status: &str, pid: u32, answer: Option<i64>| {
            let ts = |second: i64| (now() + second) * 1000;
            let mut said = vec![json!({"role": "user", "content": "Add coupons", "ts": ts(-60)})];
            said.extend(answer.map(|at| json!({"role": "assistant", "content": "Done.", "ts": ts(at)})));
            std::fs::write(&log, json!({"messages": said}).to_string()).unwrap();
            let about = json!({"session_id": "17_a", "status": status, "pid": pid, "cwd": "/none/shop"});
            std::fs::write(folder.join("17_a.json"), about.to_string()).unwrap();
            Ingester::new().file(&mut store, Agent::Cline, &log).unwrap();
            let live = sessions(&store).unwrap();
            assert!(live.iter().all(|one| one.session == "17_a" && !one.can_send));
            live.len()
        };
        let own = std::process::id();
        assert_eq!(look("running", own, None), 1);
        assert_eq!(look("idle", own, None), 0, "nobody knows whether a window is open");
        assert_eq!(look("running", 0, None), 0);
        assert_eq!(look("running", 99_999_999, None), 0, "the program crashed");
        assert_eq!(look("running", own, Some(-30)), 1, "a new turn began after that answer");
        assert_eq!(look("running", own, Some(30)), 0, "nothing was written after the last answer");
        assert_eq!(crate::enqueue(&store, "17_a", "And the docs").unwrap_err().to_string(), ELSEWHERE);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
