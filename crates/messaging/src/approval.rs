//! What an agent wants and only the person can allow, with a click in the window. A command is a program of its own, so it
//! leaves its question in the graph and waits for the answer.

use crate::Res;
use crate::runs::{Caller, program};
use crate::started::Wanted;
use agentmind::models::Choice;
use agentmind::secrets;
use agentmind::store::Store;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Until then the person can still answer.
const OPEN: i64 = 600;
const APPROVALS: &str = "CREATE TABLE IF NOT EXISTS approval(
  id INTEGER PRIMARY KEY AUTOINCREMENT, session TEXT NOT NULL, what TEXT NOT NULL, at INTEGER NOT NULL,
  heard INTEGER NOT NULL, -- when the command last looked for the answer
  program TEXT NOT NULL, known INTEGER NOT NULL, plan TEXT, answer TEXT, why TEXT)";

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum What {
    /// The first use of a control room's role by a program that AgentMind does not run. With the title of the other session.
    Lead {
        student: String,
    },
    Start(Box<Wanted>),
}

/// What comes of `Wanted` when the engine has looked up all names. The person sees this before they say yes.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Plan {
    pub task: String,
    /// `Agent::name`.
    pub agent: String,
    /// Its id. None: the usual one.
    pub account: Option<String>,
    /// How the person calls it. None when there is only one.
    pub account_name: Option<String>,
    /// Empty for this device.
    pub computer: String,
    pub device: String,
    pub folder: String,
    pub project: String,
    /// A new worktree with this name.
    pub worktree: Option<String>,
    pub choice: Choice,
    /// Empty when the agent decides.
    pub mode: String,
    pub model: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Approval {
    pub id: i64,
    /// The agent's own id of the session whose agent wants it.
    pub session: String,
    pub what: What,
    /// Of `What::Start`, once it is known.
    pub plan: Option<Plan>,
    /// Which program wants it, for `runs::allow`: a yes is for this one, whoever else asks meanwhile.
    pub program: String,
    /// It comes from the program of the session itself, see `runs`.
    pub known: bool,
    /// The command still waits. Else its session has to hear of the answer in another way.
    pub waits: bool,
}

/// The same approval of a program stands there once, and a command that comes later gets its answer. None without one in time.
pub(crate) fn approval(
    store: &Store,
    session: &str,
    what: &What,
    caller: &Caller,
    known: bool,
) -> Res<Option<Result<String, String>>> {
    store.conn.execute_batch(APPROVALS)?;
    let (program, limit) = (program(caller), caller.waits);
    let what = secrets::clean(&serde_json::to_string(what)?);
    store.conn.execute("DELETE FROM approval WHERE at < unixepoch() - ?1", [OPEN])?;
    let same = "SELECT id FROM approval WHERE session = ?1 AND what = ?2 AND program = ?3 ORDER BY id LIMIT 1";
    let id: i64 = match store.conn.query_row(same, [session, &what, &program], |r| r.get(0)).optional()? {
        Some(id) => id,
        None => store.conn.query_row(
            "INSERT INTO approval(session, what, program, known, at, heard) VALUES (?1, ?2, ?3, ?4, unixepoch(), unixepoch()) RETURNING id",
            params![session, what, program, known],
            |r| r.get(0),
        )?,
    };
    let begun = Instant::now();
    loop {
        let row = |r: &rusqlite::Row| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?));
        let said = store.conn.query_row("SELECT answer, why FROM approval WHERE id = ?1", [id], row).optional()?;
        let answer = match said {
            Some((Some(answer), _)) => Ok(answer),
            Some((_, Some(why))) => Err(why),
            Some(_) if begun.elapsed() < limit => {
                store
                    .conn
                    .execute("UPDATE approval SET heard = unixepoch() WHERE id = ?1 AND heard < unixepoch()", [id])?;
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            _ => return Ok(None),
        };
        store.conn.execute("DELETE FROM approval WHERE id = ?1", [id])?;
        return Ok(Some(answer));
    }
}

/// Those without an answer, the oldest first.
pub fn approvals(store: &Store) -> Res<Vec<Approval>> {
    store.conn.execute_batch(APPROVALS)?;
    let sql = "SELECT id, session, what, heard >= unixepoch() - 3, plan, known, program FROM approval WHERE answer IS NULL AND why IS NULL AND at > unixepoch() - ?1 ORDER BY id";
    let row = |r: &rusqlite::Row| {
        let Ok(what) = serde_json::from_str(&r.get::<_, String>(2)?) else { return Ok(None) };
        let plan = r.get::<_, Option<String>>(4)?.and_then(|plan| serde_json::from_str(&plan).ok());
        let (id, session, program) = (r.get(0)?, r.get(1)?, r.get(6)?);
        Ok(Some(Approval { id, session, what, plan, program, known: r.get(5)?, waits: r.get(3)? }))
    };
    let found = store.conn.prepare_cached(sql)?.query_map([OPEN], row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(found.into_iter().flatten().collect())
}

pub fn plan_approval(store: &Store, id: i64, plan: &Plan) -> Res<()> {
    store.conn.execute("UPDATE approval SET plan = ?2 WHERE id = ?1", params![id, serde_json::to_string(plan)?])?;
    Ok(())
}

/// The error is a sentence for the agent.
pub fn answer_approval(store: &Store, id: i64, answer: &Result<String, String>) -> Res<()> {
    let (answer, why) = (answer.as_ref().ok(), answer.as_ref().err());
    store.conn.execute("UPDATE approval SET answer = ?2, why = ?3 WHERE id = ?1", params![id, answer, why])?;
    Ok(())
}
