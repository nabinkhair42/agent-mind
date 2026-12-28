//! A piece of work that one agent session gave another one with `tell`. It is the follow-up in the queue of that session,
//! and `tell:<its number>` stands in the line above its words. By that it is found again in the conversation, on whatever
//! device that is.

use super::facts::{ago, short};
use super::find::States;
use super::{Store, line, quote};
use crate::ingest::Agent;
use crate::live::{now, seconds};
use crate::mcp::QUOTES;
use crate::steps;
use crate::team::told_agent;
use crate::turns::{self, Why};
use rusqlite::{OptionalExtension, Result, params};

/// Before the number of such a piece of work.
pub const TELL: &str = "tell:";

/// Why nobody but its person can give a session work. A piece of work that ended so was refused, and did not fail.
pub const KEPT: &str = "This session works without checks, so only its person can write to it.";
pub const REFUSED: &str = "Only the person at that computer can go on with this session.";

/// How long a session that is free says nothing until its last words count as its answer: in seconds, when its agent does
/// not write down the end of a turn, and when it does or nobody knows whether it works.
const QUIET: i64 = 10;
const SILENT: i64 = 120;
/// The most of an answer, in characters and lines: for a session that looks, and for one that hears it by itself.
const RESULT: (usize, usize) = (8000, 200);
const HEARD: (usize, usize) = (2000, 60);
/// After so many hours a session hears how far its work is, also when that is not over.
const PATIENCE: i64 = 12;

/// What a session here hears by itself of the work that it gave another one.
pub struct Report {
    /// The number of that work.
    pub number: i64,
    /// The agent's own id of the session that hears it.
    pub to: String,
    /// The session that had the work, as `team::teller` reads it.
    pub from: String,
    pub says: String,
}

/// How far a piece of work is.
struct Stand {
    /// One of "Waiting", "Working", "Needs its person", "Answered", "Stopped", "Failed", "Refused" and "Removed".
    state: &'static str,
    /// More about it, as the rest of a sentence. Can be empty.
    why: String,
    /// When its session began with it, and when that turn was over.
    began: Option<String>,
    ended: Option<String>,
}

impl Stand {
    fn new(state: &'static str, why: impl Into<String>) -> Self {
        Self { state, why: why.into(), began: None, ended: None }
    }

    fn over(&self) -> bool {
        !matches!(self.state, "Waiting" | "Working" | "Needs its person")
    }

    fn says(&self) -> String {
        if self.why.is_empty() { self.state.into() } else { format!("{}: {}", self.state, line(&self.why, 300)) }
    }
}

struct Row {
    id: i64,
    /// As the graph here knows it, without `session:`.
    session: String,
    status: String,
    /// It is for another device.
    away: bool,
    at: i64,
    /// What `note_ends` wrote.
    ended: Option<String>,
    ahead: i64,
}

impl Store {
    fn told_row(&self, number: i64) -> Result<Option<Row>> {
        if !self.conn.table_exists(None, "follow_up")? {
            return Ok(None);
        }
        // The one that its person sent again stands for the one that failed.
        let sql = "WITH RECURSIVE tries(id) AS (SELECT ?1 UNION SELECT f.id FROM follow_up f JOIN tries ON f.again = tries.id)
                   SELECT session, status, computer IS NOT NULL, coalesce(at, 0), ended, (SELECT count(*) FROM follow_up o WHERE o.session = f.session
                     AND o.status IN ('waiting', 'sending', 'given', 'there') AND coalesce(o.place, o.id) < coalesce(f.place, f.id)), id
                   FROM follow_up f WHERE id IN tries AND told IS NOT NULL AND sender IS NULL ORDER BY id DESC LIMIT 1";
        let row = |r: &rusqlite::Row| {
            Ok(Row {
                id: r.get(6)?,
                session: r.get(0)?,
                status: r.get(1)?,
                away: r.get(2)?,
                at: r.get(3)?,
                ended: r.get(4)?,
                ahead: r.get(5)?,
            })
        };
        self.conn.prepare_cached(sql)?.query_row([number], row).optional()
    }

    fn stand(&self, number: i64, row: &Row, states: Option<&States>) -> Result<Stand> {
        if let Some(why) = row.status.strip_prefix("failed: ") {
            return Ok(Stand::new(
                if why.ends_with(KEPT) || why.ends_with(REFUSED) { "Refused" } else { "Failed" },
                why,
            ));
        }
        if row.status != "sent" {
            return Ok(Stand::new("Waiting", self.waits_for(row, states)?));
        }
        let node = format!("session:{}", row.session);
        let sql = "SELECT e.at FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' AND instr(n.body, ?2) > 0
                   AND e.at >= strftime('%Y-%m-%dT%H:%M:%fZ', ?3 - 3600, 'unixepoch') ORDER BY e.at LIMIT 1";
        let began: Option<String> = self
            .conn
            .prepare_cached(sql)?
            .query_row(params![node, format!(", {TELL}{number}\""), row.at], |r| r.get(0))
            .optional()?;
        let Some(began) = began else {
            return Ok(Stand::new("Working", "its agent has it, and nothing is written down yet"));
        };
        let known = row
            .ended
            .as_deref()
            .and_then(|ended| ended.split_once('\n'))
            .and_then(|(state, rest)| Some((state, rest.split_once('\n')?)));
        let stand = match known {
            Some((state, (ended, why))) => {
                let state = ["Answered", "Stopped"].into_iter().find(|one| *one == state).unwrap_or("Failed");
                Stand { ended: Some(ended.into()), ..Stand::new(state, why) }
            }
            None => self.turn(&node, &began, states)?,
        };
        Ok(Stand { began: Some(began), ..stand })
    }

    /// How the turn of a session stands that began at `began`, from what its transcript says.
    fn turn(&self, node: &str, began: &str, states: Option<&States>) -> Result<Stand> {
        let one = |sql: &str, params: &[&dyn rusqlite::ToSql]| {
            self.conn.prepare_cached(sql)?.query_row(params, |r| r.get::<_, Option<String>>(0))
        };
        let next = one(
            "SELECT min(e.at) FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' AND e.at > ?2",
            &[&node, &began],
        )?;
        let end = one("SELECT min(ended) FROM turn_time WHERE owner = ?1 AND exact AND ended >= ?2", &[&node, &began])?;
        let said = one(
            "SELECT max(e.at) FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'assistant' AND n.body <> '' AND e.at >= ?2 AND e.at < coalesce(?3, '~')",
            &[&node, &began, &next],
        )?;
        let time = |at: &Option<String>| at.as_deref().and_then(seconds);
        let ended = |state, why: &str, at: Option<String>| Ok(Stand { ended: at, ..Stand::new(state, why) });

        let bare = node.trim_start_matches("session:");
        let pause = turns::paused(&self.conn)?.remove(bare).filter(|pause| Some(pause.since) >= seconds(began));
        // A pause can also come from a later turn.
        if let Some(pause) =
            pause.filter(|pause| [&end, &next].into_iter().all(|at| time(at).is_none_or(|at| at + 2 >= pause.since)))
        {
            // All of that second, but nothing of what its person wrote then.
            let at = one(
                "SELECT min(strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch'), coalesce(?2, '~'))",
                &[&(pause.since + 1), &next],
            )?;
            return match pause.why {
                Why::Stopped => ended("Stopped", "its person stopped it", at),
                Why::Error => ended("Failed", "its turn ended with an error", at),
                Why::Credit => ended("Failed", "it ran out of credit", at),
            };
        }
        if end.is_some() {
            return ended("Answered", "", end);
        }
        let exact =
            self.conn.prepare_cached("SELECT 1 FROM turn_time WHERE owner = ?1 AND exact LIMIT 1")?.exists([node])?;
        if next.is_some() && !exact {
            return match said {
                Some(_) => ended("Answered", "", said),
                None => ended("Stopped", "its person went on with something else", next),
            };
        }
        let Some(states) = states else {
            return Ok(Stand::new("Working", "as far as known, because AgentMind does not run here"));
        };
        let state = states.open.get(node).map(String::as_str);
        let quiet = now() - time(&said).or(seconds(began)).unwrap_or_default();
        Ok(match state {
            Some("Needs you") => Stand::new("Needs its person", states.waits.get(node).cloned().unwrap_or_default()),
            Some("Working" | "Stopping") => Stand::new("Working", ""),
            None if self.silent(states, node)? => {
                Stand::new("Working", "as far as known, because its device or its agent cannot be asked now")
            }
            _ if quiet < if exact { SILENT } else { QUIET } => Stand::new("Working", ""),
            _ if said.is_some() => Stand { ended: said, ..Stand::new("Answered", "") },
            None if quiet >= SILENT => {
                Stand { ended: Some(began.into()), ..Stand::new("Failed", "its session ended without an answer") }
            }
            _ => Stand::new("Working", ""),
        })
    }

    /// Whether nobody can say now what a session does: its device is offline, or its agent does not answer.
    fn silent(&self, states: &States, node: &str) -> Result<bool> {
        let told = || -> Result<Option<Agent>> {
            let sql = "SELECT body FROM node WHERE id = ?1";
            let body: Option<String> = self.conn.prepare_cached(sql)?.query_row([node], |r| r.get(0)).optional()?;
            Ok(body.as_deref().and_then(told_agent))
        };
        let agent = match steps::transcript(&self.conn, node)?.0 {
            Some(path) => Some(Agent::of_source(&path)),
            None => told()?,
        };
        Ok(states.offline(node) || states.silent_there(node, agent))
    }

    /// What has to happen before a session begins with it.
    fn waits_for(&self, row: &Row, states: Option<&States>) -> Result<String> {
        let node = format!("session:{}", row.session);
        let Some(states) = states else {
            return Ok("AgentMind does not run here, so this can wait until it does".into());
        };
        if row.away && row.status != "there" {
            return Ok(if states.offline(&node) {
                "its device is offline. It goes there when that is back, for up to 7 days"
            } else {
                "it is on its way to its device"
            }
            .into());
        }
        if matches!(row.status.as_str(), "sending" | "given") {
            return Ok("its agent has it and has not begun".into());
        }
        if let Some(why) = self.held_back(&row.session)? {
            return Ok(why);
        }
        if let Some(why) = states.blocked.get(&node) {
            return Ok(why.clone());
        }
        let first = match states.open.get(&node).map(String::as_str) {
            Some("Needs you") => "it begins after its person has answered a question there",
            Some("Working" | "Stopping") => "it begins after the turn that runs",
            Some(_) => "it begins now",
            None if self.silent(states, &node)? => "its device or its agent cannot be asked now",
            None => "AgentMind starts the finished session again for it",
        };
        Ok(if row.ahead > 0 {
            format!("{first}, and after {} before it in the queue", row.ahead)
        } else {
            first.into()
        })
    }

    /// How far a piece of work is, and what came of it.
    pub(super) fn tell(&self, number: i64, me: &str, program: &str) -> Result<String> {
        let Some(row) = self.told_row(number)? else {
            let known = "SELECT 1 FROM sqlite_sequence WHERE name = 'follow_up' AND seq >= ?1 AND NOT EXISTS (SELECT 1 FROM follow_up WHERE id = ?1)";
            let known =
                self.conn.table_exists(None, "follow_up")? && self.conn.prepare_cached(known)?.exists([number])?;
            let removed =
                "Removed: a person took it out of the queue before its session began with it. Nothing was done.";
            return Ok(if known {
                removed.into()
            } else {
                format!("There is no {TELL}{number}. `{program} read <session>` shows what you told a session last.")
            });
        };
        let states = self.states()?;
        let stand = self.stand(number, &row, states.as_ref())?;
        // It says the same without the note, for an agent whose sandbox lets it only read.
        let _ = self.note_end(&row, &stand);
        if stand.over() {
            // Nobody has to tell it what it reads here.
            let known = "UPDATE follow_up SET back = NULL WHERE id = ?1 AND told = 'session:' || ?2";
            let _ = self.conn.execute(known, params![number, me]);
        }
        self.became(number, &row, &stand, RESULT, program)
    }

    fn became(&self, number: i64, row: &Row, stand: &Stand, most: (usize, usize), program: &str) -> Result<String> {
        let node = format!("session:{}", row.session);
        let title = self.about(&node)?.map_or(String::new(), |(_, title, _)| title);
        let mut out = format!("session: {}\ntitle: {}\nstate: {}\n", line(&node, 120), line(&title, 120), stand.says());
        if let Some(began) = &stand.began {
            out += &format!("began: {}\n", ago(began));
        }
        if let (Some(began), Some(ended)) = (&stand.began, &stand.ended) {
            out += &format!("ended: {}\n", ago(ended));
            let said = "SELECT n.body FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'assistant' AND n.body <> '' AND e.at BETWEEN ?2 AND ?3 ORDER BY e.at DESC, n.rowid DESC LIMIT 1";
            let said: Option<String> =
                self.conn.prepare_cached(said)?.query_row([&node, began, ended], |r| r.get(0)).optional()?;
            out += &match said {
                Some(said) => format!("it said last:\n{}\n", short(&said, most)),
                None => "it said nothing\n".into(),
            };
            for (what, rel) in [("commits", "committed"), ("files changed", "edited")] {
                out += &self
                    .since(&node, rel, (began, ended), 20)?
                    .map_or(String::new(), |all| format!("{what} meanwhile: {all}\n"));
            }
            let others = "SELECT 1 FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' AND e.at > ?2 AND e.at < ?3 LIMIT 1";
            if self.conn.prepare_cached(others)?.exists([&node, began, ended])? {
                out += "somebody else wrote to it before it was done, so not all of this has to be about your work\n";
            }
        }
        let next = match stand.state {
            "Answered" => "It is over. For more work, tell again and name this one.",
            "Waiting" | "Working" => "Go on with your own work, and look again only when you need the answer.",
            "Needs its person" => "Only its person can answer that. Tell your own person.",
            _ => "Nothing of it goes on by itself. Tell your person before you tell it again.",
        };
        Ok(format!("## {TELL}{number}\n{}\n{next}{}", quote(&out), self.without_credit(row, program)?))
    }

    /// Where to look while a session has no credit for an answer. Empty when it has.
    fn without_credit(&self, row: &Row, program: &str) -> Result<String> {
        let paused = turns::paused(&self.conn)?.remove(&row.session);
        Ok(match paused.filter(|pause| pause.why == Why::Credit && !pause.over) {
            Some(_) => {
                format!(" What it knew before it ran out of credit is free: `{program} read session:{}`.", row.session)
            }
            None => String::new(),
        })
    }

    /// Whether a session here still hears by itself what comes of work that it gave.
    pub fn awaits(&self, session: &str) -> Result<bool> {
        let sql = "SELECT 1 FROM follow_up WHERE back = 1 AND told = 'session:' || ?1 AND at > unixepoch() - ?2 * 3600";
        Ok(self.conn.table_exists(None, "follow_up")?
            && self.conn.prepare_cached(sql)?.exists(params![session, PATIENCE])?)
    }

    /// What the sessions here can hear now of the work that they gave: those that are open and have nothing to do, so it
    /// disturbs no turn and starts no session that its person closed. Whoever tells them takes away `back`.
    pub fn reports(&self, program: &str) -> Result<Vec<Report>> {
        let sql = "SELECT id, substr(told, 9) FROM follow_up WHERE back = 1 AND told LIKE 'session:%' AND at > unixepoch() - 7 * 86400";
        let waits: Vec<(i64, String)> =
            self.conn.prepare_cached(sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
        let Some(states) = (if waits.is_empty() { None } else { self.states()? }) else { return Ok(Vec::new()) };
        let mut reports = Vec::new();
        for (number, to) in waits {
            if states.open.get(&format!("session:{to}")).map(String::as_str) != Some("Ready") {
                continue;
            }
            let Some(row) = self.told_row(number)? else { continue };
            let stand = self.stand(number, &row, Some(&states))?;
            let begins = if stand.over() {
                format!("{TELL}{number} is over: {}.", stand.state)
            } else if row.at < now() - PATIENCE * 3600 {
                format!("{TELL}{number} is not over after {PATIENCE} hours, and you hear no more of it by itself.")
            } else {
                continue;
            };
            let node = format!("session:{}", row.session);
            let title = self.about(&node)?.map_or(String::new(), |(_, title, _)| title);
            let became = self.became(number, &row, &stand, HEARD, program)?;
            let says = format!("{begins}\n\n{QUOTES}\n\n{became}\nAll that it said: `{program} read {TELL}{number}`.");
            reports.push(Report { number, to, from: format!("{} ({node})", line(&title, 80)), says });
        }
        Ok(reports)
    }

    /// What a session that looks at another one gave it last, as a sentence.
    pub(super) fn told_last(&self, session: &str, me: &str, program: &str) -> Result<String> {
        let last = "SELECT id FROM follow_up WHERE session = ?1 AND told = 'session:' || ?2 AND sender IS NULL AND again IS NULL ORDER BY id DESC LIMIT 1";
        if me.is_empty() || !self.conn.table_exists(None, "follow_up")? {
            return Ok(String::new());
        }
        let number: Option<i64> = self.conn.prepare_cached(last)?.query_row([session, me], |r| r.get(0)).optional()?;
        let Some((number, row)) = number.map(|number| self.told_row(number).map(|row| (number, row))).transpose()?
        else {
            return Ok(String::new());
        };
        let Some(row) = row else { return Ok(String::new()) };
        let stand = self.stand(number, &row, self.states()?.as_ref())?;
        Ok(format!("You told it {TELL}{number}. {}. More: `{program} read {TELL}{number}`.\n", stand.state))
    }

    /// What happens next with a piece of work that was just given, for the agent that gave it.
    pub fn tell_begins(&self, number: i64, program: &str) -> Result<String> {
        let Some(row) = self.told_row(number)? else { return Ok(String::new()) };
        let says = self.stand(number, &row, self.states()?.as_ref())?.says();
        let back = self.conn.prepare_cached("SELECT 1 FROM follow_up WHERE id = ?1 AND back = 1")?.exists([number])?;
        let next = if back {
            format!(
                "You hear by itself what came of it, as a message, when you have nothing else to do and AgentMind runs. So do not wait or look for it: go on, or end your turn. After {PATIENCE} hours you hear how far it is."
            )
        } else {
            format!(
                "Nothing comes back by itself. When you need its answer, look once: `{program} read {TELL}{number}`."
            )
        };
        Ok(format!("This is {TELL}{number}. {says}.\n{next}{}", self.without_credit(&row, program)?))
    }

    /// Notes how each piece of work ended, while that can still be known: a stop is forgotten when its session goes on.
    pub fn note_ends(&self) -> Result<()> {
        // The first try gave it its number.
        let sql = "WITH RECURSIVE up(id, first) AS (
                     SELECT id, id FROM follow_up WHERE status = 'sent' AND told IS NOT NULL AND told NOT LIKE 'tell:%' AND sender IS NULL AND ended IS NULL AND at > unixepoch() - 7 * 86400
                     UNION SELECT up.id, f.again FROM up JOIN follow_up f ON f.id = up.first WHERE f.again IS NOT NULL)
                   SELECT min(first) FROM up GROUP BY id";
        let open = self.conn.prepare_cached(sql)?.query_map([], |r| r.get(0))?.collect::<Result<Vec<i64>>>()?;
        let states = if open.is_empty() { None } else { self.states()? };
        for number in open {
            if let Some(row) = self.told_row(number)? {
                self.note_end(&row, &self.stand(number, &row, states.as_ref())?)?;
            }
        }
        Ok(())
    }

    fn note_end(&self, row: &Row, stand: &Stand) -> Result<()> {
        if let Some(ended) = stand.ended.as_ref().filter(|_| stand.over() && row.ended.is_none()) {
            let note = format!("{}\n{ended}\n{}", stand.state, stand.why);
            self.conn
                .prepare_cached("UPDATE follow_up SET ended = ?2 WHERE id = ?1 AND ended IS NULL")?
                .execute(params![row.id, note])?;
        }
        Ok(())
    }

    /// Why a finished session can never go on, so that work for it would only wait and fail.
    pub fn never_goes_on(&self, node: &str) -> Result<Option<String>> {
        Ok(self
            .states()?
            .filter(|states| !states.open.contains_key(node))
            .and_then(|mut states| states.blocked.remove(node)))
    }
}

/// The number of a piece of work, when that is what an agent names.
pub(super) fn number(text: &str) -> Option<i64> {
    text.trim().strip_prefix(TELL)?.parse().ok()
}
