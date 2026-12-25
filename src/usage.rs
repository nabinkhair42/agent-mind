//! How many tokens the agents used, as they write it down themselves: never estimated, and without prices.
//! `docs/agents.md` says where each agent keeps the numbers and what must not be counted twice.

mod meter;

use crate::ingest::{Agent, last_used, open, parent_session, session_id};
use crate::models::{Choice, is_id};
use crate::secrets::clean;
use crate::store::Store;
use crate::{live, steps, team};
pub(crate) use meter::Meter;
use meter::sane;
use regex::bytes::Regex;
use rusqlite::{Connection, OptionalExtension, Result, Row, Transaction, TransactionBehavior, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Read};
use std::ops::AddAssign;
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

type Res<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// One row for each answer of a model, under a key that the answer also has in a copy of it. So what is read again,
/// resumed or forked counts once.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS usage(
  key TEXT PRIMARY KEY, session TEXT NOT NULL, agent TEXT NOT NULL, at INTEGER NOT NULL, model TEXT NOT NULL,
  fresh INTEGER NOT NULL, cached INTEGER NOT NULL, written INTEGER NOT NULL, output INTEGER NOT NULL, reasoning INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS usage_session ON usage(session);
CREATE INDEX IF NOT EXISTS usage_at ON usage(at);
-- How full the context window of a session was at its last answer. `used` is NULL after a compaction that did not say it.
CREATE TABLE IF NOT EXISTS context(session TEXT PRIMARY KEY, at INTEGER NOT NULL, used INTEGER, size INTEGER) WITHOUT ROWID;
";

/// No kind is part of another one, except `reasoning`.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Tokens {
    /// Input that the model read for the first time.
    pub fresh: i64,
    /// Input that came from the provider's cache.
    pub cached: i64,
    /// Input that was put into the cache.
    pub written: i64,
    /// With the thinking.
    pub output: i64,
    /// The part of `output` that was thinking. 0 also when the agent does not say it.
    pub reasoning: i64,
}

impl Tokens {
    pub fn total(&self) -> i64 {
        self.fresh + self.cached + self.written + self.output
    }

    /// From five columns that begin at `from`.
    fn of(row: &Row, from: usize) -> Result<Self> {
        Ok(Self { fresh: row.get(from)?, cached: row.get(from + 1)?, written: row.get(from + 2)?, output: row.get(from + 3)?, reasoning: row.get(from + 4)? })
    }

    /// For agents whose input includes the cache.
    fn split(input: i64, cached: i64, written: i64, output: i64, reasoning: i64) -> Self {
        Self { fresh: (input - cached - written).max(0), cached, written, output, reasoning }
    }
}

impl AddAssign for Tokens {
    fn add_assign(&mut self, more: Self) {
        self.fresh += more.fresh;
        self.cached += more.cached;
        self.written += more.written;
        self.output += more.output;
        self.reasoning += more.reasoning;
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Window {
    pub used: i64,
    /// Only when the agent writes it down.
    pub size: Option<i64>,
}

/// What one session used, with its sub-agents.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Usage {
    pub total: Tokens,
    /// By the id of the model, most tokens first. Empty for an unknown one.
    pub models: Vec<(String, Tokens)>,
    pub window: Option<Window>,
}

/// What all sessions used in some days, each list with most tokens first, but `days` in order.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Totals {
    pub total: Tokens,
    /// By local date, such as `2026-01-02`. A day without use is left out.
    pub days: Vec<(String, Tokens)>,
    /// By `Agent::name`.
    pub agents: Vec<(String, Tokens)>,
    pub models: Vec<(String, Tokens)>,
    /// By the project's name. Empty for sessions without one.
    pub projects: Vec<(String, Tokens)>,
    /// False while old transcripts are still being counted.
    pub complete: bool,
}

/// Whether old transcripts wait to be counted. OpenCode's sessions are read by `opencode` itself.
const WAITING: &str = "FROM source WHERE counted = 0 AND path NOT LIKE '%opencode.db#%'";

/// Counts transcripts that were read before AgentMind knew tokens, the latest first, for about `time`. Returns whether
/// some are left. One that cannot be read now goes to `unread` and is passed over until the caller takes it out again.
/// The graph is only locked while the numbers of one are written.
// shortcut: one transcript is read in one go, about a second for each GB, stop within it if somebody has such.
pub fn fill(store: &mut Store, time: Duration, unread: &mut HashSet<String>) -> Res<bool> {
    static ABOUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""usage"|"compact_boundary"|"turn_context"|"token_count"|"token_usage_record"|"session\.shutdown"|"assistant\.message""#).unwrap()
    });
    let begun = Instant::now();
    while begun.elapsed() < time {
        let Some((path, offset)) = next(&store.conn, unread)? else { return Ok(false) };
        let (agent, plain) = (Agent::of_source(&path), Path::new(&path));
        let parent = parent_session(plain).filter(|_| agent == Agent::Claude);
        let session = parent.clone().unwrap_or_else(|| session_id(agent, plain));
        let file = steps::file(&path).filter(|_| matches!(agent, Agent::Claude | Agent::Codex | Agent::Copilot));
        let mut meter = Meter::new(&store.conn, agent, file.as_deref().unwrap_or(plain), &session, parent.is_some())?;
        let mut read = |file: &Path| -> io::Result<()> {
            let (mut text, mut line, mut used) = (open(file, 0)?.take(offset as u64), Vec::new(), Choice::default());
            while text.read_until(b'\n', &mut line)? > 0 {
                if ABOUT.is_match(&line) && let Ok(row) = serde_json::from_slice::<Value>(&line) {
                    last_used(agent, &row, &mut used);
                    meter.row(&row, &used);
                }
                line.clear();
            }
            Ok(())
        };
        if let Some(Err(e)) = file.as_deref().map(&mut read) {
            eprintln!("agentmind: did not count the tokens in all of {:?}: {e}", plain.file_name().unwrap_or_default());
            // A damaged one stays so. Anything else can pass, such as a lock of another program.
            if e.kind() != io::ErrorKind::InvalidData {
                unread.insert(path);
                continue;
            }
        }
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // When more of it was read in the meantime, it is still waiting.
        if tx.execute("UPDATE source SET counted = 1 WHERE path = ?1 AND offset = ?2", params![path, offset])? > 0 {
            meter.save(&tx)?;
        }
        tx.commit()?;
    }
    Ok(next(&store.conn, unread)?.is_some())
}

/// The path of the latest transcript that waits, and how much of it was read.
fn next(conn: &Connection, unread: &HashSet<String>) -> Result<Option<(String, i64)>> {
    let mut rows = conn.prepare_cached(&format!("SELECT path, offset {WAITING} ORDER BY modified DESC"))?;
    rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.find(|row| !matches!(row, Ok((path, _)) if unread.contains(path))).transpose()
}

fn waits(conn: &Connection) -> Result<bool> {
    conn.prepare_cached(&format!("SELECT EXISTS (SELECT 1 {WAITING})"))?.query_row([], |r| r.get(0))
}

const SUMS: &str = "sum(fresh), sum(cached), sum(written), sum(output), sum(reasoning)";

/// None when nothing is known about it.
pub fn of(conn: &Connection, session: &str) -> Result<Option<Usage>> {
    let mut models: Vec<(String, Tokens)> = conn
        .prepare_cached(&format!("SELECT model, {SUMS} FROM usage WHERE session = ?1 GROUP BY model"))?
        .query_map([session], |r| Ok((r.get(0)?, Tokens::of(r, 1)?)))?
        .collect::<Result<_>>()?;
    models.sort_by_key(|(_, tokens)| -tokens.total());
    let mut total = Tokens::default();
    models.iter().for_each(|(_, tokens)| total += *tokens);
    let window = conn
        .prepare_cached("SELECT used, size FROM context WHERE session = ?1 AND used > 0")?
        .query_row([session], |r| Ok(Window { used: r.get(0)?, size: r.get(1)? }))
        .optional()?;
    let usage = Usage { total, models, window };
    Ok((usage != Usage::default()).then_some(usage))
}

/// What was used today and on the `days` - 1 days before, in local time, without the computers in `apart`.
pub fn totals(conn: &Connection, days: u32, apart: impl Fn(i64) -> bool) -> Result<Totals> {
    let mut rows = conn.prepare_cached(&format!(
        "SELECT session, date(at, 'unixepoch', 'localtime'), agent, model,
           coalesce((SELECT p.label FROM edge e JOIN node p ON p.id = e.dst WHERE e.src = session AND e.rel = 'in' LIMIT 1), ''), {SUMS}
         FROM usage WHERE at >= unixepoch('now', 'localtime', 'start of day', ?1, 'utc') GROUP BY 1, 2, 3, 4"
    ))?;
    let mut rows = rows.query([format!("-{} days", days.saturating_sub(1))])?;
    let (mut total, mut lists) = (Tokens::default(), [(); 4].map(|()| HashMap::<String, Tokens>::new()));
    while let Some(row) = rows.next()? {
        if team::from_computer(row.get_ref(0)?.as_str()?).is_some_and(&apart) {
            continue;
        }
        let tokens = Tokens::of(row, 5)?;
        total += tokens;
        for (i, list) in lists.iter_mut().enumerate() {
            *list.entry(row.get(i + 1)?).or_default() += tokens;
        }
    }
    let [mut days, agents, models, projects] = lists.map(|list| {
        let mut list: Vec<_> = list.into_iter().collect();
        list.sort_by(|(a, x), (b, y)| y.total().cmp(&x.total()).then(a.cmp(b)));
        list
    });
    days.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(Totals { total, days, agents, models, projects, complete: !waits(conn)? })
}

/// Most lines that a session tells a teammate: one for each model of a day.
const TOLD: usize = 200;

/// What a session tells teammates about its tokens, as lines of numbers. See `hear`.
// shortcut: older days than fit are left out, about half a year of daily use, add them to the oldest line if somebody has such a session.
pub(crate) fn tell(conn: &Connection, session: &str) -> Result<Vec<String>> {
    let mut lines: Vec<String> = conn
        .prepare_cached(&format!(
            "SELECT max(at), model, {SUMS} FROM usage WHERE session = ?1 GROUP BY date(at, 'unixepoch', 'localtime'), model ORDER BY 1 DESC LIMIT {TOLD}"
        ))?
        .query_map([session], |r| {
            let (at, model, t): (i64, String, _) = (r.get(0)?, r.get(1)?, Tokens::of(r, 2)?);
            Ok(format!("usage {at} {} {} {} {} {} {model}", t.fresh, t.cached, t.written, t.output, t.reasoning))
        })?
        .collect::<Result<_>>()?;
    let window = "SELECT at, used, coalesce(size, 0) FROM context WHERE session = ?1 AND used > 0";
    let window = conn.prepare_cached(window)?.query_row([session], |r| Ok(format!("window {} {} {}", r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)));
    lines.extend(window.optional()?);
    Ok(lines)
}

/// Replaces what a teammate's session said before. What is no such line is left out. Returns by how many rows it grew.
pub(crate) fn hear<'a>(tx: &Transaction, session: &str, agent: Option<Agent>, lines: impl Iterator<Item = &'a str>) -> Result<i64> {
    let old = tx.prepare_cached("DELETE FROM usage WHERE session = ?1")?.execute([session])? as i64;
    tx.prepare_cached("DELETE FROM context WHERE session = ?1")?.execute([session])?;
    let (mut new, soon) = (0, live::now() + 86400);
    for line in lines.filter(|line| !line.is_empty()).take(TOLD + 1) {
        let mut words = line.split(' ');
        let kind = words.next();
        let mut number = || words.next().and_then(|n| n.parse().ok()).map(sane);
        let Some(at) = number().map(|at| at.min(soon)) else { continue };
        match kind {
            Some("usage") => {
                let (Some(fresh), Some(cached), Some(written), Some(output), Some(reasoning)) = (number(), number(), number(), number(), number()) else { continue };
                let model = words.next().filter(|id| is_id(id)).map(clean).unwrap_or_default().to_string();
                let agent = agent.map_or("", Agent::name);
                new += tx
                    .prepare_cached("INSERT OR REPLACE INTO usage VALUES (?1 || '/' || ?2 || '/' || ?4, ?1, ?3, ?2, ?4, ?5, ?6, ?7, ?8, ?9)")?
                    .execute(params![session, at, agent, model, fresh, cached, written, output, reasoning])? as i64;
            }
            Some("window") => {
                let (Some(used), size) = (number(), number()) else { continue };
                tx.prepare_cached("INSERT OR REPLACE INTO context VALUES (?1, ?2, ?3, nullif(?4, 0))")?.execute(params![session, at, used, size])?;
            }
            _ => {}
        }
    }
    Ok(new - old)
}

#[cfg(test)]
mod tests;
