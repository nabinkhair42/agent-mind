//! The tokens of all sessions by hour or by day, for the page Usage. See `usage` for where the numbers come from.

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
    /// How many sessions each agent has on each computer.
    pub sessions: Vec<(i64, String, usize)>,
    /// False while old transcripts are still being counted.
    pub complete: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    /// Its number as in `Store::computers`, or `HERE`.
    pub computer: i64,
    /// `Agent::name`.
    pub agent: String,
    /// Empty for an unknown one.
    pub model: String,
    /// Its place in `times`.
    pub time: usize,
    pub spent: Spent,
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
            *models.entry((&part.agent, &part.model)).or_default() += part.spent;
        }
        for (_, agent, count) in self.sessions.iter().filter(|(on, agent, _)| shown(*on, agent)) {
            sums.sessions += count;
            agents.entry(agent).or_default().1 += count;
        }
        sums.agents = agents.into_iter().map(|(agent, (spent, count))| (agent.clone(), spent, count)).collect();
        sums.models =
            models.into_iter().map(|((agent, model), spent)| ((agent.clone(), model.clone()), spent)).collect();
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
    let mut rows = rows.query([format!("{begins:?}")])?;
    let (mut parts, mut seen) =
        (BTreeMap::<(i64, String, String, usize), Spent>::new(), HashSet::<(i64, String, String)>::new());
    while let Some(row) = rows.next()? {
        let (session, agent): (String, String) = (row.get(0)?, row.get(2)?);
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
        sessions: sessions.into_iter().map(|((computer, agent), count)| (computer, agent, count)).collect(),
        complete: !waits(conn)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use std::path::Path;

    fn store(rows: &[(&str, &str, i64, &str, i64)]) -> Store {
        let store = Store::open(Path::new(":memory:")).unwrap();
        for (n, (session, agent, at, model, tokens)) in rows.iter().enumerate() {
            store.conn.execute("INSERT INTO usage(key, session, agent, at, model, fresh, cached, written, output, reasoning) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, 0, 0, 0)", params![n as i64, session, agent, at, model, tokens]).unwrap();
        }
        store
    }

    #[test]
    fn a_page_can_show_one_agent_or_one_computer_and_empty_days_are_zeros() {
        let now = 1_767_335_700;
        let rows = [
            ("session:a", "claude", now, "m", 5),
            ("session:a", "claude", now - 2 * 86400, "m", 7),
            ("session:b", "codex", now, "n", 20),
            ("session:@1/c", "claude", now, "m", 100),
            ("session:@2/d", "claude", now, "m", 1000),
            ("session:a", "claude", now - 400 * 86400, "m", 1),
            ("session:a", "claude", 0, "m", 1),
        ];
        let used = at(&store(&rows).conn, Past::Days(7), now, |n| n == 2).unwrap();
        let days = |sums: &Sums| sums.times.iter().map(|time| time.tokens.total()).collect::<Vec<_>>();
        let all = used.sums(None, None);
        assert_eq!((all.total.tokens.total(), all.sessions, days(&all)), (132, 3, vec![0, 0, 0, 0, 7, 0, 125]));
        assert_eq!(
            all.agents
                .iter()
                .map(|(agent, tokens, sessions)| (agent.as_str(), tokens.tokens.total(), *sessions))
                .collect::<Vec<_>>(),
            [("claude", 112, 2), ("codex", 20, 1)]
        );
        assert_eq!(all.models[0].0, ("claude".into(), "m".into()));
        let here = used.sums(Some("claude"), Some(HERE));
        assert_eq!((here.total.tokens.total(), here.sessions, days(&here)), (12, 1, vec![0, 0, 0, 0, 7, 0, 5]));
        assert!(used.complete);
    }

    /// The local time belongs to the whole program, so each zone gets a run of its own.
    #[cfg(unix)]
    #[test]
    fn hours_and_days_follow_the_local_clock() {
        for zone in ["Europe/Berlin", "Asia/Kathmandu"] {
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "usage_by_time::tests::in_a_zone", "--ignored"])
                .env("TZ", zone)
                .output()
                .unwrap();
            assert!(run.status.success(), "{zone}: {}", String::from_utf8_lossy(&run.stdout));
        }
    }

    #[test]
    #[ignore = "`hours_and_days_follow_the_local_clock` runs it"]
    fn in_a_zone() {
        let conn = store(&[]).conn;
        if std::env::var("TZ").unwrap() == "Asia/Kathmandu" {
            // 12:20 there, which is 45 minutes past an hour in London.
            let (begins, names) = times(&conn, Past::Hours(3), 1_767_335_700).unwrap();
            assert_eq!(
                (begins[2], names),
                (
                    1_767_334_500,
                    ["2026-01-02 10:00", "2026-01-02 11:00", "2026-01-02 12:00"].map(String::from).to_vec()
                )
            );
            return;
        }
        // At 3 in the night to 25 October 2026 the clock is set back to 2. It is 04:30 now.
        let now = 1_792_899_000;
        let (begins, names) = times(&conn, Past::Hours(5), now).unwrap();
        assert_eq!(
            names.iter().map(|name| &name[11..]).collect::<Vec<_>>(),
            ["01:00", "02:00", "02:00", "03:00", "04:00"]
        );
        assert!(begins.windows(2).all(|two| two[1] - two[0] == 3600));
        let (begins, names) = times(&conn, Past::Days(3), now + 86400).unwrap();
        assert_eq!(names, ["2026-10-24", "2026-10-25", "2026-10-26"]);
        assert_eq!([begins[1] - begins[0], begins[2] - begins[1]], [86400, 25 * 3600]);
        // The last hour of the long day still belongs to it.
        let late = store(&[("session:a", "claude", begins[2] - 1, "m", 5)]);
        assert_eq!(at(&late.conn, Past::Days(3), now + 86400, |_| false).unwrap().parts[0].time, 1);
    }
}
