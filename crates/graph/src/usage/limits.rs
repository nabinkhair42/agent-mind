//! AgentMind reads no login for this: the agents say it by themselves, or their own program is asked.

use super::Res;
use crate::accounts::{self, Account};
use crate::ingest::Agent;
use crate::live;
use rusqlite::{Connection, Result, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS allowance(
  agent TEXT NOT NULL, minutes INTEGER NOT NULL, used REAL NOT NULL, until INTEGER, at INTEGER NOT NULL, PRIMARY KEY(agent, minutes)) WITHOUT ROWID;
";

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Limit {
    /// `Agent::name`, or the id of an account that the person added. Only those of an agent go to another computer.
    pub agent: String,
    /// 0 for a limit of money.
    pub minutes: i64,
    /// In percent. A limit of money can be passed.
    pub used: f64,
    /// When it begins anew, in seconds since 1970.
    pub until: Option<i64>,
    pub at: i64,
}

impl Limit {
    pub fn is_over(&self, now: i64) -> bool {
        self.ends().is_some_and(|until| until <= now)
    }

    /// At the latest, when nobody said it.
    fn ends(&self) -> Option<i64> {
        self.until.or((self.minutes > 0).then(|| self.at.saturating_add(self.minutes * 60)))
    }

    fn new(agent: Agent, minutes: i64, used: f64, until: Option<i64>, at: i64) -> Self {
        Self { agent: agent.name().into(), minutes, used, until, at }.checked()
    }

    /// For what a program or another computer told.
    pub fn checked(self) -> Self {
        Self {
            minutes: self.minutes.clamp(0, 527_040),
            used: self.used.clamp(0., 999.),
            until: self.until.filter(|until| (1..1 << 40).contains(until)),
            ..self
        }
    }
}

/// Unless what is known is newer. Those of an added account have its id.
pub(super) fn keep(tx: &Transaction, mut limits: Vec<Limit>, account: Option<Account>) -> Result<()> {
    if let Some(account) = account {
        limits.iter_mut().for_each(|limit| limit.agent.clone_from(&account.id));
    }
    let Some(first) = limits.first() else { return Ok(()) };
    let newer = "SELECT EXISTS (SELECT 1 FROM allowance WHERE agent = ?1 AND at > ?2)";
    if tx.prepare_cached(newer)?.query_row(params![first.agent, first.at], |r| r.get(0))? {
        return Ok(());
    }
    tx.prepare_cached("DELETE FROM allowance WHERE agent = ?1")?.execute([&first.agent])?;
    let mut put = tx.prepare_cached("INSERT OR REPLACE INTO allowance VALUES (?1, ?2, ?3, ?4, ?5)")?;
    limits.iter().try_for_each(|l| put.execute(params![l.agent, l.minutes, l.used, l.until, l.at]).map(drop))
}

pub fn forget_limits(conn: &Connection, account: &str) -> Result<()> {
    conn.execute("DELETE FROM allowance WHERE agent = ?1", [account]).map(drop)
}

/// The shortest window first and a limit of money last.
pub fn limits(conn: &Connection) -> Result<Vec<Limit>> {
    conn.prepare_cached("SELECT agent, minutes, used, until, at FROM allowance ORDER BY agent, minutes = 0, minutes")?
        .query_map([], |r| {
            Ok(Limit { agent: r.get(0)?, minutes: r.get(1)?, used: r.get(2)?, until: r.get(3)?, at: r.get(4)? })
        })?
        .collect()
}

/// Until when an account has nothing left, in seconds since 1970. `key` is as in `Limit::agent`. None also when nobody
/// told it, and when there is money to go on with.
pub fn used_up(conn: &Connection, key: &str) -> Result<Option<i64>> {
    let now = live::now();
    let runs: Vec<_> = limits(conn)?.into_iter().filter(|limit| limit.agent == key && !limit.is_over(now)).collect();
    if runs.iter().any(|limit| limit.minutes == 0 && limit.used < 100.) {
        return Ok(None);
    }
    Ok(runs.iter().filter(|limit| limit.minutes > 0 && limit.used >= 100.).filter_map(Limit::ends).max())
}

/// A window that still runs cannot end at another time, so `limits` are of another login. A session of Claude Code
/// keeps the one that it began with, also after somebody else signed in to its folder.
fn of_another_login(tx: &Transaction, limits: &[Limit], key: &str, now: i64) -> Result<bool> {
    // The same end is told a little differently at times.
    let sql = "SELECT EXISTS (SELECT 1 FROM allowance WHERE agent = ?1 AND minutes = ?2 AND until > ?3 AND abs(until - ?4) > 120)";
    let mut differs = tx.prepare_cached(sql)?;
    for limit in limits.iter().filter(|limit| limit.minutes > 0) {
        if let Some(until) = limit.until
            && differs.query_row(params![key, limit.minutes, now, until], |r| r.get(0))?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `told` has three words for each window: its name, the percent, and when it begins anew, or `-`.
pub fn claude(conn: &mut Connection, folder: Option<&Path>, told: &[String]) -> Res<()> {
    let account = folder.map_or(Ok(None), |folder| accounts::of_graph(conn, folder))?;
    let now = live::now();
    let mut limits = Vec::new();
    for [kind, used, until] in told.as_chunks::<3>().0 {
        let minutes = match kind.as_str() {
            "five_hour" => 300,
            "seven_day" => 10_080,
            "spend_limit" => 0,
            _ => continue,
        };
        let used = used.parse::<f64>().ok().filter(|used| used.is_finite()).ok_or("the percent must be a number")?;
        limits.push(Limit::new(Agent::Claude, minutes, used, live::seconds(until), now));
    }
    let several = accounts::several(conn, Agent::Claude);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // With one account nobody asks Claude Code itself, so there the last word counts.
    let key = account.as_ref().map_or(Agent::Claude.name(), |account| &account.id);
    if several && of_another_login(&tx, &limits, key, now)? {
        return Ok(());
    }
    keep(&tx, limits, account)?;
    Ok(tx.commit()?)
}

/// Without a subscription or a login the answer names no window, and nothing changes.
pub fn answered(conn: &mut Connection, agent: Agent, account: Option<Account>, answer: &Value) -> Result<()> {
    let now = live::now();
    let limit = |minutes: &Value, used: &Value, until| {
        let minutes = minutes.as_i64().filter(|minutes| *minutes > 0)?;
        Some(Limit::new(agent, minutes, used.as_f64()?, until, now))
    };
    let limits = if agent == Agent::Claude {
        let window = |(name, minutes): (&str, i64)| {
            let window = &answer["rate_limits"][name];
            limit(&minutes.into(), &window["utilization"], window["resets_at"].as_str().and_then(live::seconds))
        };
        [("five_hour", 300), ("seven_day", 10_080)].into_iter().filter_map(window).collect()
    } else {
        let window = |name| {
            let window = &answer["rateLimits"][name];
            limit(&window["windowDurationMins"], &window["usedPercent"], window["resetsAt"].as_i64())
        };
        ["primary", "secondary"].into_iter().filter_map(window).collect()
    };
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    keep(&tx, limits, account)?;
    tx.commit()
}

/// Some models have limits of their own beside those of the subscription.
pub(super) fn codex(told: &Value, at: i64) -> Vec<Limit> {
    if at == 0 || told["limit_id"].as_str().is_some_and(|id| id != "codex") {
        return Vec::new();
    }
    let window = |name| {
        let window = &told[name];
        Some(Limit::new(
            Agent::Codex,
            window["window_minutes"].as_i64().filter(|minutes| *minutes > 0)?,
            window["used_percent"].as_f64()?,
            window["resets_at"].as_i64(),
            at,
        ))
    };
    ["primary", "secondary"].into_iter().filter_map(window).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use serde_json::json;

    #[test]
    fn claude_code_tells_its_windows_and_the_last_word_counts() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let mut tell = |words: &str| {
            claude(&mut store.conn, None, &words.split(' ').map(String::from).collect::<Vec<_>>()).unwrap();
            limits(&store.conn).unwrap().into_iter().map(|l| (l.minutes, l.used, l.until)).collect::<Vec<_>>()
        };
        let both = [(300, 62.5, Some(1_767_355_200)), (10_080, 31., None)];
        assert_eq!(tell("seven_day 31 - five_hour 62.5 2026-01-02T12:00:00.000Z another 5 -"), both);
        assert_eq!(tell("another 5 -"), both, "a window that nobody here knows says nothing about the others");
        assert_eq!(tell("five_hour 1 -"), [(300, 1., None)], "the week is gone");
        assert!(claude(&mut store.conn, None, &["five_hour", "NaN", "-"].map(String::from)).is_err());
    }

    #[test]
    fn a_session_with_the_login_from_before_does_not_speak_for_the_new_one() {
        let dir = std::env::temp_dir().join(format!("agentmind-logins-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        let end = |hours: i64| {
            let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1 || ' hours')";
            store.conn.query_row(sql, [hours], |r| r.get::<_, String>(0)).unwrap()
        };
        let (new, old) = (end(50), end(90));
        let mut tell = |used: &str, until: &str| {
            claude(&mut store.conn, None, &["seven_day", used, until].map(String::from)).unwrap();
            limits(&store.conn).unwrap()[0].used
        };
        assert_eq!([tell("48", &old), tell("8", &new)], [48., 8.], "with one account the last word counts");
        accounts::add(&dir, Agent::Claude).unwrap();
        assert_eq!([tell("49", &old), tell("9", &new)], [8., 9.]);
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_program_that_is_asked_tells_the_same() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let mut answer = |agent, answer| {
            super::answered(&mut store.conn, agent, None, &answer).unwrap();
            let all = limits(&store.conn).unwrap().into_iter().filter(|l| l.agent == agent.name());
            all.map(|l| (l.minutes, l.used, l.until)).collect::<Vec<_>>()
        };
        let claude = json!({ "rate_limits": { "seven_day": { "utilization": 38, "resets_at": "2026-01-02T12:00:00+00:00" },
            "five_hour": { "utilization": 2, "resets_at": null }, "seven_day_opus": null } });
        let both = [(300, 2., None), (10_080, 38., Some(1_767_355_200))];
        assert_eq!(answer(Agent::Claude, claude), both);
        assert_eq!(answer(Agent::Claude, json!({ "rate_limits": null })), both, "nobody is signed in now");
        let codex = json!({ "rateLimits": { "primary": { "usedPercent": 7, "windowDurationMins": 300, "resetsAt": 1_767_355_200 }, "secondary": null } });
        assert_eq!(answer(Agent::Codex, codex), [(300, 7., Some(1_767_355_200))]);
    }

    #[test]
    fn an_account_is_used_up_until_its_last_full_window_ends() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let now = live::now();
        let mut until = |windows: &[(i64, f64, i64)]| {
            let limit = |&(minutes, used, ends): &(i64, f64, i64)| {
                Limit::new(Agent::Codex, minutes, used, Some(now + ends), now)
            };
            let tx = store.conn.transaction().unwrap();
            keep(&tx, windows.iter().map(limit).collect(), None).unwrap();
            tx.commit().unwrap();
            assert_eq!(used_up(&store.conn, "claude").unwrap(), None, "that is another account");
            used_up(&store.conn, "codex").unwrap().map(|until| until - now)
        };
        assert_eq!(until(&[(300, 99., 60), (10_080, 40., 900)]), None);
        assert_eq!(until(&[(300, 100., 60), (10_080, 40., 900)]), Some(60));
        assert_eq!(until(&[(300, 100., 60), (10_080, 100., 900)]), Some(900));
        assert_eq!(until(&[(300, 100., -60)]), None, "it began anew");
        assert_eq!(until(&[(300, 100., 60), (0, 20., 900)]), None, "money is left");
        assert_eq!(until(&[(300, 100., 60), (0, 100., 900)]), Some(60));
    }

    #[test]
    fn a_window_that_ended_is_not_known() {
        let limit = |minutes, until| Limit { minutes, until, at: 1000, ..Limit::default() };
        assert_eq!([4600, 4601].map(|now| limit(300, Some(4601)).is_over(now)), [false, true]);
        assert_eq!([1000 + 299 * 60, 1000 + 300 * 60].map(|now| limit(300, None).is_over(now)), [false, true]);
        assert!(!limit(0, None).is_over(1 << 40));
    }
}
