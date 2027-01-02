//! Read from the transcripts, and private to this computer, like `source`.

use crate::live::seconds;
use crate::secrets::clean;
use crate::store::line;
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
  go_on INTEGER, -- when the person let them go on, in seconds since 1970
  said TEXT, -- why the last turn ended with an error, in the agent's words, until `take_errors` told it
  error TEXT) WITHOUT ROWID; -- the same, as long as that turn is the last one
";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Why {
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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Rights {
    Read,
    Write,
    /// Everything that the person can do on this computer.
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

    /// Only where it plainly is one of the three: the others ask or judge each time. `bypassPermissions` is none of
    /// them either: that takes the person's own yes.
    pub(crate) fn of_claude(mode: &str) -> Option<Self> {
        match mode {
            "plan" => Some(Self::Read),
            "acceptEdits" => Some(Self::Write),
            _ => None,
        }
    }

    /// Codex can say it in two forms. The wider one counts, so that nobody is told less than what can happen.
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

/// Times are as the agent wrote them, in UTC.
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
    said: Option<String>,
    error: Option<String>,
}

fn reason(words: &str) -> String {
    line(&clean(plain(words).trim()), 300).trim_end_matches('.').into()
}

/// A JSON string, also one whose end was cut off.
fn cut_string(json: &str) -> Option<String> {
    let mut chars = json.trim_start().strip_prefix('"')?.chars();
    let mut text = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => text.extend(chars.next().map(|c| if matches!(c, 'n' | 't' | 'r') { ' ' } else { c })),
            c => text.push(c),
        }
    }
    Some(text)
}

/// An agent can pass on the answer of its API as it came, in JSON. Only the sentence in it is for a person, in a row, on a
/// card or in a message to another session. Also from JSON that was cut off after the sentence.
pub fn plain(words: &str) -> std::borrow::Cow<'_, str> {
    let Some(at) = words.find('{') else { return words.into() };
    let (before, json) = words.split_at(at);
    let sentence = match serde_json::from_str::<Value>(json) {
        Ok(json) => {
            [&json["error"]["message"], &json["message"]].into_iter().find_map(|m| m.as_str().map(String::from))
        }
        Err(_) => json.split_once(r#""message":"#).and_then(|(_, rest)| cut_string(rest)),
    };
    match sentence.filter(|sentence| !sentence.trim().is_empty()) {
        Some(sentence) => format!("{before}{}", sentence.trim()).into(),
        None => words.into(),
    }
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
                said: r.get(7)?,
                error: r.get(8)?,
            })
        };
        let known = conn
            .prepare_cached(
                "SELECT started, ended, paused, why, until, full, rights, said, error FROM turn WHERE session = ?1",
            )?
            .query_row([session], row)
            .optional()?;
        Ok(known.unwrap_or_default())
    }

    pub fn save(&self, conn: &Connection, session: &str) -> Result<()> {
        conn.prepare_cached(
            "INSERT INTO turn(session, started, ended, paused, why, until, full, rights, said, error) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(session) DO UPDATE SET started = excluded.started, ended = excluded.ended, paused = excluded.paused,
               why = excluded.why, until = excluded.until, full = excluded.full, rights = excluded.rights, said = excluded.said, error = excluded.error",
        )?
        .execute(params![session, self.started, self.ended, self.paused, self.why.map(Why::name), self.until, self.full, self.rights.map(|rights| rights.map_or("", Rights::name)), self.said, self.error])?;
        Ok(())
    }

    pub fn stops(&mut self, at: &str, why: Why, until: Option<i64>) {
        // Without a proper time no query could tell of this session or any other. So it counts as the oldest.
        let at = if seconds(at).is_some() { at } else { "1970-01-01T00:00:00.000Z" };
        // The mod of Claude Code can have said it before the transcript was read. The reason here is the better one.
        let since = self.paused.take().filter(|since| since.as_str() > at);
        if since.is_none() || [self.why, Some(why)] != [Some(Why::Error); 2] {
            self.error = None;
        }
        (self.paused, self.why, self.until) = (Some(since.unwrap_or_else(|| at.into())), Some(why), until);
        self.said = None;
    }

    /// With what the agent said about it. That credit is used up needs no more words.
    pub fn fails(&mut self, at: &str, why: Why, until: Option<i64>, words: &Value) {
        self.stops(at, why, until);
        self.said = words.as_str().filter(|_| why == Why::Error).map(reason);
        self.error = self.said.clone().or(self.error.take());
    }

    pub fn answers(&mut self, at: &str) {
        if self.paused.as_deref().is_some_and(|since| since < at) {
            (self.paused, self.why, self.until, self.said, self.error) = Default::default();
        }
    }
}

/// For a row `t`. After used-up credit follow-ups go on by themselves a minute after the time that the agent named.
/// Without one they wait for the person. To let them always wait for the person, take out the last line.
pub const PAUSED: &str = "t.paused IS NOT NULL AND coalesce(t.go_on, 0) <= unixepoch(t.paused)
  AND NOT (t.why = 'credit' AND coalesce(t.until + 60 < unixepoch(), 0))";

/// Whether a turn runs, for a row `t`. A turn that a crash cut off has no end, so an hour of silence counts as one.
const RUNS: &str = "t.started > t.ended AND unixepoch() - 3600 < max(unixepoch(t.started),
  coalesce((SELECT unixepoch(at) FROM node WHERE id = 'session:' || t.session), 0))";

/// False for an agent whose rows do not say it: only Codex's do.
pub fn runs(conn: &Connection, session: &str) -> Result<bool> {
    conn.prepare_cached(&format!("SELECT EXISTS (SELECT 1 FROM turn t WHERE t.session = ?1 AND {RUNS})"))?
        .query_row([session], |r| r.get(0))
}

/// None when its transcript never showed a turn, so that nobody can tell.
pub fn busy(conn: &Connection, session: &str) -> Result<Option<bool>> {
    conn.prepare_cached(&format!("SELECT {RUNS} FROM turn t WHERE t.session = ?1 AND t.started <> ''"))?
        .query_row([session], |r| r.get(0))
        .optional()
}

/// By the agent's own id, where its agent says it.
pub fn rights(conn: &Connection) -> Result<HashMap<String, Rights>> {
    let mut stmt = conn.prepare_cached("SELECT session, rights FROM turn WHERE rights <> ''")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
    rows.filter_map(|row| row.map(|(session, name)| Some((session, Rights::named(&name)?))).transpose()).collect()
}

#[derive(Clone, PartialEq, Debug)]
pub struct Pause {
    pub why: Why,
    /// When it goes on by itself, in seconds since 1970. Only for `Why::Credit`, and only if the agent said it.
    pub until: Option<i64>,
    /// In seconds since 1970.
    pub since: i64,
    /// The person let them go on. Only an open Codex session still waits: after a stop it starts nothing by itself.
    pub over: bool,
    /// Why the turn ended with an error, on one line, when its agent or our program of it said so.
    pub said: Option<String>,
}

/// By the agent's own id, and also those that the person stopped.
pub fn paused(conn: &Connection) -> Result<HashMap<String, Pause>> {
    let sql = format!(
        "SELECT session, why, until, coalesce(unixepoch(paused), 0), NOT ({PAUSED}), error FROM turn t WHERE paused IS NOT NULL AND (why = 'stopped' OR {PAUSED})"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map([], |r| {
        let why: Option<String> = r.get(1)?;
        let why = why.as_deref().and_then(Why::named).unwrap_or(Why::Error);
        Ok((r.get(0)?, Pause { why, until: r.get(2)?, since: r.get(3)?, over: r.get(4)?, said: r.get(5)? }))
    })?;
    rows.collect()
}

/// Also when its follow-ups may go on since.
pub fn stopped(conn: &Connection, session: &str) -> Result<bool> {
    conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM turn WHERE session = ?1 AND paused IS NOT NULL AND why = 'stopped')",
    )?
    .query_row([session], |r| r.get(0))
}

/// And it has not answered since.
pub fn went_on(conn: &Connection, session: &str) -> Result<bool> {
    let sql = format!(
        "SELECT EXISTS (SELECT 1 FROM turn t WHERE t.session = ?1 AND t.paused IS NOT NULL AND NOT ({PAUSED}))"
    );
    conn.prepare_cached(&sql)?.query_row([session], |r| r.get(0))
}

/// For whoever knows it before the transcript does. Used-up credit stays the reason when all that is known now is an
/// error, unless the person let it go on since: that was for the stop before.
pub fn stops(conn: &Connection, session: &str, why: Why) -> Result<()> {
    ends(conn, session, why, None)
}

/// With an error, for which the words of the agent in its transcript count first.
pub fn fails(conn: &Connection, session: &str, words: &str) -> Result<()> {
    ends(conn, session, Why::Error, Some(reason(words)))
}

fn ends(conn: &Connection, session: &str, why: Why, error: Option<String>) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO turn(session, paused, why, error) VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ'), ?2, ?3)
         ON CONFLICT(session) DO UPDATE SET paused = excluded.paused, why = excluded.why, until = NULL, go_on = NULL, said = NULL,
           error = coalesce(CASE WHEN why = 'error' AND excluded.why = 'error' AND coalesce(go_on, 0) <= unixepoch(paused)
                                   AND unixepoch(paused) > unixepoch() - 300 THEN error END, excluded.error)
         WHERE NOT (excluded.why = 'error' AND paused IS NOT NULL AND coalesce(why, '') = 'credit' AND go_on IS NULL AND unixepoch(paused) > unixepoch() - 300)",
    )?
    .execute(params![session, why.name(), error])?;
    Ok(())
}

/// With the words of their agents. Each error comes once.
pub fn take_errors(conn: &Connection) -> Result<Vec<(String, String)>> {
    // After a day, or when the person let it go on, nobody has to hear it any more.
    let sql = "SELECT session, said, coalesce(go_on, 0) <= unixepoch(paused) AND unixepoch(paused) > unixepoch() - 86400 FROM turn WHERE said IS NOT NULL";
    let mut stmt = conn.prepare_cached(sql)?;
    let row = |r: &Row| Ok(((r.get(0)?, r.get(1)?), r.get(2)?));
    let all = stmt.query_map([], row)?.collect::<Result<Vec<((String, String), bool)>>>()?;
    for ((session, said), _) in &all {
        conn.execute("UPDATE turn SET said = NULL WHERE session = ?1 AND said = ?2", [session, said])?;
    }
    Ok(all.into_iter().filter(|(_, new)| *new).map(|(error, _)| error).collect())
}

pub fn go_on(conn: &Connection, session: &str) -> Result<()> {
    lift(conn, session, true)
}

/// After a stop or an error the agents themselves go on then, too. Without credit it would only be refused.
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
mod tests;
