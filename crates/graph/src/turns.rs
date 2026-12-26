//! When the last turn of a session on this computer began and ended, and why the follow-ups behind it wait although the
//! session is free. The reader writes this from the transcripts. It is private to this computer, like `source`.

use rusqlite::{Connection, OptionalExtension, Result, Row, params};
use serde_json::Value;
use std::collections::HashMap;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS turn(
  session TEXT PRIMARY KEY, -- the agent's own id, without `session:`
  started TEXT NOT NULL DEFAULT '', -- as the agent wrote it; only Codex has these two
  ended TEXT NOT NULL DEFAULT '',
  paused TEXT, -- since when its follow-ups wait, NULL when they do not
  why TEXT, -- stopped, error or credit
  until INTEGER, -- when there is credit again, in seconds since 1970, if the agent said it
  full INTEGER, -- when a used-up limit of Codex ends: it says that before it refuses
  rights TEXT, -- read, write or full: what the session goes on with, empty when its agent does not say, NULL when nobody looked
  go_on INTEGER) WITHOUT ROWID; -- when the person let them go on, in seconds since 1970
";

/// Why the follow-ups of a session wait.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Why {
    /// The person stopped the agent.
    Stopped,
    Error,
    Credit,
}

impl Why {
    pub fn name(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Error => "error",
            Self::Credit => "credit",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        [Self::Stopped, Self::Error, Self::Credit].into_iter().find(|why| why.name() == name)
    }
}

/// What a session may do without asking, and goes on with when a follow-up starts it again.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Rights {
    /// It only reads files.
    Read,
    /// It may change files in its folder.
    Write,
    /// It may do everything that the person can do on this computer.
    Full,
}

impl Rights {
    const ALL: [(Self, &str); 3] = [(Self::Read, "read"), (Self::Write, "write"), (Self::Full, "full")];

    fn name(self) -> &'static str {
        Self::ALL.iter().find(|(rights, _)| *rights == self).map_or("", |(_, name)| name)
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, known)| *known == name).map(|(rights, _)| *rights)
    }

    /// From a permission mode of Claude Code, only where it plainly is one of the three: the others ask or judge each
    /// time. `bypassPermissions` is none of them either: that takes the person's own yes.
    pub(crate) fn of_claude(mode: &str) -> Option<Self> {
        match mode {
            "plan" => Some(Self::Read),
            "acceptEdits" => Some(Self::Write),
            _ => None,
        }
    }

    /// From a `turn_context` row of Codex, which can say it in an older and a newer form. The wider one counts, so that
    /// nobody is told less than what can happen.
    pub(crate) fn of_codex(turn: &Value) -> Option<Self> {
        let old = match turn["sandbox_policy"]["type"].as_str() {
            Some("read-only") => Some(Self::Read),
            Some("workspace-write") => Some(Self::Write),
            Some("danger-full-access") => Some(Self::Full),
            _ => None,
        };
        let (profile, files) = (&turn["permission_profile"], &turn["permission_profile"]["file_system"]);
        let writes = || files["entries"].as_array().into_iter().flatten().filter(|entry| entry["access"] == "write");
        let new = match (profile["type"].as_str(), files["type"].as_str()) {
            (Some("disabled"), _) | (Some("managed"), Some("unrestricted")) => Some(Self::Full),
            (Some("managed"), Some("restricted")) if writes().any(|entry| entry["path"]["value"]["kind"] == "root") => {
                Some(Self::Full)
            }
            (Some("managed"), Some("restricted")) => {
                Some(if writes().next().is_some() { Self::Write } else { Self::Read })
            }
            _ => None,
        };
        old.max(new)
    }
}

/// The record of one session while its transcript is read. Times are as the agent wrote them, in UTC.
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct Turn {
    pub started: String,
    pub ended: String,
    paused: Option<String>,
    why: Option<Why>,
    until: Option<i64>,
    pub full: Option<i64>,
    /// The outer one is None when nobody looked, as in a graph from before this was kept.
    pub rights: Option<Option<Rights>>,
}

impl Turn {
    pub fn load(conn: &Connection, session: &str) -> Result<Self> {
        let row = |r: &Row| {
            let why: Option<String> = r.get(3)?;
            let rights: Option<String> = r.get(6)?;
            Ok(Self {
                started: r.get(0)?,
                ended: r.get(1)?,
                paused: r.get(2)?,
                why: why.as_deref().and_then(Why::named),
                until: r.get(4)?,
                full: r.get(5)?,
                rights: rights.as_deref().map(Rights::named),
            })
        };
        let known = conn
            .prepare_cached("SELECT started, ended, paused, why, until, full, rights FROM turn WHERE session = ?1")?
            .query_row([session], row)
            .optional()?;
        Ok(known.unwrap_or_default())
    }

    pub fn save(&self, conn: &Connection, session: &str) -> Result<()> {
        conn.prepare_cached(
            "INSERT INTO turn(session, started, ended, paused, why, until, full, rights) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(session) DO UPDATE SET started = excluded.started, ended = excluded.ended, paused = excluded.paused,
               why = excluded.why, until = excluded.until, full = excluded.full, rights = excluded.rights",
        )?
        .execute(params![session, self.started, self.ended, self.paused, self.why.map(Why::name), self.until, self.full, self.rights.map(|rights| rights.map_or("", Rights::name))])?;
        Ok(())
    }

    /// The turn stopped at `at`, before it was done.
    pub fn stops(&mut self, at: &str, why: Why, until: Option<i64>) {
        // The mod of Claude Code can have said it before the transcript was read, and then the reason here is the better one.
        let since = self.paused.take().filter(|since| since.as_str() > at);
        (self.paused, self.why, self.until) = (Some(since.unwrap_or_else(|| at.into())), Some(why), until);
    }

    /// The agent answered at `at`, so nothing holds it back any more.
    pub fn answers(&mut self, at: &str) {
        if self.paused.as_deref().is_some_and(|since| since < at) {
            (self.paused, self.why, self.until) = (None, None, None);
        }
    }
}

/// Whether the follow-ups of a session wait, for its row `t`. After used-up credit they go on by themselves a minute after
/// the time that the agent named. Without a named time they wait for the person. To let them always wait for the person,
/// take out the last line.
pub const PAUSED: &str = "t.paused IS NOT NULL AND coalesce(t.go_on, 0) <= unixepoch(t.paused)
  AND NOT (t.why = 'credit' AND coalesce(t.until + 60 < unixepoch(), 0))";

/// Whether a turn runs, for a row `t`. A turn that a crash cut off has no end, so an hour of silence counts as one.
const RUNS: &str = "t.started > t.ended AND unixepoch() - 3600 < max(unixepoch(t.started),
  coalesce((SELECT unixepoch(at) FROM node WHERE id = 'session:' || t.session), 0))";

/// Whether the transcript of a session shows a turn that has not ended. False for an agent whose rows do not say it: only
/// Codex's do.
pub fn runs(conn: &Connection, session: &str) -> Result<bool> {
    conn.prepare_cached(&format!("SELECT EXISTS (SELECT 1 FROM turn t WHERE t.session = ?1 AND {RUNS})"))?
        .query_row([session], |r| r.get(0))
}

/// The same, but None when its transcript never showed a turn, so that nobody can tell.
pub fn busy(conn: &Connection, session: &str) -> Result<Option<bool>> {
    conn.prepare_cached(&format!("SELECT {RUNS} FROM turn t WHERE t.session = ?1 AND t.started <> ''"))?
        .query_row([session], |r| r.get(0))
        .optional()
}

/// What every session here may do whose agent says it, by the agent's own id.
pub fn rights(conn: &Connection) -> Result<HashMap<String, Rights>> {
    let mut stmt = conn.prepare_cached("SELECT session, rights FROM turn WHERE rights <> ''")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
    rows.filter_map(|row| row.map(|(session, name)| Some((session, Rights::named(&name)?))).transpose()).collect()
}

/// Why the follow-ups of a session wait.
#[derive(Clone, PartialEq, Debug)]
pub struct Pause {
    pub why: Why,
    /// When it goes on by itself, in seconds since 1970. Only for `Why::Credit`, and only if the agent said it.
    pub until: Option<i64>,
    /// In seconds since 1970.
    pub since: i64,
    /// The person let them go on. Then only an open Codex session still waits: after a stop it starts nothing by itself.
    pub over: bool,
}

/// Every session here whose follow-ups wait, by the agent's own id, and those that the person stopped.
pub fn paused(conn: &Connection) -> Result<HashMap<String, Pause>> {
    let sql = format!(
        "SELECT session, why, until, coalesce(unixepoch(paused), 0), NOT ({PAUSED}) FROM turn t WHERE paused IS NOT NULL AND (why = 'stopped' OR {PAUSED})"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map([], |r| {
        let why: Option<String> = r.get(1)?;
        let why = why.as_deref().and_then(Why::named).unwrap_or(Why::Error);
        Ok((r.get(0)?, Pause { why, until: r.get(2)?, since: r.get(3)?, over: r.get(4)? }))
    })?;
    rows.collect()
}

/// Whether the person stopped the last turn of a session, also when its follow-ups may go on since.
pub fn stopped(conn: &Connection, session: &str) -> Result<bool> {
    conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM turn WHERE session = ?1 AND paused IS NOT NULL AND why = 'stopped')",
    )?
    .query_row([session], |r| r.get(0))
}

/// Whether the person let a session go on after its last turn stopped, and it has not answered since.
pub fn went_on(conn: &Connection, session: &str) -> Result<bool> {
    let sql = format!(
        "SELECT EXISTS (SELECT 1 FROM turn t WHERE t.session = ?1 AND t.paused IS NOT NULL AND NOT ({PAUSED}))"
    );
    conn.prepare_cached(&sql)?.query_row([session], |r| r.get(0))
}

/// Notes that a session stopped just now, when somebody else knows it before its transcript does. Used-up credit stays the
/// reason when all that is known now is an error, unless the person let it go on since. That was for the stop before.
pub fn stops(conn: &Connection, session: &str, why: Why) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO turn(session, paused, why) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ'), ?2)
         ON CONFLICT(session) DO UPDATE SET paused = excluded.paused, why = excluded.why, until = NULL, go_on = NULL
         WHERE NOT (excluded.why = 'error' AND paused IS NOT NULL AND coalesce(why, '') = 'credit' AND go_on IS NULL AND unixepoch(paused) > unixepoch() - 300)",
    )?
    .execute(params![session, why.name()])?;
    Ok(())
}

/// The person lets the follow-ups of a session go on.
pub fn go_on(conn: &Connection, session: &str) -> Result<()> {
    lift(conn, session, true)
}

/// The person wrote something new for a session. After a stop or an error the agents themselves go on then, too. Without
/// credit it would only be refused.
pub fn speaks(conn: &Connection, session: &str) -> Result<()> {
    lift(conn, session, false)
}

fn lift(conn: &Connection, session: &str, credit: bool) -> Result<()> {
    // Later than the pause also when both happen in the same second.
    let sql = "UPDATE turn SET go_on = max(unixepoch(), unixepoch(paused) + 1) WHERE session = ?1 AND paused IS NOT NULL AND (?2 OR coalesce(why, '') <> 'credit')";
    conn.prepare_cached(sql)?.execute(params![session, credit])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use std::path::Path;

    fn why(store: &Store) -> Option<(Why, Option<i64>)> {
        paused(&store.conn).unwrap().remove("s").filter(|pause| !pause.over).map(|pause| (pause.why, pause.until))
    }

    #[test]
    fn follow_ups_wait_until_the_person_or_the_named_time_lets_them_go_on() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let at = |ago: &str| -> String {
            store.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)", [ago], |r| r.get(0)).unwrap()
        };
        let now: i64 = store.conn.query_row("SELECT unixepoch()", [], |r| r.get(0)).unwrap();
        let mut turn = Turn::load(&store.conn, "s").unwrap();
        assert_eq!((turn.clone(), why(&store)), (Turn::default(), None));
        let pause = |why, until| Some((why, until));

        turn.stops(&at("-60 seconds"), Why::Stopped, None);
        turn.save(&store.conn, "s").unwrap();
        assert_eq!((Turn::load(&store.conn, "s").unwrap(), why(&store)), (turn.clone(), pause(Why::Stopped, None)));
        go_on(&store.conn, "s").unwrap();
        turn.save(&store.conn, "s").unwrap();
        assert_eq!(why(&store), None, "the reader does not take back what the person said");
        assert!(
            went_on(&store.conn, "s").unwrap()
                && stopped(&store.conn, "s").unwrap()
                && paused(&store.conn).unwrap()["s"].over
        );

        // It stops again in this very second, and the person goes on in the same one.
        stops(&store.conn, "s", Why::Stopped).unwrap();
        store.conn.execute("UPDATE turn SET go_on = unixepoch(paused)", []).unwrap();
        assert_eq!(why(&store), pause(Why::Stopped, None));
        go_on(&store.conn, "s").unwrap();
        assert_eq!(why(&store), None);

        for (until, waits) in [(Some(now + 90), true), (Some(now - 30), true), (Some(now - 90), false), (None, true)] {
            turn = Turn::default();
            turn.stops(&at("+2 seconds"), Why::Credit, until);
            turn.save(&store.conn, "s").unwrap();
            assert_eq!(why(&store).is_some(), waits, "{until:?}");
        }
        speaks(&store.conn, "s").unwrap();
        assert!(why(&store).is_some() && !stopped(&store.conn, "s").unwrap(), "new words bring no credit");
        turn.answers(&at("-1 seconds"));
        assert_ne!(turn, Turn::default(), "that was said before");
        turn.answers(&at("+3 seconds"));
        assert_eq!(turn, Turn::default());
        turn.save(&store.conn, "s").unwrap();
        assert!(!went_on(&store.conn, "s").unwrap());
    }

    #[test]
    fn used_up_credit_stays_the_reason_whoever_says_first_that_it_stopped() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let before: String = store
            .conn
            .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 seconds')", [], |r| r.get(0))
            .unwrap();
        stops(&store.conn, "s", Why::Error).unwrap();
        let mut turn = Turn::load(&store.conn, "s").unwrap();
        let since = turn.paused.clone();
        turn.stops(&before, Why::Credit, Some(i64::from(i32::MAX)));
        assert_eq!(turn.paused, since, "the later time counts");
        turn.save(&store.conn, "s").unwrap();
        let credit = Some((Why::Credit, Some(i64::from(i32::MAX))));
        assert_eq!(why(&store), credit);
        stops(&store.conn, "s", Why::Error).unwrap();
        assert_eq!(why(&store), credit);
        // Signed in to another account, the person lets it go on. When that one fails too, the rest waits again.
        go_on(&store.conn, "s").unwrap();
        assert_eq!(why(&store), None);
        stops(&store.conn, "s", Why::Error).unwrap();
        assert_eq!(why(&store), Some((Why::Error, None)));
        stops(&store.conn, "s", Why::Stopped).unwrap();
        assert_eq!(why(&store), Some((Why::Stopped, None)));
        speaks(&store.conn, "s").unwrap();
        assert_eq!(why(&store), None);
    }

    #[test]
    fn a_turn_without_an_end_runs_until_an_hour_of_silence() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let set = |started: &str, ended: &str| {
            let sql = "INSERT OR REPLACE INTO turn(session, started, ended) VALUES ('s', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1), strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?2))";
            store.conn.execute(sql, [started, ended]).unwrap();
            runs(&store.conn, "s").unwrap()
        };
        assert!(!runs(&store.conn, "s").unwrap());
        assert_eq!(busy(&store.conn, "s").unwrap(), None, "nobody can tell");
        assert_eq!(
            [set("-1 minutes", "-2 minutes"), set("-2 minutes", "-1 minutes"), set("-2 hours", "-3 hours")],
            [true, false, false]
        );
        store.conn.execute("INSERT INTO node(id, kind, label, body, at) VALUES ('session:s', 'session', '', '', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))", []).unwrap();
        assert!(set("-2 hours", "-3 hours"), "it did something a moment ago");
        assert_eq!(busy(&store.conn, "s").unwrap(), Some(true));
    }

    #[test]
    fn the_wider_of_two_forms_says_what_codex_may_do() {
        use serde_json::json;
        let old = |kind: &str| json!({ "type": kind });
        let entry = |access: &str, path: Value| json!({ "access": access, "path": path });
        let root = || json!({ "type": "special", "value": { "kind": "root" } });
        let new = |entries: &[Value]| json!({ "type": "managed", "file_system": { "type": "restricted", "entries": entries } });
        let shop = entry("write", json!({ "type": "path", "path": "/w/shop" }));
        let none = Value::Null;
        for (old, new, want) in [
            (old("read-only"), none.clone(), Some(Rights::Read)),
            (old("workspace-write"), new(&[entry("read", root()), shop.clone()]), Some(Rights::Write)),
            (none.clone(), new(&[entry("read", root())]), Some(Rights::Read)),
            (none.clone(), new(&[entry("read", root()), shop]), Some(Rights::Write)),
            (none.clone(), new(&[entry("write", root())]), Some(Rights::Full)),
            (old("read-only"), json!({ "type": "disabled" }), Some(Rights::Full)),
            (none.clone(), json!({ "type": "managed", "file_system": { "type": "unrestricted" } }), Some(Rights::Full)),
            (old("danger-full-access"), none.clone(), Some(Rights::Full)),
            (none.clone(), json!({ "type": "external" }), None),
            (none.clone(), none, None),
        ] {
            assert_eq!(
                Rights::of_codex(&json!({ "sandbox_policy": old, "permission_profile": new })),
                want,
                "{old} {new}"
            );
        }
    }
}
