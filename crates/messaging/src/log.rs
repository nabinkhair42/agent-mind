//! The activity log: what AgentMind did for each session, and what came of it. It is private to this computer, and holds no
//! words of a conversation, a command or a file.

use super::{Agent, Res, SCHEMA, acp, codex, data_folder_of, plugin_alive, vscode};
use agentmind::secrets::clean;
use agentmind::store::{Store, clip};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

/// How long an event is kept, in seconds, and how many of them.
const KEPT: i64 = 14 * 86400;
const MOST: i64 = 20_000;
/// The most that one reading gives.
const PAGE: i64 = 500;
/// How much of an error is kept, in characters.
const LONGEST: usize = 300;
/// What a follow-up says when its agent has it and gave no answer.
pub(crate) const NO_ANSWER: &str = "It took this and never answered.";

/// What happened to a session.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Queued,
    Handed,
    /// It waits on the other computer.
    There,
    /// The agent began with it.
    Arrived,
    FirstAnswer,
    Answered,
    NoAnswer,
    NotDelivered,
    StopAsked,
    StopTaken,
    Stopped,
    /// The turn was over before.
    StopLate,
    /// The program of the agent had to be ended for it.
    Forced,
    NotStopped,
    Asked,
    Replied,
    Refused,
    NotReplied,
    Started,
    NotStarted,
    Limit,
    /// The limit is over, and "Continue" was sent.
    Reset,
    Broke,
    ProgramStarted,
    ProgramEnded,
    /// Two sources said different things for a while. The better one counted.
    Differs,
}

/// Its name in the table and what a person reads. `{}` is the agent.
const ALL: [(What, &str, &str); 26] = [
    (What::Queued, "queued", "Message queued"),
    (What::Handed, "handed", "Message handed to {}"),
    (What::There, "there", "Message waits on the other device"),
    (What::Arrived, "arrived", "{} began with the message"),
    (What::FirstAnswer, "first_answer", "First answer"),
    (What::Answered, "answered", "Answered"),
    (What::NoAnswer, "no_answer", "{} took a message and never answered"),
    (What::NotDelivered, "not_delivered", "Message not delivered"),
    (What::StopAsked, "stop_asked", "Stop asked"),
    (What::StopTaken, "stop_taken", "{} took the stop"),
    (What::Stopped, "stopped", "Stopped"),
    (What::StopLate, "stop_late", "Nothing to stop, the turn was over"),
    (What::Forced, "forced", "Stopped by force"),
    (What::NotStopped, "not_stopped", "{} did not stop"),
    (What::Asked, "asked", "{} asked something"),
    (What::Replied, "replied", "Question answered"),
    (What::Refused, "refused", "Question refused"),
    (What::NotReplied, "not_replied", "The answer did not reach {}"),
    (What::Started, "started", "Task started"),
    (What::NotStarted, "not_started", "Task did not start"),
    (What::Limit, "limit", "Limit reached"),
    (What::Reset, "reset", "Limit over, “Continue” sent"),
    (What::Broke, "broke", "{} stopped with an error"),
    (What::ProgramStarted, "program_started", "Program of {} started"),
    (What::ProgramEnded, "program_ended", "Program of {} ended"),
    (What::Differs, "differs", "Two answers about what {} does"),
];

impl What {
    fn row(self) -> (&'static str, &'static str) {
        ALL.iter().find(|(what, ..)| *what == self).map_or(("", ""), |(_, name, says)| (name, says))
    }

    pub fn is_problem(self) -> bool {
        use What::*;
        matches!(self, NoAnswer | NotDelivered | NotStopped | NotReplied | NotStarted | Broke)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Event {
    pub id: i64,
    /// The agent's own id of the session. Empty for a task that did not start.
    pub session: String,
    pub agent: Option<Agent>,
    /// How AgentMind reaches this session. Empty when nobody knows.
    pub way: String,
    pub what: What,
    /// Of an error, or the code with which a program ended.
    pub why: String,
    /// In local time, as `2026-01-31 14:05:09`.
    pub at: String,
}

impl Event {
    /// In plain words: "Message handed to Claude".
    pub fn says(&self) -> String {
        let says = self.what.row().1.replacen("{}", self.agent.map_or("the agent", speaker), 1);
        let mut rest = says.chars();
        rest.next().into_iter().flat_map(char::to_uppercase).chain(rest).collect()
    }

    /// The same after the title of its session: "Next app version: message handed to Claude".
    pub fn line(&self, title: Option<&str>) -> String {
        let says = self.says();
        let Some(title) = title else { return says };
        // The name of an agent keeps its first letter.
        let named = self.what.row().1.starts_with("{}") && self.agent.is_some();
        let mut rest = says.chars();
        let first = rest.next().map(|first| if named { first } else { first.to_ascii_lowercase() });
        format!("{title}: {}{}", first.into_iter().collect::<String>(), rest.as_str())
    }
}

/// The agent in a sentence.
pub fn speaker(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude",
        Agent::Codex => "Codex",
        Agent::OpenCode => "OpenCode",
        Agent::Copilot => "Copilot",
        Agent::Antigravity => "Antigravity",
        Agent::Kiro => "Kiro",
        Agent::Cursor => "Cursor",
        Agent::Grok => "Grok",
        Agent::Cline => "Cline",
    }
}

/// Notes what happened just now. Every part of AgentMind calls this. `why` is only for the words of an error, and is cleaned
/// here. The log is no reason for anything else to fail.
pub fn note(db: &Connection, session: &str, what: What, why: &str) {
    note_of(db, None, session, what, why);
}

/// The same for a session that the graph may not know yet.
pub fn note_of(db: &Connection, agent: Option<Agent>, session: &str, what: What, why: &str) {
    write(db, agent, session, what, why, None, None).unwrap_or_else(|e| eprintln!("agentmind: not in the log: {e}"));
}

/// `at` is when it happened, if that was not now.
fn write(
    db: &Connection,
    agent: Option<Agent>,
    session: &str,
    what: What,
    why: &str,
    follow_up: Option<i64>,
    at: Option<i64>,
) -> rusqlite::Result<()> {
    db.execute_batch(SCHEMA)?;
    let mut stmt = db.prepare_cached("SELECT path FROM source WHERE session = ?1 LIMIT 1")?;
    let path: String = stmt.query_row([session], |r| r.get(0)).optional()?.unwrap_or_default();
    let agent = agent.or_else(|| (!path.is_empty()).then(|| Agent::of_source(&path)));
    let way = agent.map_or("", |agent| way(db, agent, session, &path));
    db.prepare_cached(
        "INSERT INTO event(at, session, agent, way, what, why, follow_up) VALUES (coalesce(?1, unixepoch()), ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![at, session, agent.map(Agent::name), way, what.row().0, plain(why), follow_up])?;
    Ok(())
}

/// How AgentMind reaches a session.
fn way(db: &Connection, agent: Agent, session: &str, path: &str) -> &'static str {
    match agent {
        _ if crate::line::has(session) || acp::takes(path) => "a program of AgentMind",
        Agent::Claude if data_folder_of(db).is_some_and(|data| plugin_alive(data, session)) => "the add-on",
        // One without the add-on goes on only this way.
        Agent::Claude => "a program of AgentMind",
        Agent::Codex if codex::is_open_by(Path::new(path), session) => "Codex's own server",
        Agent::Codex => "a program of AgentMind",
        Agent::OpenCode => "OpenCode's server",
        Agent::Copilot if path.is_empty() || vscode::wrote(Path::new(path)) => "VS Code",
        _ => "",
    }
}

/// The words of an error without what they can name: secrets, addresses, accounts, folders and files. In one line.
fn plain(why: &str) -> String {
    let hidden = |word: &str| {
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '/' && c != '~' && c != '\\');
        if bare.split_once('@').is_some_and(|(name, host)| !name.is_empty() && !host.is_empty()) {
            Some("[address]")
        } else if bare.contains('\\') || bare.starts_with('~') || bare.trim_start_matches('/').contains('/') {
            Some("[path]")
        } else if bare.len() >= 16
            && bare.bytes().any(|b| b.is_ascii_digit())
            && bare.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            Some("[id]")
        } else {
            None
        }
    };
    let clean = clean(why);
    let words: Vec<&str> = clean.split_whitespace().map(|word| hidden(word).unwrap_or(word)).collect();
    clip(&words.join(" "), LONGEST)
}

/// How far a follow-up is, for the log. In `noted` each row has what was written down of it last.
const STAGE: &str =
    "CASE WHEN status LIKE 'failed%' THEN 'failed' WHEN status = 'given' THEN 'sending' ELSE status END";

/// Writes down what became of the follow-ups of a session, or of all, since it was last asked. So nothing that changes a row
/// has to think of the log.
pub(crate) fn follow(db: &Connection, session: Option<&str>) -> rusqlite::Result<()> {
    let which = if session.is_some() { "session = ?1" } else { "?1 IS NULL" };
    let sql = format!(
        "SELECT id, session, {STAGE}, status, noted IS NULL, unixepoch(arrived) FROM follow_up WHERE {which} AND coalesce(noted, '') <> {STAGE} ORDER BY id"
    );
    let rows: Vec<(i64, String, String, String, bool, Option<i64>)> = db
        .prepare_cached(&sql)?
        .query_map([session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<Result<_, _>>()?;
    for (id, session, stage, status, new, arrived) in rows {
        let what = match stage.as_str() {
            "waiting" if new => Some(What::Queued),
            "sending" => Some(What::Handed),
            "there" => Some(What::There),
            "sent" => Some(What::Arrived),
            "failed" if status.ends_with(NO_ANSWER) => Some(What::NoAnswer),
            "failed" => Some(What::NotDelivered),
            _ => None,
        };
        db.prepare_cached("UPDATE follow_up SET noted = ?2 WHERE id = ?1")?.execute(params![id, stage])?;
        if let Some(what) = what {
            let why = status.strip_prefix("failed: ").unwrap_or_default();
            // What happened says that already.
            let why = why.strip_suffix(NO_ANSWER).unwrap_or(why);
            write(db, None, &session, what, why, Some(id), arrived.filter(|_| what == What::Arrived))?;
        }
    }
    Ok(())
}

/// Brings the log up to date with what the reader found, and takes out what is old.
pub(crate) fn tend(store: &Store) -> Res<()> {
    let db = &store.conn;
    follow(db, None)?;
    // Our own stop was written down already, and a follow-up that fails pauses those behind it without an error of the agent.
    let sql = "SELECT session, why, unixepoch(paused) FROM turn t WHERE paused > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 day') AND NOT EXISTS (
                 SELECT 1 FROM event e WHERE e.session = t.session AND abs(e.at - unixepoch(t.paused)) < 60
                   AND e.what IN ('stopped', 'forced', 'broke', 'limit', 'not_delivered'))";
    let rows: Vec<(String, Option<String>, Option<i64>)> =
        db.prepare_cached(sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    for (session, why, at) in rows {
        let what = match why.as_deref() {
            Some("stopped") => What::Stopped,
            Some("credit") => What::Limit,
            _ => What::Broke,
        };
        write(db, None, &session, what, "", None, at)?;
    }
    // Only the oldest one is looked at each time.
    let old = "SELECT EXISTS (SELECT 1 FROM event WHERE id = (SELECT min(id) FROM event) AND (at < unixepoch() - ?1 OR id <= (SELECT max(id) FROM event) - ?2))";
    if db.prepare_cached(old)?.query_row([KEPT, MOST], |r| r.get(0))? {
        let sql = "DELETE FROM event WHERE at < unixepoch() - ?1 OR id <= (SELECT max(id) FROM event) - ?2";
        db.execute(sql, [KEPT, MOST])?;
    }
    Ok(())
}

/// What an agent said to one follow-up.
struct Answers {
    to: i64,
    session: String,
    /// The agent began with the next one, so it was done with this one.
    over: bool,
    /// The log has the first answer.
    begun: bool,
    /// When it said the first and the last of it, in seconds since 1970.
    first: i64,
    last: i64,
}

/// Writes down the first answer to each follow-up that arrived in the last day, and when its turn was over. `works` says
/// whether a session is at it or waits for its person.
pub fn note_answers(store: &Store, works: impl Fn(&str) -> bool) -> Res<()> {
    let db = &store.conn;
    db.execute_batch(SCHEMA)?;
    // Times are compared as the agent wrote them where that is known: an answer can come in the same second as the next words.
    let sql = "WITH a AS (SELECT e.follow_up AS id, e.session, coalesce(f.arrived, strftime('%Y-%m-%dT%H:%M:%fZ', e.at, 'unixepoch')) AS since,
                   (SELECT coalesce(g.arrived, strftime('%Y-%m-%dT%H:%M:%fZ', n.at, 'unixepoch')) FROM event n LEFT JOIN follow_up g ON g.id = n.follow_up
                      WHERE n.session = e.session AND n.id > e.id AND n.what = 'arrived' ORDER BY n.id LIMIT 1) AS next,
                   EXISTS (SELECT 1 FROM event x WHERE x.session = e.session AND x.follow_up = e.follow_up AND x.what = 'first_answer') AS begun
                 FROM event e LEFT JOIN follow_up f ON f.id = e.follow_up
                 WHERE e.what = 'arrived' AND e.at > unixepoch() - 86400 AND NOT EXISTS (SELECT 1 FROM event x WHERE x.session = e.session AND x.id > e.id
                   AND (x.what = 'answered' AND x.follow_up = e.follow_up OR x.what IN ('no_answer', 'stopped', 'forced', 'broke', 'limit'))))
               SELECT a.id, a.session, a.next IS NOT NULL, a.begun, unixepoch(min(e.at)), unixepoch(max(e.at)) FROM a
                 JOIN edge e ON e.dst = 'session:' || a.session AND e.rel = 'said_in' AND e.at >= a.since AND e.at < coalesce(a.next, '~')
                 JOIN node n ON n.id = e.src AND n.label = 'assistant' AND n.body <> '' GROUP BY a.id, a.session";
    let row = |r: &rusqlite::Row| {
        Ok(Answers {
            to: r.get(0)?,
            session: r.get(1)?,
            over: r.get(2)?,
            begun: r.get(3)?,
            first: r.get(4)?,
            last: r.get(5)?,
        })
    };
    let all = db.prepare_cached(sql)?.query_map([], row)?.collect::<Result<Vec<_>, _>>()?;
    for one in all {
        if !one.begun {
            write(db, None, &one.session, What::FirstAnswer, "", Some(one.to), Some(one.first))?;
        }
        if one.over || !works(&one.session) {
            write(db, None, &one.session, What::Answered, "", Some(one.to), Some(one.last))?;
        }
    }
    Ok(())
}

/// The last events, the newest first: of one session, by the agent's own id, or of all. `since` is in seconds since 1970.
pub fn events(store: &Store, session: Option<&str>, since: i64) -> Res<Vec<Event>> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT id, session, agent, way, what, why, strftime('%Y-%m-%d %H:%M:%S', at, 'unixepoch', 'localtime') FROM event
               WHERE (?1 IS NULL OR session = ?1) AND at >= ?2 ORDER BY event.at DESC, id DESC LIMIT ?3";
    let mut stmt = store.conn.prepare_cached(sql)?;
    let rows = stmt.query_map(params![session, since, PAGE], |r| {
        let (agent, what): (Option<String>, String) = (r.get(2)?, r.get(4)?);
        // A newer AgentMind can have written what this one does not know.
        let Some((what, ..)) = ALL.iter().find(|(_, name, _)| *name == what) else { return Ok(None) };
        Ok(Some(Event {
            id: r.get(0)?,
            session: r.get(1)?,
            agent: agent.as_deref().and_then(Agent::named),
            way: r.get(3)?,
            what: *what,
            why: r.get(5)?,
            at: r.get(6)?,
        }))
    })?;
    Ok(rows.filter_map(Result::transpose).collect::<Result<_, _>>()?)
}

/// The last hour for somebody who looks for a mistake in AgentMind: without any title, folder or name.
pub fn report(store: &Store) -> Res<String> {
    let hour: i64 = store.conn.query_row("SELECT unixepoch() - 3600", [], |r| r.get(0))?;
    let mut names: Vec<String> = store.computers()?.into_values().map(|(_, name)| name).collect();
    names.retain(|name| !name.trim().is_empty());
    // The longest first, because one can be a part of another.
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    let mut sessions: Vec<String> = Vec::new();
    let mut out = format!("AgentMind {} on {}\n", env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    for event in events(store, None, hour)?.iter().rev() {
        let number = sessions.iter().position(|id| *id == event.session).unwrap_or_else(|| {
            sessions.push(event.session.clone());
            sessions.len() - 1
        });
        let why = names.iter().fold(event.why.clone(), |why, name| why.replace(name, "[device]"));
        let through = if event.way.is_empty() { String::new() } else { format!(" ({})", event.way) };
        let why = if why.is_empty() { why } else { format!(": {why}") };
        out += &format!("{} session {}{through}: {}{why}\n", event.at, number + 1, event.says());
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
