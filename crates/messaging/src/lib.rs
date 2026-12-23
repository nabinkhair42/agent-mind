//! Finds running agent sessions, delivers queued follow-ups to them and starts new ones.

mod agents;

use agentmind::store::Store;
use rusqlite::{OptionalExtension, params};
use std::path::{Path, PathBuf};

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Agent {
    Claude,
    Codex,
}

/// An agent session that is running on this machine right now.
#[derive(Debug, Clone)]
pub struct LiveSession {
    pub agent: Agent,
    /// Matches the graph's node id without its `session:` prefix.
    pub session: String,
    pub cwd: String,
    /// None when the agent does not say.
    pub busy: Option<bool>,
    pub can_send: bool,
}

#[derive(Debug, Clone)]
pub struct Queued {
    pub id: i64,
    pub session: String,
    pub text: String,
    /// "waiting", "sent" or "failed: <why>". "sent" means the agent accepted it, not that it has answered.
    pub status: String,
}

/// Longest message in bytes: Windows allows about 32,000 characters in one command.
pub const MAX_BYTES: usize = 30_000;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS follow_up(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  session TEXT NOT NULL,
  text TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'waiting',
  claimed_at INTEGER);
CREATE INDEX IF NOT EXISTS follow_up_session ON follow_up(session, id);
CREATE INDEX IF NOT EXISTS follow_up_status ON follow_up(status);
";

/// Asks the installed agents, which takes about a quarter of a second: call it off the UI thread.
pub fn live_sessions() -> Vec<LiveSession> {
    agents::live()
}

/// Saves a follow-up. It is delivered once the session is free, never as an interrupt.
pub fn enqueue(store: &Store, session: &str, text: &str) -> Res<i64> {
    check(text)?;
    store.conn.execute_batch(SCHEMA)?;
    store.conn.execute("INSERT INTO follow_up(session, text) VALUES (?1, ?2)", params![session, text])?;
    Ok(store.conn.last_insert_rowid())
}

/// Every follow-up for one session, oldest first.
pub fn queued(store: &Store, session: &str) -> Res<Vec<Queued>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached(
        "SELECT id, session, text, CASE status WHEN 'sending' THEN 'waiting' ELSE status END
         FROM follow_up WHERE session = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map([session], |r| {
        Ok(Queued { id: r.get(0)?, session: r.get(1)?, text: r.get(2)?, status: r.get(3)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Delivers what can be delivered now and returns how many were sent. Safe to call from several processes.
pub fn deliver(store: &Store) -> Res<usize> {
    store.conn.execute_batch(SCHEMA)?;
    fail_abandoned(store)?;
    let waiting: bool =
        store.conn.query_row("SELECT EXISTS(SELECT 1 FROM follow_up WHERE status = 'waiting')", [], |r| r.get(0))?;
    if !waiting {
        return Ok(0);
    }
    deliver_to(store, &agents::live(), agents::send)
}

/// Starts a new session on this computer and returns its id. `cwd` must be a project the graph already
/// knows, because another device can ask for this.
pub fn start(agent: Agent, cwd: &str, text: &str) -> Res<String> {
    check(text)?;
    let data = match std::env::var_os("AGENTMIND_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::home_dir().ok_or("cannot find your home folder")?.join(".agentmind"),
    };
    let graph = data.join("graph.db");
    if !graph.exists() {
        return Err("AgentMind has not found any projects on this computer yet.".into());
    }
    let folder = known_project(&Store::open(&graph)?, cwd)?;
    match agent {
        Agent::Claude => agents::start_claude(&folder, text),
        Agent::Codex => agents::start_codex(&folder, text),
    }
}

fn check(text: &str) -> Res<()> {
    if text.trim().is_empty() {
        return Err("Write a message first.".into());
    }
    if text.len() > MAX_BYTES {
        return Err("This message is too long. Keep it under 30,000 characters.".into());
    }
    Ok(())
}

fn known_project(store: &Store, cwd: &str) -> Res<PathBuf> {
    let folder = Path::new(cwd);
    let real = folder.canonicalize().ok().filter(|p| p.is_dir()).ok_or("That folder does not exist on this computer.")?;
    let mut stmt = store.conn.prepare("SELECT DISTINCT cwd FROM source")?;
    for known in stmt.query_map([], |r| r.get::<_, String>(0))? {
        if Path::new(&known?).canonicalize().is_ok_and(|p| p == real) {
            return Ok(folder.to_path_buf());
        }
    }
    Err("No agent has worked in that folder yet, so AgentMind will not start one there.".into())
}

fn deliver_to(store: &Store, live: &[LiveSession], send: impl Fn(&LiveSession, &str) -> Res<()>) -> Res<usize> {
    let mut sent = 0;
    for session in live.iter().filter(|s| s.busy != Some(true)) {
        while let Some((id, text)) = claim(store, &session.session)? {
            let result = send(session, &text);
            let status = match &result {
                Ok(()) => "sent".to_string(),
                Err(e) => format!("failed: {e}"),
            };
            store.conn.execute("UPDATE follow_up SET status = ?2 WHERE id = ?1", params![id, status])?;
            sent += result.is_ok() as usize;
        }
    }
    Ok(sent)
}

/// Takes the session's oldest waiting row. One statement, so only one process can win it; a session
/// with a send in progress is skipped, so a later message never overtakes an earlier one.
fn claim(store: &Store, session: &str) -> Res<Option<(i64, String)>> {
    Ok(store
        .conn
        .query_row(
            "UPDATE follow_up SET status = 'sending', claimed_at = unixepoch()
             WHERE id = (SELECT min(id) FROM follow_up WHERE session = ?1 AND status = 'waiting')
               AND NOT EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND status = 'sending')
             RETURNING id, text",
            [session],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// A process that died mid-send may or may not have delivered its row. Sending it again could make an
/// agent do the work twice, so it is marked failed and the user decides. Two minutes is well past the
/// longest a send can take.
fn fail_abandoned(store: &Store) -> Res<()> {
    store.conn.execute(
        "UPDATE follow_up SET status = 'failed: AgentMind closed while sending this, so it may have arrived. \
         Check the session before you send it again.'
         WHERE status = 'sending' AND claimed_at < unixepoch() - 120",
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::Mutex;

    fn memory() -> Store {
        Store::open(Path::new(":memory:")).unwrap()
    }

    fn live(session: &str, busy: Option<bool>) -> LiveSession {
        LiveSession { agent: Agent::Codex, session: session.into(), cwd: String::new(), busy, can_send: true }
    }

    fn statuses(store: &Store, session: &str) -> Vec<String> {
        queued(store, session).unwrap().into_iter().map(|q| q.status).collect()
    }

    #[test]
    fn processes_delivering_together_send_each_message_once_and_in_order() {
        let dir = std::env::temp_dir().join(format!("agentmind-queue-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("graph.db");
        let store = Store::open(&path).unwrap();
        let expected: Vec<String> = (0..40).map(|i| i.to_string()).collect();
        for text in &expected {
            enqueue(&store, "a", text).unwrap();
        }
        let got = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| {
                    let store = Store::open(&path).unwrap();
                    while statuses(&store, "a").contains(&"waiting".to_string()) {
                        deliver_to(&store, &[live("a", None)], |_, text| {
                            got.lock().unwrap().push(text.to_string());
                            Ok(())
                        })
                        .unwrap();
                    }
                });
            }
        });
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(got.into_inner().unwrap(), expected);
    }

    #[test]
    fn a_busy_session_waits_and_others_do_not() {
        let store = memory();
        enqueue(&store, "busy", "later").unwrap();
        enqueue(&store, "free", "now").unwrap();
        enqueue(&store, "closed", "when it is back").unwrap();
        let got = RefCell::new(Vec::new());
        let send = |s: &LiveSession, _: &str| {
            got.borrow_mut().push(s.session.clone());
            Ok(())
        };
        assert_eq!(deliver_to(&store, &[live("busy", Some(true)), live("free", Some(false))], send).unwrap(), 1);
        assert_eq!(*got.borrow(), ["free"]);
        assert_eq!(statuses(&store, "busy"), ["waiting"]);
        assert_eq!(statuses(&store, "closed"), ["waiting"]);
        assert_eq!(deliver_to(&store, &[live("busy", Some(false))], send).unwrap(), 1);
        assert_eq!(statuses(&store, "busy"), ["sent"]);
    }

    #[test]
    fn a_failure_keeps_its_reason_and_is_not_retried() {
        let store = memory();
        enqueue(&store, "a", "one").unwrap();
        assert_eq!(deliver_to(&store, &[live("a", None)], |_, _| Err("no answer".into())).unwrap(), 0);
        assert_eq!(statuses(&store, "a"), ["failed: no answer"]);
        assert_eq!(deliver_to(&store, &[live("a", None)], |_, _| Ok(())).unwrap(), 0);
    }

    #[test]
    fn a_row_claimed_by_a_dead_process_is_failed_not_resent() {
        let store = memory();
        enqueue(&store, "a", "one").unwrap();
        enqueue(&store, "a", "two").unwrap();
        claim(&store, "a").unwrap().unwrap();
        fail_abandoned(&store).unwrap();
        assert!(claim(&store, "a").unwrap().is_none(), "a send in progress holds the session");
        assert_eq!(statuses(&store, "a"), ["waiting", "waiting"]);
        store.conn.execute("UPDATE follow_up SET claimed_at = claimed_at - 121 WHERE status = 'sending'", []).unwrap();
        fail_abandoned(&store).unwrap();
        assert!(statuses(&store, "a")[0].starts_with("failed: AgentMind closed"));
        assert_eq!(claim(&store, "a").unwrap().unwrap().1, "two");
    }

    #[test]
    fn empty_and_oversized_messages_are_refused() {
        let store = memory();
        assert!(enqueue(&store, "a", " \n").is_err());
        assert!(enqueue(&store, "a", &"x".repeat(MAX_BYTES + 1)).is_err());
    }
}
