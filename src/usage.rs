//! How many tokens the agents used, as they write it down themselves: never estimated, and without prices.
//! `docs/agents.md` says where each agent keeps the numbers and what must not be counted twice.

use crate::ingest::{Agent, last_used, open, parent_session, session_id};
use crate::models::{Choice, is_id};
use crate::secrets::clean;
use crate::store::Store;
use crate::{live, steps, team};
use regex::bytes::Regex;
use rusqlite::{Connection, OptionalExtension, Result, Row, Transaction, TransactionBehavior, params};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, Read};
use std::ops::AddAssign;
use std::path::{Path, PathBuf};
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

enum Found {
    Answer { key: String, session: String, at: i64, model: String, tokens: Tokens },
    Window { at: i64, used: Option<i64>, size: Option<i64> },
}

/// Reads the numbers in the rows of one transcript.
pub(crate) struct Meter {
    agent: Agent,
    path: PathBuf,
    /// Without `session:`. For a sub-agent, the one that started it.
    session: String,
    helper: bool,
    /// The session has a record of each answer, so its running totals say nothing new.
    recorded: bool,
    /// Whose running totals a Codex transcript goes on with, and whether its version writes only those.
    begun: Option<(String, bool)>,
    /// Copilot's last record: its call, and what stood in the window after it.
    call: (String, i64),
    found: Vec<Found>,
}

impl Meter {
    pub fn new(conn: &Connection, agent: Agent, path: &Path, session: &str, helper: bool) -> Result<Self> {
        let recorded = "SELECT EXISTS (SELECT 1 FROM usage WHERE session = 'session:' || ?1 AND key GLOB 'record/*')";
        let recorded = conn.prepare_cached(recorded)?.query_row([session], |r| r.get(0))?;
        Ok(Self { agent, path: path.into(), session: session.into(), helper, recorded, begun: None, call: Default::default(), found: Vec::new() })
    }

    /// `used` is what the session used last, for rows that name no model.
    pub fn row(&mut self, row: &Value, used: &Choice) {
        let at = || row["timestamp"].as_str().and_then(live::seconds).unwrap_or_default();
        match (self.agent, row["type"].as_str()) {
            (Agent::Claude, Some("assistant")) => self.claude(row, at()),
            (Agent::Claude, Some("system")) if row["subtype"] == "compact_boundary" && !self.helper => {
                self.window(at(), row["compactMetadata"]["postTokens"].as_i64(), None)
            }
            (Agent::Codex, Some("token_usage_record")) => {
                let p = &row["payload"];
                self.recorded = true;
                let thread = p["thread_id"].as_str().unwrap_or(&self.session).to_string();
                if let Some(id) = p["response_id"].as_str() {
                    self.answer(format!("record/codex/{id}"), &thread, at(), p["model"].as_str(), codex(&p["usage"]));
                }
            }
            (Agent::Codex, Some("event_msg")) if row["payload"]["type"] == "token_count" => {
                let info = &row["payload"]["info"];
                let (last, total) = (&info["last_token_usage"], count(&info["total_token_usage"]["total_tokens"]));
                if last.is_null() {
                    return; // It only says how much of the subscription is left.
                }
                self.window(at(), Some(count(&last["total_tokens"])), info["model_context_window"].as_i64());
                if !self.recorded {
                    let (thread, alone) = self.begun.get_or_insert_with(|| begun(&self.path, &self.session)).clone();
                    if alone {
                        // The same total twice is the same answer, also in a fork, which begins with a copy.
                        // shortcut: a fork of a fork from before Codex 0.153 counts what the first one did twice, follow the chain if that matters.
                        self.answer(format!("total/codex/{thread}/{total}"), &self.session.clone(), at(), used.model.as_deref(), codex(last));
                    }
                }
            }
            (Agent::Copilot, Some("session.usage_record")) => {
                let (u, from) = (&row["data"]["usage"], &row["data"]["usage"]["accounting"]);
                self.recorded = true;
                let owner = from["sourceSessionId"].as_str().unwrap_or(&self.session).to_string();
                let key = match (from["sequence"].as_i64(), row["id"].as_str()) {
                    (Some(n), _) => format!("record/copilot/{owner}/{n}"),
                    (_, Some(id)) => format!("record/copilot/{id}"),
                    _ => return,
                };
                let tokens = copilot(u);
                self.call = (u["apiCallId"].as_str().unwrap_or_default().into(), tokens.total());
                self.answer(key, &owner, at(), u["model"].as_str(), tokens);
            }
            // The record of a sub-agent does not say that it is one, but its message does.
            (Agent::Copilot, Some("assistant.message")) if !row["agentId"].is_string() => {
                if !self.call.0.is_empty() && row["data"]["apiCallId"] == *self.call.0 {
                    self.window(at(), Some(self.call.1), None);
                }
            }
            (Agent::Copilot, Some("session.shutdown")) => {
                let d = &row["data"];
                self.window(at(), d["currentTokens"].as_i64(), None);
                // The totals of the whole session, so that the next ones take their place.
                for (model, about) in d["modelMetrics"].as_object().into_iter().flatten().filter(|_| !self.recorded).collect::<Vec<_>>() {
                    self.answer(format!("total/copilot/{}/{model}", self.session), &self.session.clone(), at(), Some(model), copilot(&about["usage"]));
                }
            }
            _ => {}
        }
    }

    /// An answer stands in several rows with one id, each with the numbers so far.
    fn claude(&mut self, row: &Value, at: i64) {
        let (message, u) = (&row["message"], &row["message"]["usage"]);
        let tokens = |u: &Value| Tokens {
            fresh: count(&u["input_tokens"]),
            cached: count(&u["cache_read_input_tokens"]),
            written: count(&u["cache_creation_input_tokens"]),
            output: count(&u["output_tokens"]),
            reasoning: count(&u["output_tokens_details"]["thinking_tokens"]),
        };
        // A fork begins with a copy of the other session.
        let owner = row["forkedFrom"]["sessionId"].as_str().unwrap_or(&self.session).to_string();
        let key = match (message["id"].as_str(), row["uuid"].as_str()) {
            (Some(id), _) if row["requestId"].is_string() => format!("claude/{id}"),
            // Other providers than Anthropic can give the same id again in another session.
            (Some(id), _) => format!("claude/{owner}/{id}"),
            (_, Some(id)) => format!("claude/{id}"),
            _ => return,
        };
        let all = tokens(u);
        if !self.helper && row["isSidechain"] != true && all.total() > 0 {
            self.window(at, Some(all.total()), None);
        }
        // An adviser is another model, which the numbers of the answer leave out.
        let advice = u["iterations"].as_array().into_iter().flatten().filter(|i| i["type"] == "advisor_message");
        for (i, advice) in advice.enumerate() {
            self.answer(format!("{key}/advice.{i}"), &owner, at, advice["model"].as_str(), tokens(advice));
        }
        self.answer(key, &owner, at, message["model"].as_str(), all);
    }

    /// One message of OpenCode, whose rows are in a database.
    pub fn opencode(&mut self, kind: &str, data: &Value, created: i64) {
        let (t, time) = (&data["tokens"], &data["time"]);
        // This provider runs Claude Code, whose own transcript says the same.
        let provider = data["model"]["providerID"].as_str().or(data["providerID"].as_str());
        let own = provider != Some("claude-agent");
        let ended = time["completed"].as_i64();
        if kind == "compaction" && !self.helper {
            self.window(created / 1000, None, None);
        }
        if !matches!(kind, "assistant" | "compaction") || !t.is_object() || (ended.is_none() && kind == "assistant") {
            return; // Until it ends the numbers are not final.
        }
        let reasoning = count(&t["reasoning"]);
        let tokens = Tokens {
            fresh: count(&t["input"]),
            cached: count(&t["cache"]["read"]),
            written: count(&t["cache"]["write"]),
            output: count(&t["output"]) + reasoning,
            reasoning,
        };
        if kind == "assistant" && !self.helper && tokens.total() > 0 {
            self.window(created / 1000, Some(tokens.total()), None);
        }
        if own {
            // A fork copies messages under new ids, but with their times.
            let key = format!("opencode/{}-{}", time["created"].as_i64().unwrap_or(created), ended.unwrap_or_default());
            let model = data["model"]["id"].as_str().or(data["modelID"].as_str());
            self.answer(key, &self.session.clone(), created / 1000, model, tokens);
        }
    }

    fn answer(&mut self, key: String, session: &str, at: i64, model: Option<&str>, tokens: Tokens) {
        if tokens.total() > 0 {
            let model = model.filter(|id| is_id(id)).map(clean).unwrap_or_default().to_string();
            self.found.push(Found::Answer { key, session: format!("session:{session}"), at, model, tokens });
        }
    }

    fn window(&mut self, at: i64, used: Option<i64>, size: Option<i64>) {
        if matches!(self.found.last(), Some(Found::Window { .. })) {
            self.found.pop(); // Only the last one counts.
        }
        self.found.push(Found::Window { at, used: used.map(sane), size: size.filter(|size| *size > 0).map(sane) });
    }

    pub fn save(self, tx: &Transaction) -> Result<()> {
        let now = live::now() + 3600; // For clocks that differ.
        let own = format!("session:{}", self.session);
        let mut changed = BTreeSet::new();
        let mut put = tx.prepare_cached(
            "INSERT INTO usage VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(key) DO UPDATE SET at = coalesce(min(nullif(at, 0), nullif(excluded.at, 0)), max(at, excluded.at)),
               model = iif(model = '', excluded.model, model), fresh = max(fresh, excluded.fresh), cached = max(cached, excluded.cached),
               written = max(written, excluded.written), output = max(output, excluded.output), reasoning = max(reasoning, excluded.reasoning)
             WHERE excluded.fresh > fresh OR excluded.cached > cached OR excluded.written > written OR excluded.output > output
               OR excluded.reasoning > reasoning OR excluded.at BETWEEN 1 AND at - 1",
        )?;
        let mut fill = tx.prepare_cached(
            "INSERT INTO context VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(session) DO UPDATE SET at = excluded.at, used = excluded.used, size = coalesce(excluded.size, size) WHERE excluded.at >= at
               AND (used IS NOT excluded.used OR at <> excluded.at)",
        )?;
        for found in self.found {
            match found {
                Found::Answer { key, session, at, model, tokens: t } => {
                    let at = if at > now { 0 } else { at };
                    if put.execute(params![key, session, self.agent.name(), at, model, t.fresh, t.cached, t.written, t.output, t.reasoning])? > 0 {
                        changed.insert(session);
                    }
                }
                Found::Window { at, .. } if at > now => {}
                Found::Window { at, used, size } => {
                    if fill.execute(params![own, at, used, size])? > 0 {
                        changed.insert(own.clone());
                    }
                }
            }
        }
        // Teammates ask for sessions that changed.
        let mut touch = tx.prepare_cached("UPDATE node SET at = at WHERE id = ?1")?;
        changed.iter().try_for_each(|session| touch.execute([session]).map(drop))
    }
}

/// A number that a person can have used. Above it, sums could overflow.
fn sane(n: i64) -> i64 {
    n.clamp(0, 1 << 40)
}

fn count(value: &Value) -> i64 {
    sane(value.as_i64().unwrap_or_default())
}

fn codex(u: &Value) -> Tokens {
    let [input, cached, written, output, reasoning] =
        ["input_tokens", "cached_input_tokens", "cache_write_input_tokens", "output_tokens", "reasoning_output_tokens"].map(|name| count(&u[name]));
    Tokens::split(input, cached, written, output, reasoning)
}

fn copilot(u: &Value) -> Tokens {
    let [input, cached, written, output, reasoning] =
        ["inputTokens", "cacheReadTokens", "cacheWriteTokens", "outputTokens", "reasoningTokens"].map(|name| count(&u[name]));
    Tokens::split(input, cached, written, output, reasoning)
}

/// The thread a Codex transcript began as a copy of, or itself, and whether it is from before Codex 0.153, which was the
/// first to write a record of each answer.
fn begun(path: &Path, session: &str) -> (String, bool) {
    let mut first = Vec::new();
    let _ = open(path, 0).and_then(|mut text| text.read_until(b'\n', &mut first));
    let row: Value = serde_json::from_slice(&first).unwrap_or_default();
    let p = &row["payload"];
    let from = p["forked_from_id"].as_str().or(p["source"]["subagent"]["thread_spawn"]["parent_thread_id"].as_str());
    let mut version = p["cli_version"].as_str().unwrap_or_default().split('.').map(|n| n.parse::<u32>().unwrap_or_default());
    let version = (version.next().unwrap_or_default(), version.next().unwrap_or_default());
    (from.unwrap_or(session).into(), version < (0, 153))
}

/// Whether old transcripts wait to be counted. OpenCode's sessions are read by `opencode` itself.
const WAITING: &str = "FROM source WHERE counted = 0 AND path NOT LIKE '%opencode.db#%'";

/// Counts transcripts that were read before AgentMind knew tokens, the latest first, for about `time`. Returns whether
/// some are left. The graph is only locked while the numbers of one are written.
// shortcut: one transcript is read in one go, about a second for each GB, stop within it if somebody has such.
pub fn fill(store: &mut Store, time: Duration) -> Res<bool> {
    static ABOUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#""usage"|"compact_boundary"|"turn_context"|"token_count"|"token_usage_record"|"session\.shutdown"|"assistant\.message""#).unwrap()
    });
    let begun = Instant::now();
    while begun.elapsed() < time {
        let next = format!("SELECT path, offset {WAITING} ORDER BY modified DESC LIMIT 1");
        let next = store.conn.query_row(&next, [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).optional()?;
        let Some((path, offset)) = next else { return Ok(false) };
        let (agent, plain) = (Agent::of_source(&path), Path::new(&path));
        let parent = parent_session(plain).filter(|_| agent == Agent::Claude);
        let session = parent.clone().unwrap_or_else(|| session_id(agent, plain));
        let file = steps::file(&path).filter(|_| matches!(agent, Agent::Claude | Agent::Codex | Agent::Copilot));
        let mut meter = Meter::new(&store.conn, agent, file.as_deref().unwrap_or(plain), &session, parent.is_some())?;
        let mut read = |file: &Path| -> Res<()> {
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
        }
        let tx = store.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // When more of it was read in the meantime, it is still waiting.
        if tx.execute("UPDATE source SET counted = 1 WHERE path = ?1 AND offset = ?2", params![path, offset])? > 0 {
            meter.save(&tx)?;
        }
        tx.commit()?;
    }
    Ok(waits(&store.conn)?)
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
mod tests {
    use super::*;
    use crate::ingest::Ingester;
    use serde_json::json;

    /// A folder of its own, the graph in it, and a reader.
    struct Made(PathBuf, Store, Ingester);

    impl Made {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("agentmind-usage-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let store = Store::open(&dir.join("t.db")).unwrap();
            Self(dir, store, Ingester::new())
        }

        fn read(&mut self, agent: Agent, name: &str, rows: &[Value]) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
            self.2.file(&mut self.1, agent, &path).unwrap();
        }

        fn of(&self, session: &str) -> Usage {
            of(&self.1.conn, &format!("session:{session}")).unwrap().unwrap_or_default()
        }
    }

    impl Drop for Made {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tokens([fresh, cached, written, output, reasoning]: [i64; 5]) -> Tokens {
        Tokens { fresh, cached, written, output, reasoning }
    }

    const AT: &str = "2026-01-02T12:00:00.000Z";

    fn said(id: &str, numbers: [i64; 4]) -> Value {
        let [fresh, cached, written, output] = numbers;
        let usage = json!({"input_tokens":fresh,"cache_read_input_tokens":cached,"cache_creation_input_tokens":written,"output_tokens":output});
        json!({"type":"assistant","timestamp":AT,"cwd":"/none/shop","requestId":"r","uuid":format!("{id}{output}"),
            "message":{"id":id,"model":"claude-opus-5-5","content":[{"type":"text","text":"Done"}],"usage":usage}})
    }

    #[test]
    fn an_answer_of_claude_code_counts_once_wherever_it_stands() {
        let mut made = Made::new("claude");
        let first = [said("m1", [10, 100, 20, 1]), said("m1", [10, 100, 20, 5]), said("m2", [2, 130, 5, 7])];
        made.read(Agent::Claude, "s1.jsonl", &first);
        let all = tokens([12, 230, 25, 12, 0]);
        assert_eq!((made.of("s1").total, made.of("s1").window), (all, Some(Window { used: 144, size: None })));

        // It goes on in another file, which begins with a copy, and then it is forked.
        let mut resumed = first.to_vec();
        resumed.push(said("m3", [1, 0, 0, 1]));
        made.read(Agent::Claude, "s2.jsonl", &resumed);
        let mut copy = said("m1", [10, 100, 20, 5]);
        copy["forkedFrom"] = json!({"sessionId":"s1"});
        made.read(Agent::Claude, "s0.jsonl", &[copy, said("m4", [3, 0, 0, 1])]);
        assert_eq!([made.of("s1").total, made.of("s2").total, made.of("s0").total], [all, tokens([1, 0, 0, 1, 0]), tokens([3, 0, 0, 1, 0])]);

        // A sub-agent counts for its session, but has a window of its own. What Claude Code says itself used nothing.
        made.read(Agent::Claude, "s1/subagents/agent-a.jsonl", &[said("m5", [1000, 0, 0, 1])]);
        let own = json!({"type":"assistant","timestamp":AT,"message":{"id":"x","model":"<synthetic>","content":[],"usage":{"input_tokens":0,"output_tokens":0}}});
        let mut advised = said("m6", [1, 0, 0, 1]);
        advised["message"]["usage"]["iterations"] = json!([{"type":"message","input_tokens":1},{"type":"advisor_message","model":"claude-fable-5","input_tokens":50,"output_tokens":5}]);
        let boundary = json!({"type":"system","subtype":"compact_boundary","timestamp":AT,"compactMetadata":{"trigger":"auto","preTokens":144}});
        made.read(Agent::Claude, "s1.jsonl", &[&first[..], &[own, advised]].concat());
        let usage = made.of("s1");
        assert_eq!(usage.total, tokens([1063, 230, 25, 19, 0]));
        assert_eq!(usage.models[1], ("claude-fable-5".into(), tokens([50, 0, 0, 5, 0])));
        assert_eq!(usage.window.unwrap().used, 2);
        made.read(Agent::Claude, "s1.jsonl", &[&first[..], &[boundary]].concat());
        assert_eq!((made.of("s1").total, made.of("s1").window), (usage.total, None), "nobody knows how full it is until the next answer");
    }

    fn counted(total: i64, last: [i64; 4]) -> Value {
        let [input, cached, output, reasoning] = last;
        let last = json!({"input_tokens":input,"cached_input_tokens":cached,"output_tokens":output,"reasoning_output_tokens":reasoning,"total_tokens":input + output});
        let info = json!({"total_token_usage":{"total_tokens":total},"last_token_usage":last,"model_context_window":200_000});
        json!({"type":"event_msg","timestamp":AT,"payload":{"type":"token_count","info":info}})
    }

    fn began(version: &str, from: Option<&str>) -> [Value; 2] {
        [
            json!({"type":"session_meta","timestamp":AT,"payload":{"cwd":"/none/shop","cli_version":version,"forked_from_id":from}}),
            json!({"type":"turn_context","timestamp":AT,"payload":{"cwd":"/none/shop","model":"gpt-6-sol"}}),
        ]
    }

    #[test]
    fn the_running_totals_of_codex_are_not_added_up() {
        let [one, two, three] = ["1", "2", "3"].map(|n| n.repeat(8) + "-1111-7111-1111-111111111111");
        let file = |id: &str| format!("rollout-2026-01-02T12-00-00-{id}.jsonl");
        let mut made = Made::new("codex");
        let limits = json!({"type":"event_msg","timestamp":AT,"payload":{"type":"token_count","info":null,"rate_limits":{}}});
        // The same totals come again when only the limits of the subscription changed.
        let rows = [counted(110, [100, 60, 10, 4]), counted(110, [100, 60, 10, 4]), limits, counted(330, [200, 150, 20, 0])];
        made.read(Agent::Codex, &file(&one), &[&began("0.150.0", None)[..], &rows].concat());
        let all = tokens([90, 210, 0, 30, 4]);
        let usage = made.of(&one);
        assert_eq!((usage.total, usage.window), (all, Some(Window { used: 220, size: Some(200_000) })));
        assert_eq!(usage.models, [("gpt-6-sol".into(), all)]);
        made.read(Agent::Codex, &file(&two), &[&began("0.150.0", Some(&one))[..], &rows, &[counted(332, [1, 0, 1, 0])]].concat());
        assert_eq!([made.of(&one).total, made.of(&two).total], [all, tokens([1, 0, 0, 1, 0])]);

        // Since 0.153 each answer has a record, and a fork begins with the totals of the other session, but without its records.
        let usage = json!({"input_tokens":50,"cached_input_tokens":20,"cache_write_input_tokens":10,"output_tokens":5,"reasoning_output_tokens":2});
        let record = json!({"type":"token_usage_record","timestamp":AT,"payload":{"thread_id":three,"response_id":"resp_1","model":"gpt-6-luna","usage":usage}});
        made.read(Agent::Codex, &file(&three), &[&began("0.153.0", Some(&one))[..], &rows, &[record, counted(385, [50, 20, 5, 2])]].concat());
        assert_eq!(made.of(&three).models, [("gpt-6-luna".into(), tokens([20, 20, 10, 5, 2]))]);
    }

    #[test]
    fn copilot_tells_each_answer_or_only_the_sum() {
        let mut made = Made::new("copilot");
        let row = |kind: &str, data: Value| json!({"type":kind,"timestamp":AT,"id":kind,"data":data});
        let usage = json!({"inputTokens":100,"cacheReadTokens":70,"cacheWriteTokens":10,"outputTokens":9,"reasoningTokens":3});
        let sum = |n: i64| row("session.shutdown", json!({"currentTokens":n,"modelMetrics":{"gpt-6-sol":{"usage":{"inputTokens":n,"outputTokens":1}}}}));
        made.read(Agent::Copilot, "old/events.jsonl", &[sum(40), sum(90)]);
        assert_eq!((made.of("old").total, made.of("old").window.unwrap().used), (tokens([90, 0, 0, 1, 0]), 90));
        let mut record = json!({"usage":usage});
        for (name, value) in [("model", json!("gpt-6-sol")), ("apiCallId", json!("c1")), ("accounting", json!({"sourceSessionId":"new","sequence":1}))] {
            record["usage"][name] = value;
        }
        let record = row("session.usage_record", record);
        made.read(Agent::Copilot, "new/events.jsonl", &[record.clone(), record, row("assistant.message", json!({"apiCallId":"c1","content":"Done"})), sum(100)]);
        assert_eq!((made.of("new").total, made.of("new").window.unwrap().used), (tokens([20, 70, 10, 9, 3]), 100));
    }

    #[test]
    fn a_message_of_opencode_counts_when_it_ended() {
        let made = Made::new("opencode");
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let mut data = json!({"model":{"id":"kimi-k2.5","providerID":"x"},"time":{"created":1_798_000_000_000i64},
            "tokens":{"input":5,"output":2,"reasoning":3,"cache":{"read":7,"write":1}}});
        for (session, ended) in [("a", None), ("a", Some(1_798_000_009_000i64)), ("fork", Some(1_798_000_009_000))] {
            data["time"]["completed"] = json!(ended);
            let mut meter = Meter::new(&store.conn, Agent::OpenCode, &made.0, session, false).unwrap();
            meter.opencode("assistant", &data, 1_798_000_000_000);
            let tx = store.conn.transaction().unwrap();
            meter.save(&tx).unwrap();
            tx.commit().unwrap();
        }
        let usage = |session| of(&store.conn, session).unwrap().unwrap();
        assert_eq!((usage("session:a").total, usage("session:fork").total), (tokens([5, 7, 1, 5, 3]), Tokens::default()));
        assert_eq!(usage("session:fork").window.unwrap().used, 18);
    }

    #[test]
    fn a_graph_from_before_tokens_is_counted_once() {
        let mut made = Made::new("old");
        let mut rows = vec![said("m1", [10, 0, 0, 1])];
        made.read(Agent::Claude, "s1.jsonl", &rows);
        made.read(Agent::Claude, "s1/subagents/agent-a.jsonl", &[said("m2", [5, 0, 0, 1])]);
        let want = made.of("s1");
        made.1.conn.execute_batch("DELETE FROM usage; DELETE FROM context; UPDATE source SET counted = 0").unwrap();
        assert!(!totals(&made.1.conn, 1, |_| false).unwrap().complete);
        rows.push(said("m3", [1, 0, 0, 1]));
        made.read(Agent::Claude, "s1.jsonl", &rows);
        assert_eq!(made.of("s1"), Usage::default(), "it waits for the whole transcript");
        assert!(!fill(&mut made.1, Duration::from_secs(60)).unwrap());
        assert_eq!(made.of("s1").total.fresh, want.total.fresh + 1);
        assert!(totals(&made.1.conn, 1, |_| false).unwrap().complete);
        rows.push(said("m4", [1, 0, 0, 1]));
        made.read(Agent::Claude, "s1.jsonl", &rows);
        assert_eq!(made.of("s1").total.fresh, want.total.fresh + 2);
    }

    #[test]
    fn totals_go_by_day_agent_model_and_project_and_to_teammates() {
        let mut made = Made::new("totals");
        let today: String = made.1.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')", [], |r| r.get(0)).unwrap();
        let mut new = said("m1", [10, 0, 0, 1]);
        new["timestamp"] = json!(today);
        let mut future = said("m3", [500, 0, 0, 1]);
        future["timestamp"] = json!("2999-01-01T00:00:00Z");
        made.read(Agent::Claude, "s1.jsonl", &[said("m2", [100, 0, 0, 1]), new, future]);
        let sums = totals(&made.1.conn, 1, |_| false).unwrap();
        assert_eq!((sums.total, sums.days.len()), (tokens([10, 0, 0, 1, 0]), 1));
        assert_eq!((sums.agents[0].0.as_str(), sums.models[0].0.as_str()), ("claude", "claude-opus-5-5"));
        assert!(sums.projects[0].0.contains("shop"));

        let mut theirs = Store::open(Path::new(":memory:")).unwrap();
        theirs.update_team(&["a".into()], &[]).unwrap();
        for _ in 0..2 {
            let batch = made.1.changes(0).unwrap();
            theirs.apply("a", &batch).unwrap();
        }
        assert_eq!(of(&theirs.conn, "session:@1/s1").unwrap().unwrap(), made.of("s1"));
        let body: String = theirs.conn.query_row("SELECT body FROM node WHERE id = 'session:@1/s1'", [], |r| r.get(0)).unwrap();
        assert_eq!(body, "claude-opus-5-5\n\nclaude", "the numbers are no text to search");
        assert_eq!(totals(&theirs.conn, 1, |_| false).unwrap().agents, sums.agents);
        assert_eq!(totals(&theirs.conn, 1, |n| n == 1).unwrap().total, Tokens::default());

        // A teammate can write anything.
        let mut batch = made.1.changes(0).unwrap();
        let row = batch.rows.iter_mut().find(|(id, ..)| id == "session:s1").unwrap();
        row.1.as_mut().unwrap()[1] = "m\n\nclaude\nusage x 1 1 1 1 1 m\nusage 5 -7 9999999999999999 1 1 1 <b>\nusage 5 1\nwindow 5\nhello".into();
        theirs.apply("a", &batch).unwrap();
        assert_eq!(of(&theirs.conn, "session:@1/s1").unwrap().unwrap().models, [(String::new(), tokens([0, 1 << 40, 1, 1, 1]))]);
        batch.rows.iter_mut().for_each(|row| (row.1, row.2) = (None, Vec::new()));
        theirs.apply("a", &batch).unwrap();
        assert_eq!(of(&theirs.conn, "session:@1/s1").unwrap(), None);
    }
}
