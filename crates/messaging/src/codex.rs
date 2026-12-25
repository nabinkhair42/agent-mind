//! Codex's sessions: which are open, which can go on, and the way in for a follow-up to each.

mod server;

pub use server::listen;

use crate::agents::{self, codex_exec, older};
use crate::{Agent, AgentState, Blocked, LiveSession, Res};
use agentmind::{ingest, models::Choice, store::Store, turns};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs::{File, TryLockError};
use std::io::BufRead;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The first Codex that goes on with the sandbox and the approval rule that a session was saved with.
const NEEDED: &str = "0.174.0";

/// Codex holds a lock on `thread-writer-locks/<session>.lock` for as long as a session is open.
// shortcut: that folder is not documented, use a session list command when Codex has one.
pub fn sessions(home: &Path) -> Vec<LiveSession> {
    let open: Vec<String> = std::fs::read_dir(home.join("thread-writer-locks"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| is_locked(&entry.path()))
        .filter_map(|entry| Some(entry.file_name().to_str()?.strip_suffix(".lock")?.to_string()))
        .filter(|id| id.len() == 36) // Not `.coordination.lock`.
        .collect();
    if open.is_empty() {
        return Vec::new(); // Skips listing every transcript.
    }
    let rollouts = ingest::transcripts(&[(Agent::Codex, home)]);
    open.into_iter()
        .map(|id| {
            let rollout = rollouts.iter().find(|(_, path)| path.to_string_lossy().contains(&format!("{id}.jsonl")));
            let meta = rollout.and_then(|(_, path)| first_row(path)).unwrap_or_default();
            session(id, meta["payload"]["cwd"].as_str().unwrap_or_default().into(), None)
        })
        .collect()
}

fn session(id: String, cwd: String, busy: Option<bool>) -> LiveSession {
    LiveSession { agent: Agent::Codex, session: id, cwd, busy, started_at: None, needs_you: None, can_send: true, blocked: None }
}

fn is_open(home: &Path, session: &str) -> bool {
    is_locked(&home.join("thread-writer-locks").join(format!("{session}.lock")))
}

/// A crash leaves the file behind without its lock, so the file alone proves nothing.
fn is_locked(path: &Path) -> bool {
    File::open(path).is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

fn first_row(path: &Path) -> Option<Value> {
    let mut line = String::new();
    ingest::open(path, 0).ok()?.read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// Says which open sessions work, from the turns in their transcripts. Codex itself does not say it.
pub fn note_busy(store: &Store, live: &mut [LiveSession]) -> Res<()> {
    for session in live.iter_mut().filter(|session| session.agent == Agent::Codex) {
        session.busy = if ours().contains(&session.session) { Some(true) } else { turns::busy(&store.conn, &session.session)? };
    }
    Ok(())
}

/// The sessions that a `codex exec` of ours runs. It takes nothing from Codex's queue: a message that waits there when it
/// ends is started and cut off. So such a session is busy until the program has ended, also after its last row.
static OURS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn ours() -> MutexGuard<'static, BTreeSet<String>> {
    OURS.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn began(session: &str) {
    ours().insert(session.into());
}

pub fn ended(session: &str) {
    ours().remove(session);
}

/// Whether a finished session goes on with a follow-up here, or why Codex cannot do that. False without Codex.
pub fn goes_on() -> Result<bool, Blocked> {
    type Last = Option<(Instant, Result<bool, Blocked>)>;
    static LAST: Mutex<Last> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, known)) = *last
        && at.elapsed() < Duration::from_secs(30)
    {
        return known;
    }
    let now = match agents::agent(Agent::Codex, false) {
        AgentState::Found { version, .. } if older(&version, NEEDED) => Err(Blocked::UpdateCodex),
        AgentState::Found { .. } => Ok(true),
        _ => Ok(false),
    };
    *last = Some((Instant::now(), now));
    now
}

/// The finished sessions that have a follow-up waiting and can go on. `live` are the open ones.
pub fn finished(store: &Store, live: &[LiveSession]) -> Res<Vec<LiveSession>> {
    let mut stmt = store.conn.prepare_cached(
        "SELECT s.session, s.cwd, s.path FROM source s
         WHERE s.session IN (SELECT session FROM follow_up WHERE status = 'waiting' AND computer IS NULL) GROUP BY s.session",
    )?;
    let waiting = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<Vec<(String, String, String)>, _>>()?;
    let open = |id: &String| live.iter().any(|open| open.session == *id) || ours().contains(id);
    let waiting: Vec<_> = waiting.into_iter().filter(|(id, _, path)| Agent::of_source(path) == Agent::Codex && !open(id)).collect();
    if waiting.is_empty() || goes_on() != Ok(true) {
        return Ok(Vec::new());
    }
    for (id, ..) in &waiting {
        go_on_anew(store, id)?;
    }
    Ok(waiting.into_iter().map(|(id, cwd, _)| session(id, cwd, Some(false))).collect())
}

/// Whoever writes after a session was stopped or failed wants it to go on. What waited before that does not start by itself,
/// and without credit nothing does.
fn go_on_anew(store: &Store, session: &str) -> Res<()> {
    let anew = "SELECT EXISTS (SELECT 1 FROM turn t WHERE t.session = ?1 AND t.why <> 'credit' AND unixepoch(t.paused) <=
        (SELECT at FROM follow_up WHERE session = ?1 AND status = 'waiting' ORDER BY coalesce(place, id) LIMIT 1))";
    if store.conn.prepare_cached(anew)?.query_row([session], |r| r.get(0))? {
        turns::go_on(&store.conn, session)?;
    }
    Ok(())
}

/// An open session gets the text through Codex's own queue, and the program that has it open does the writing. A finished
/// one goes on in the background as the same session, with the rights it had. Codex sees to it that only one program
/// writes in a session: when somebody opens it at this moment, it says so and sends nothing.
pub fn send(home: &Path, session: &LiveSession, text: &str) -> Res<()> {
    if !is_open(home, &session.session) {
        let folder = Path::new(&session.cwd);
        if !folder.is_dir() {
            return Err("The folder of this session does not exist any more, so Codex cannot go on in it.".into());
        }
        match codex_exec(Some(&session.session), folder, text, &Choice::default()) {
            Err(e) if e.to_string().contains("already has an active writer") => {}
            done => return done.map(drop),
        }
    }
    agents::send(session, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    #[test]
    fn open_sessions_are_the_locked_ones() {
        let home = std::env::temp_dir().join(format!("agentmind-codex-{}", std::process::id()));
        let (locks, day) = (home.join("thread-writer-locks"), home.join("sessions/2026/01/02"));
        std::fs::create_dir_all(&locks).unwrap();
        std::fs::create_dir_all(&day).unwrap();
        let id = |n: u8| format!("00000000-0000-7000-8000-00000000000{n}");
        let mut held = Vec::new();
        for (n, source) in [(1, "cli"), (2, "vscode"), (3, "cli")] {
            let row = format!(r#"{{"type":"session_meta","payload":{{"cwd":"/w{n}","source":"{source}"}}}}"#);
            let file = day.join(format!("rollout-2026-01-02T03-04-05-{}.jsonl", id(n)));
            if n == 1 {
                // Codex keeps an old transcript compressed until something is added to it.
                let packed = ruzstd::encoding::compress_to_vec((row + "\n").as_bytes(), ruzstd::encoding::CompressionLevel::Fastest);
                std::fs::write(file.with_extension("jsonl.zst"), packed).unwrap();
            } else {
                std::fs::write(file, row + "\n").unwrap();
            }
            let lock = File::create(locks.join(format!("{}.lock", id(n)))).unwrap();
            if n != 3 {
                lock.lock().unwrap();
                held.push(lock);
            }
        }
        let mut got: Vec<_> = sessions(&home).into_iter().map(|s| (s.session, s.cwd, s.can_send)).collect();
        got.sort();
        drop(held);
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(got, [(id(1), "/w1".into(), true), (id(2), "/w2".into(), true)]);
    }

    #[test]
    fn a_session_works_while_its_transcript_or_our_own_program_says_so() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let busy = |id: &str| {
            let mut live = [session(id.into(), String::new(), None), LiveSession { agent: Agent::Copilot, ..session("works".into(), String::new(), None) }];
            note_busy(&store, &mut live).unwrap();
            assert_eq!(live[1].busy, None, "another agent speaks for itself");
            live[0].busy
        };
        store.conn.execute_batch(
            "INSERT INTO turn(session, started, ended) VALUES
               ('works', strftime('%Y-%m-%dT%H:%M:%fZ'), ''), ('free', '2026-01-02T03:04:05.000Z', '2026-01-02T03:05:05.000Z')",
        ).unwrap();
        assert_eq!(["works", "free", "never read"].map(busy), [Some(true), Some(false), None]);
        began("free");
        assert_eq!(busy("free"), Some(true), "its last row is there, but the program has not ended");
        ended("free");
        assert_eq!(busy("free"), Some(false));
    }

    #[test]
    fn what_waited_before_a_stop_does_not_start_a_finished_session() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        crate::enqueue(&store, "s", "one").unwrap();
        let waits = |why: &str, ago: i64| {
            store.conn.execute("INSERT OR REPLACE INTO turn(session, paused, why) VALUES ('s', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1), ?2)", params![format!("{ago} seconds"), why]).unwrap();
            go_on_anew(&store, "s").unwrap();
            turns::paused(&store.conn).unwrap().contains_key("s")
        };
        assert_eq!([waits("stopped", -60), waits("error", -60), waits("stopped", 60), waits("credit", -60)], [false, false, true, true]);
    }
}
