use crate::accounts;
use crate::live;
use crate::usage::{APART, SPENT, Spent, waits};
use rusqlite::{Connection, Result, params};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Whether `name`, as in `Part::agent`, is the agent or account `chosen`: an agent has all of its accounts.
pub fn belongs(name: &str, chosen: &str) -> bool {
    name == chosen || name.strip_prefix(chosen).is_some_and(|rest| rest.starts_with('/')) && !chosen.contains('/')
}

/// In the local time of this computer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Past {
    Hours(u32),
    Days(u32),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Used {
    /// The oldest first and none left out: `2026-01-02 14:00`, or `2026-01-02` for a day.
    pub times: Vec<String>,
    pub parts: Vec<Part>,
    pub sessions: Vec<Sessions>,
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
    pub time: usize,
    pub spent: Spent,
}

/// One for each agent or account that a session worked with.
#[derive(Clone, PartialEq, Debug)]
pub struct Sessions {
    pub computer: i64,
    pub agent: String,
    /// The same number is the same session.
    pub session: usize,
}

/// This computer, which has no number in the team.
pub const HERE: i64 = 0;

/// Agents and models begin with the most tokens.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Sums {
    pub total: Spent,
    pub sessions: usize,
    pub agents: Vec<(String, Spent, usize)>,
    pub models: Vec<((String, String), Spent)>,
    pub times: Vec<Spent>,
}

impl Used {
    pub fn sums(&self, agent: Option<&str>, computer: Option<i64>) -> Sums {
        let shown = |on: i64, by: &str| {
            computer.is_none_or(|computer| computer == on) && agent.is_none_or(|agent| belongs(by, agent))
        };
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
        let mut counted = HashSet::new();
        for of in self.sessions.iter().filter(|of| shown(of.computer, &of.agent)) {
            // One that went on with another account counts for each, and once in all.
            sums.sessions += usize::from(counted.insert(of.session));
            agents.entry(&of.agent).or_default().1 += 1;
        }
        sums.agents = agents.into_iter().map(|(agent, (spent, count))| (agent.clone(), spent, count)).collect();
        sums.models =
            models.into_iter().map(|((agent, model), spent)| ((agent.to_string(), model.clone()), spent)).collect();
        sums.agents.sort_by_key(|(_, spent, _)| -spent.tokens.total());
        sums.models.sort_by_key(|(_, spent)| -spent.tokens.total());
        sums
    }
}

/// In seconds since 1970, with the names. When the clock is set back an hour comes twice, and a day can have 23 or 25.
/// Hours begin exactly so many hours ago, so the first one is only the part of it since then.
fn times(conn: &Connection, past: Past, now: i64) -> Result<(Vec<i64>, Vec<String>)> {
    let (count, each) = match past {
        // Not every zone is whole hours from the others, so the minutes are those of the local clock.
        Past::Hours(count) => (count + 1, "at - strftime('%M', at, 'unixepoch', 'localtime') * 60 - strftime('%S', at, 'unixepoch', 'localtime') AS begins, '%Y-%m-%d %H:%M'
            FROM (SELECT ?1 - n * 3600 AS at FROM ago)"),
        Past::Days(count) => (count, "unixepoch(?1, 'unixepoch', 'localtime', 'start of day', -n || ' days', 'utc') AS begins, '%Y-%m-%d' FROM ago"),
    };
    let sql = format!(
        "WITH RECURSIVE ago(n) AS (SELECT ?2 - 1 UNION ALL SELECT n - 1 FROM ago WHERE n > 0), time(begins, form) AS (SELECT {each})
         SELECT begins, strftime(form, begins, 'unixepoch', 'localtime') FROM time GROUP BY begins ORDER BY begins"
    );
    let mut rows = conn
        .prepare_cached(&sql)?
        .query_map(params![now, count.max(1)], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<(i64, String)>>>()?;
    if let (Past::Hours(hours), Some(first)) = (past, rows.first_mut()) {
        first.0 = first.0.max(now - i64::from(hours) * 3600);
    }
    Ok(rows.into_iter().unzip())
}

pub fn used(conn: &Connection, past: Past, apart: impl Fn(i64) -> bool) -> Result<Used> {
    at(conn, past, live::now(), apart)
}

fn at(conn: &Connection, past: Past, now: i64, apart: impl Fn(i64) -> bool) -> Result<Used> {
    let (begins, times) = times(conn, past, now)?;
    // One range of the index for each hour or day, because the local time of every single answer takes much longer.
    let logins = accounts::by_time(conn)?;
    let went_on = logins.iter().flat_map(|(session, all)| all.iter().skip(1).map(move |(since, _)| (session, since)));
    let went_on = serde_json::json!(went_on.collect::<Vec<_>>()).to_string();
    let mut rows = conn.prepare_cached(&format!(
        "WITH time AS MATERIALIZED (SELECT key AS n, value AS begins, lead(value, 1, 1 << 62) OVER (ORDER BY key) AS ends FROM json_each(?1)),
           went_on AS MATERIALIZED (SELECT value ->> 0 AS id, value ->> 1 AS since FROM json_each(?2))
         SELECT session, n, agent, model, (SELECT count(*) FROM went_on WHERE id = session AND since <= at) AS account, {}
         FROM time CROSS JOIN usage ON at >= begins AND at < ends GROUP BY session, n, agent, model, account, {APART}",
        *SPENT
    ))?;
    let mut rows = rows.query([format!("{begins:?}"), went_on])?;
    let (mut parts, mut seen) =
        (BTreeMap::<(i64, String, String, usize), Spent>::new(), HashSet::<(i64, String, String)>::new());
    while let Some(row) = rows.next()? {
        let (session, mut agent, account): (String, String, u32) = (row.get(0)?, row.get(2)?, row.get(4)?);
        if let Some((_, Some(login))) = logins.get(&session).and_then(|all| all.get(account as usize)) {
            agent = format!("{agent}/{}", login.name);
        }
        let computer = crate::team::from_computer(&session).unwrap_or(HERE);
        if computer != HERE && apart(computer) {
            continue;
        }
        let model: String = row.get(3)?;
        let spent = Spent::of(row, 5, &model, computer != HERE)?;
        *parts.entry((computer, agent.clone(), model, row.get::<_, i64>(1)? as usize)).or_default() += spent;
        seen.insert((computer, agent, session));
    }
    let mut numbers = HashMap::new();
    let mut sessions: Vec<_> = seen.into_iter().collect();
    sessions.sort();
    let sessions = sessions.into_iter().map(|(computer, agent, id)| {
        let count = numbers.len();
        Sessions { computer, agent, session: *numbers.entry(id).or_insert(count) }
    });
    Ok(Used {
        times,
        parts: parts
            .into_iter()
            .map(|((computer, agent, model, time), spent)| Part { computer, agent, model, time, spent })
            .collect(),
        sessions: sessions.collect(),
        complete: !waits(conn)?,
    })
}

#[cfg(test)]
mod tests;
