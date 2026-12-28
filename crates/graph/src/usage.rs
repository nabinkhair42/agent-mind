//! How many tokens the agents used, as they write it down themselves: never estimated. Only `context` shares a real number
//! among several texts, and `price` says what the tokens would cost.
//! `docs/agents.md` says where each agent keeps the numbers and what must not be counted twice.

mod context;
mod limits;
mod meter;
mod price;

use crate::error::Res;
use crate::ingest::{Agent, last_used, open, parent_session, session_id};
use crate::models::{Choice, is_id};
use crate::secrets::clean;
use crate::store::Store;
use crate::{live, rollout, steps};
pub use context::{Bar, Breakdown, Part, Written, sized, written};
pub use limits::{Limit, answered, claude as claude_limits, forget_limits, limits};
pub(crate) use meter::Meter;
use meter::sane;
pub use price::Cost;
use price::{Mode, STEP};
use regex::bytes::Regex;
use rusqlite::{Connection, OptionalExtension, Result, Row, Transaction, TransactionBehavior, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Read};
use std::ops::AddAssign;
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// One row for each answer of a model, under a key that the answer also has in a copy of it. So what is read again,
/// resumed or forked counts once.
pub(crate) fn prepare(conn: &Connection) -> Result<()> {
    conn.execute_batch(SCHEMA)?;
    conn.execute_batch(limits::SCHEMA)
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS usage(
  key TEXT PRIMARY KEY, session TEXT NOT NULL, agent TEXT NOT NULL, at INTEGER NOT NULL, model TEXT NOT NULL,
  fresh INTEGER NOT NULL, cached INTEGER NOT NULL, written INTEGER NOT NULL, output INTEGER NOT NULL, reasoning INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS usage_session ON usage(session);
-- How full the context window of a session was at its last answer. `used` is NULL after a compaction that did not say it.
CREATE TABLE IF NOT EXISTS context(session TEXT PRIMARY KEY, at INTEGER NOT NULL, used INTEGER, size INTEGER) WITHOUT ROWID;
";

/// What the price of an answer depends on beside its tokens. `hour` of the written ones stay in the cache for an hour, `mode`
/// is a `Mode`, and `cost` what the agent itself wrote down, in millionths of a dollar. A teammate tells the finished
/// costs, which are the others.
pub(crate) const PRICED: &str = "
ALTER TABLE usage ADD COLUMN hour INTEGER NOT NULL DEFAULT 0;
ALTER TABLE usage ADD COLUMN mode INTEGER NOT NULL DEFAULT 0;
ALTER TABLE usage ADD COLUMN cost INTEGER NOT NULL DEFAULT 0;
ALTER TABLE usage ADD COLUMN cost_fresh INTEGER NOT NULL DEFAULT 0;
ALTER TABLE usage ADD COLUMN cost_cached INTEGER NOT NULL DEFAULT 0;
ALTER TABLE usage ADD COLUMN cost_written INTEGER NOT NULL DEFAULT 0;
ALTER TABLE usage ADD COLUMN cost_output INTEGER NOT NULL DEFAULT 0;
ALTER TABLE usage ADD COLUMN unpriced INTEGER NOT NULL DEFAULT 0;
DROP INDEX IF EXISTS usage_at;
DROP INDEX IF EXISTS usage_time;
-- All that `usage_by_time` reads, so that the sums of 90 days need no look at the rows themselves.
CREATE INDEX usage_time ON usage(at, session, agent, model, fresh, cached, written, output, reasoning, hour, mode, cost,
  cost_fresh, cost_cached, cost_written, cost_output, unpriced);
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
    pub(crate) fn of(row: &Row, from: usize) -> Result<Self> {
        Ok(Self {
            fresh: row.get(from)?,
            cached: row.get(from + 1)?,
            written: row.get(from + 2)?,
            output: row.get(from + 3)?,
            reasoning: row.get(from + 4)?,
        })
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

/// Tokens, and what they would cost.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Spent {
    pub tokens: Tokens,
    pub cost: Cost,
}

impl AddAssign for Spent {
    fn add_assign(&mut self, more: Self) {
        self.tokens += more.tokens;
        self.cost += more.cost;
    }
}

/// The sums that `Spent::of` reads, and by what else than the model they have to be grouped.
pub(crate) static SPENT: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{SUMS}, sum(cost_fresh), sum(cost_cached), sum(cost_written), sum(cost_output), sum(cost), sum(unpriced), sum(hour), mode, {} AS step",
        *STEP
    )
});
pub(crate) const APART: &str = "mode, step, cost > 0";

impl Spent {
    /// From the columns of `SPENT`, which begin at `from`. `told` are those of a teammate, who added up several answers and
    /// so has to say the costs as well.
    pub(crate) fn of(row: &Row, from: usize, model: &str, told: bool) -> Result<Self> {
        let n = |ix: usize| row.get::<_, i64>(from + ix);
        let tokens = Tokens::of(row, from)?;
        let cost = Cost { fresh: n(5)?, cached: n(6)?, written: n(7)?, output: n(8)?, whole: n(9)?, unpriced: n(10)? };
        if told || cost.whole > 0 {
            return Ok(Self { tokens, cost });
        }
        let mode = [Mode::Plain, Mode::Fast, Mode::Sum]
            .into_iter()
            .find(|mode| *mode as i64 == n(12).unwrap_or_default())
            .unwrap_or_default();
        let cost = price::cost(model, &tokens, n(11)?, mode, n(13)?)
            .unwrap_or(Cost { unpriced: tokens.total(), ..Cost::default() });
        Ok(Self { tokens, cost })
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

/// Whether old transcripts wait to be counted. OpenCode's sessions are read by `opencode` itself.
const WAITING: &str = "FROM source WHERE counted = 0 AND path NOT LIKE '%opencode.db#%'";

/// Counts transcripts that were read before AgentMind knew tokens, the latest first, for about `time`. Returns whether
/// some are left. One that cannot be read now goes to `unread` and is passed over until the caller takes it out again.
/// The graph is only locked while the numbers of one are written.
// shortcut: one transcript is read in one go, about a second for each GB, stop within it if somebody has such.
pub fn fill(store: &mut Store, time: Duration, unread: &mut HashSet<String>) -> Res<bool> {
    static ABOUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""usage"|"compact_boundary"|"turn_context"|"token_count"|"token_usage_record"|"session\.shutdown"|"assistant\.message""#).expect("a valid pattern")
    });
    let begun = Instant::now();
    while begun.elapsed() < time {
        let Some((path, offset)) = next(&store.conn, unread)? else { return Ok(false) };
        let (agent, plain) = (Agent::of_source(&path), Path::new(&path));
        let file = steps::file(&path).filter(|_| matches!(agent, Agent::Claude | Agent::Codex | Agent::Copilot));
        let parent = match agent {
            Agent::Claude => parent_session(plain),
            Agent::Codex => file.as_deref().and_then(|file| rollout::helper(file).ok()?).map(|helper| helper.lead),
            _ => None,
        };
        let session = parent.clone().unwrap_or_else(|| session_id(agent, plain));
        let mut meter = Meter::new(&store.conn, agent, file.as_deref().unwrap_or(plain), &session, parent.is_some())?;
        let mut read = |file: &Path| -> io::Result<()> {
            let (mut text, mut line, mut used) = (open(file, 0)?.take(offset as u64), Vec::new(), Choice::default());
            while text.read_until(b'\n', &mut line)? > 0 {
                if ABOUT.is_match(&line)
                    && let Ok(row) = serde_json::from_slice::<Value>(&line)
                {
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
    rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .find(|row| !matches!(row, Ok((path, _)) if unread.contains(path)))
        .transpose()
}

pub(crate) fn waits(conn: &Connection) -> Result<bool> {
    conn.prepare_cached(&format!("SELECT EXISTS (SELECT 1 {WAITING})"))?.query_row([], |r| r.get(0))
}

pub(crate) const SUMS: &str = "sum(fresh), sum(cached), sum(written), sum(output), sum(reasoning)";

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

/// Notes how full the window of a session is, by its id without `session:`, as its agent says it at this moment.
pub fn fills(conn: &Connection, session: &str, used: i64, size: i64) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO context VALUES ('session:' || ?1, ?2, ?3, nullif(?4, 0))";
    conn.prepare_cached(sql)?.execute(params![session, live::now(), sane(used), sane(size)]).map(drop)
}

/// Most lines that a session tells a teammate: one for each model of a day, and of each hour in the last ones.
const TOLD: usize = 200;

/// For so many seconds teammates see the hours, which is a little more than the shortest time on the page Usage.
const HOURS: i64 = 26 * 3600;

/// What a session tells teammates about its tokens and their costs, as lines of numbers. See `hear`.
// shortcut: older days than fit are left out, about half a year of daily use, add them to the oldest line if somebody has such a session.
pub(crate) fn tell(conn: &Connection, session: &str) -> Result<Vec<String>> {
    let mut rows = conn.prepare_cached(&format!(
        "SELECT max(at), strftime(iif(at >= ?2, '%Y-%m-%d %H', '%Y-%m-%d'), at, 'unixepoch', 'localtime') AS time, model, {}
         FROM usage WHERE session = ?1 GROUP BY time, model, {APART}",
        *SPENT
    ))?;
    let mut rows = rows.query(params![session, live::now() - HOURS])?;
    let mut sums = HashMap::<(Option<String>, String), (i64, Spent)>::new();
    while let Some(r) = rows.next()? {
        let (at, model): (i64, String) = (r.get(0)?, r.get(2)?);
        let spent = Spent::of(r, 3, &model, false)?;
        let sum = sums.entry((r.get(1)?, model)).or_default();
        sum.0 = sum.0.max(at);
        sum.1 += spent;
    }
    let mut sums: Vec<_> = sums.into_iter().map(|((_, model), (at, spent))| (at, model, spent)).collect();
    sums.sort_by(|a, b| (b.0, &a.1).cmp(&(a.0, &b.1)));
    let line = |(at, model, Spent { tokens: t, cost: c }): (i64, String, Spent)| {
        let tokens = format!("usage {at} {} {} {} {} {} {model}", t.fresh, t.cached, t.written, t.output, t.reasoning);
        // An older AgentMind reads no further than the model.
        format!("{tokens} {} {} {} {} {} {}", c.fresh, c.cached, c.written, c.output, c.whole, c.unpriced)
    };
    let mut lines: Vec<String> = sums.into_iter().take(TOLD).map(line).collect();
    let window = "SELECT at, used, coalesce(size, 0) FROM context WHERE session = ?1 AND used > 0";
    let window = conn.prepare_cached(window)?.query_row([session], |r| {
        Ok(format!("window {} {} {}", r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
    });
    lines.extend(window.optional()?);
    Ok(lines)
}

/// Replaces what a teammate's session said before. What is no such line is left out. Returns by how many rows it grew.
pub(crate) fn hear<'a>(
    tx: &Transaction,
    session: &str,
    agent: Option<Agent>,
    lines: impl Iterator<Item = &'a str>,
) -> Result<i64> {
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
                let (Some(fresh), Some(cached), Some(written), Some(output), Some(reasoning)) =
                    (number(), number(), number(), number(), number())
                else {
                    continue;
                };
                let model = words.next().filter(|id| is_id(id)).map(clean).unwrap_or_default().to_string();
                let agent = agent.map_or("", Agent::name);
                let costs: Vec<i64> = words.map_while(|n| n.parse().ok()).map(sane).collect();
                // An older AgentMind tells no costs, and what cannot be known from sums is not made up here.
                let costs: [i64; 6] = costs.try_into().unwrap_or([0, 0, 0, 0, 0, fresh + cached + written + output]);
                let [cost_fresh, cost_cached, cost_written, cost_output, cost, unpriced] = costs;
                new += tx
                    .prepare_cached(
                        "INSERT OR REPLACE INTO usage(key, session, agent, at, model, fresh, cached, written, output, reasoning, cost_fresh, cost_cached, cost_written, cost_output, cost, unpriced)
                         VALUES (?1 || '/' || ?2 || '/' || ?4, ?1, ?3, ?2, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                    )?
                    .execute(params![session, at, agent, model, fresh, cached, written, output, reasoning, cost_fresh, cost_cached, cost_written, cost_output, cost, unpriced])? as i64;
            }
            Some("window") => {
                let (Some(used), size) = (number(), number()) else { continue };
                tx.prepare_cached("INSERT OR REPLACE INTO context VALUES (?1, ?2, ?3, nullif(?4, 0))")?
                    .execute(params![session, at, used, size])?;
            }
            _ => {}
        }
    }
    Ok(new - old)
}

#[cfg(test)]
mod tests;
