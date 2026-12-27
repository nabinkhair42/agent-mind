//! The tokens of all sessions by hour or by day, for the page Usage. See `usage` for where the numbers come from.

use crate::accounts;
use crate::live;
use crate::usage::{APART, SPENT, Spent, waits};
use rusqlite::{Connection, Result, params};
use std::collections::{BTreeMap, HashSet};

/// This hour, or today, and the ones before it, in the local time of this computer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Past {
    Hours(u32),
    Days(u32),
}

/// What was used in each hour or day, so that a page can show a part of it without reading again.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Used {
    /// When each of them began, the oldest first and none left out: `2026-01-02 14:00`, or `2026-01-02` for a day.
    pub times: Vec<String>,
    pub parts: Vec<Part>,
    pub sessions: Vec<Sessions>,
    /// False while old transcripts are still being counted.
    pub complete: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    /// Its number as in `Store::computers`, or `HERE`.
    pub computer: i64,
    /// `Agent::name`, and behind a `/` the name of the account when the agent has several on this computer.
    pub agent: String,
    /// Empty for an unknown one.
    pub model: String,
    /// Its place in `times`.
    pub time: usize,
    pub spent: Spent,
}

/// How many sessions an agent has on a computer.
#[derive(Clone, PartialEq, Debug)]
pub struct Sessions {
    /// As in `Part`.
    pub computer: i64,
    pub agent: String,
    pub count: usize,
}

/// The number of this computer, which has none in the team.
pub const HERE: i64 = 0;

/// The sums of some of the parts. Those of agents and models begin with the most tokens.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Sums {
    pub total: Spent,
    pub sessions: usize,
    pub agents: Vec<(String, Spent, usize)>,
    /// The agent and the model.
    pub models: Vec<((String, String), Spent)>,
    /// One for each of `Used::times`.
    pub times: Vec<Spent>,
}

impl Used {
    /// Of one agent and one computer, or of all.
    pub fn sums(&self, agent: Option<&str>, computer: Option<i64>) -> Sums {
        let shown =
            |on: i64, by: &str| computer.is_none_or(|computer| computer == on) && agent.is_none_or(|agent| agent == by);
        let mut sums = Sums { times: vec![Spent::default(); self.times.len()], ..Sums::default() };
        let (mut agents, mut models) = (BTreeMap::<_, (Spent, usize)>::new(), BTreeMap::<_, Spent>::new());
        for part in self.parts.iter().filter(|part| shown(part.computer, &part.agent)) {
            sums.total += part.spent;
            sums.times[part.time] += part.spent;
            agents.entry(&part.agent).or_default().0 += part.spent;
            // An account has the same models.
            let agent = part.agent.split('/').next().unwrap_or_default();
            *models.entry((agent, &part.model)).or_default() += part.spent;
        }
        for of in self.sessions.iter().filter(|of| shown(of.computer, &of.agent)) {
            sums.sessions += of.count;
            agents.entry(&of.agent).or_default().1 += of.count;
        }
        sums.agents = agents.into_iter().map(|(agent, (spent, count))| (agent.clone(), spent, count)).collect();
        sums.models =
            models.into_iter().map(|((agent, model), spent)| ((agent.to_string(), model.clone()), spent)).collect();
        sums.agents.sort_by_key(|(_, spent, _)| -spent.tokens.total());
        sums.models.sort_by_key(|(_, spent)| -spent.tokens.total());
        sums
    }
}

/// When each hour or day began, in seconds since 1970, and its name. When the clock is set back an hour comes twice, and
/// a day can have 23 or 25 of them.
fn times(conn: &Connection, past: Past, now: i64) -> Result<(Vec<i64>, Vec<String>)> {
    let (count, each) = match past {
        // Not every zone is whole hours from the others, so the minutes are those of the local clock.
        Past::Hours(count) => (count, "at - strftime('%M', at, 'unixepoch', 'localtime') * 60 - strftime('%S', at, 'unixepoch', 'localtime') AS begins, '%Y-%m-%d %H:%M'
            FROM (SELECT ?1 - n * 3600 AS at FROM ago)"),
        Past::Days(count) => (count, "unixepoch(?1, 'unixepoch', 'localtime', 'start of day', -n || ' days', 'utc') AS begins, '%Y-%m-%d' FROM ago"),
    };
    let sql = format!(
        "WITH RECURSIVE ago(n) AS (SELECT ?2 - 1 UNION ALL SELECT n - 1 FROM ago WHERE n > 0), time(begins, form) AS (SELECT {each})
         SELECT begins, strftime(form, begins, 'unixepoch', 'localtime') FROM time GROUP BY begins ORDER BY begins"
    );
    let rows = conn
        .prepare_cached(&sql)?
        .query_map(params![now, count.max(1)], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<(i64, String)>>>()?;
    Ok(rows.into_iter().unzip())
}

/// Without the computers in `apart`.
pub fn used(conn: &Connection, past: Past, apart: impl Fn(i64) -> bool) -> Result<Used> {
    at(conn, past, live::now(), apart)
}

fn at(conn: &Connection, past: Past, now: i64, apart: impl Fn(i64) -> bool) -> Result<Used> {
    let (begins, times) = times(conn, past, now)?;
    // One range of the index for each hour or day, because the local time of every single answer would take much longer.
    let mut rows = conn.prepare_cached(&format!(
        "WITH time AS MATERIALIZED (SELECT key AS n, value AS begins, lead(value, 1, 1 << 62) OVER (ORDER BY key) AS ends FROM json_each(?1))
         SELECT session, n, agent, model, {} FROM time CROSS JOIN usage ON at >= begins AND at < ends GROUP BY session, n, agent, model, {APART}",
        *SPENT
    ))?;
    let (logins, mut rows) = (accounts::by_session(conn)?, rows.query([format!("{begins:?}")])?);
    let (mut parts, mut seen) =
        (BTreeMap::<(i64, String, String, usize), Spent>::new(), HashSet::<(i64, String, String)>::new());
    while let Some(row) = rows.next()? {
        let (session, mut agent): (String, String) = (row.get(0)?, row.get(2)?);
        if let Some(login) = logins.get(&session) {
            agent = format!("{agent}/{}", login.name);
        }
        let computer = crate::team::from_computer(&session).unwrap_or(HERE);
        if computer != HERE && apart(computer) {
            continue;
        }
        let model: String = row.get(3)?;
        let spent = Spent::of(row, 4, &model, computer != HERE)?;
        *parts.entry((computer, agent.clone(), model, row.get::<_, i64>(1)? as usize)).or_default() += spent;
        seen.insert((computer, agent, session));
    }
    let mut sessions = BTreeMap::<_, usize>::new();
    seen.into_iter().for_each(|(computer, agent, _)| *sessions.entry((computer, agent)).or_default() += 1);
    Ok(Used {
        times,
        parts: parts
            .into_iter()
            .map(|((computer, agent, model, time), spent)| Part { computer, agent, model, time, spent })
            .collect(),
        sessions: sessions.into_iter().map(|((computer, agent), count)| Sessions { computer, agent, count }).collect(),
        complete: !waits(conn)?,
    })
}

#[cfg(test)]
mod tests;
