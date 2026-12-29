//! Work that one agent session gave another one with `tell`. It is the follow-up in the queue of that session, and
//! `tell:<its number>` in the line above its words finds it again in the conversation, on whatever device that is.

use super::facts::{ago, short};
use super::find::States;
use super::{Store, line, quote};
use crate::ingest::Agent;
use crate::live::{now, seconds};
use crate::mcp::QUOTES;
use crate::secrets::clean;
use crate::steps;
use crate::team::{Mark, NOT_TYPED, Way, told_agent};
use crate::turns::{self, Why};
use rusqlite::{OptionalExtension, Result, params};

pub const TELL: &str = "tell:";

/// Why nobody but its person can give a session work. A piece of work that ended so was refused, and did not fail.
pub const KEPT: &str = "This session works without checks, so only its person and their control room can write to it.";
pub const REFUSED: &str = "Only the person at that computer can go on with this session.";

/// How long a session that is free says nothing until its last words count as its answer: in seconds, when its agent
/// does not write down the end of a turn, and when it does or nobody knows whether it works.
const QUIET: i64 = 10;
const SILENT: i64 = 120;
/// In characters and lines: for a session that looks, and for one that hears it by itself.
const RESULT: (usize, usize) = (8000, 200);
const HEARD: (usize, usize) = (2000, 60);
/// In hours. After these a session hears how far its work is, also when that is not over.
const PATIENCE: i64 = 12;

pub struct Report {
    pub number: i64,
    /// As in `tell:42`.
    pub key: String,
    pub mark: String,
    /// The agent's own id of the session that hears it.
    pub to: String,
    /// As `team::teller` reads it.
    pub from: String,
    pub says: String,
}

/// What a session did in the time of the work that it got.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Done {
    /// In seconds since 1970.
    pub at: i64,
    /// Its last words, without secrets. Can be empty.
    pub said: String,
    /// The latest first.
    pub commits: Vec<String>,
    pub files: Vec<String>,
}

pub(super) fn goes_on(state: &str) -> bool {
    matches!(state, "Waiting" | "Taken" | "Working" | "Needs its person")
}

pub(super) fn refuses(why: &str) -> bool {
    why.ends_with(KEPT) || why.ends_with(REFUSED)
}

struct Stand {
    /// One of "Waiting", "Taken", "Working", "Needs its person", "Answered", "Stopped", "Failed", "Refused" and "Removed".
    state: &'static str,
    /// As the rest of a sentence. Can be empty.
    why: String,
    began: Option<String>,
    ended: Option<String>,
}

impl Stand {
    fn new(state: &'static str, why: impl Into<String>) -> Self {
        Self { state, why: why.into(), began: None, ended: None }
    }

    fn over(&self) -> bool {
        !goes_on(self.state)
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
    away: bool,
    at: i64,
    ended: Option<String>,
    ahead: i64,
    /// By which its message is found in the conversation.
    mark: String,
    /// It went into the running turn.
    now: bool,
}

impl Store {
    /// `number` is that of the work or of one message in it. The one that its person sent again stands for the one that
    /// failed, and what the session that gave it wrote last goes on with it.
    fn told_row(&self, number: i64) -> Result<Option<Row>> {
        self.row(
            "WITH RECURSIVE tries(id) AS (SELECT ?1 UNION SELECT id FROM follow_up WHERE thread = 'tell:' || ?1 AND mark LIKE 'goes on with %'
               UNION SELECT f.id FROM follow_up f JOIN tries ON f.again = tries.id)
             SELECT max(f.id) FROM follow_up f JOIN tries USING (id) WHERE told IS NOT NULL AND sender IS NULL
               AND (mark IS NULL OR mark LIKE '%tell:%' AND mark NOT LIKE 'answers %')",
            &number,
        )
        // One that was sent again by an AgentMind that kept no marks.
        .map(|row| row.map(|row| Row { mark: if row.mark.is_empty() { format!("{TELL}{number}") } else { row.mark }, ..row }))
    }

    fn row(&self, id: &str, of: &dyn rusqlite::ToSql) -> Result<Option<Row>> {
        if !self.conn.table_exists(None, "follow_up")? {
            return Ok(None);
        }
        let sql = format!(
            "SELECT session, status, computer IS NOT NULL, coalesce(at, 0), ended, (SELECT count(*) FROM follow_up o WHERE o.session = f.session
               AND o.status IN ('waiting', 'sending', 'given', 'there') AND coalesce(o.place, o.id) < coalesce(f.place, f.id)), id, coalesce(mark, ''), now = 1
             FROM follow_up f WHERE id = ({id})"
        );
        let row = |r: &rusqlite::Row| {
            Ok(Row {
                id: r.get(6)?,
                session: r.get(0)?,
                status: r.get(1)?,
                away: r.get(2)?,
                at: r.get(3)?,
                ended: r.get(4)?,
                ahead: r.get(5)?,
                mark: r.get(7)?,
                now: r.get::<_, Option<bool>>(8)? == Some(true),
            })
        };
        self.conn.prepare_cached(&sql)?.query_row([of], row).optional()
    }

    fn work_row(&self, key: &str) -> Result<Option<Row>> {
        match number(key) {
            Some(number) => self.told_row(number),
            // It began on another device.
            None => self.row(
                "SELECT max(id) FROM follow_up WHERE thread = ?1 AND mark NOT LIKE 'answers %' AND mark NOT LIKE 'end of %'",
                &key,
            ),
        }
    }

    /// What `stand` says, and when it was over in seconds since 1970.
    pub(super) fn work_state(&self, key: &str) -> Result<(&'static str, String, Option<i64>)> {
        let Some(row) = self.work_row(key)? else { return Ok(("Removed", String::new(), None)) };
        let stand = self.stand(&row, self.states()?.as_ref())?;
        let ended = stand.ended.as_deref().and_then(seconds).filter(|_| stand.over());
        Ok((stand.state, stand.why, ended))
    }

    /// None while it goes on.
    pub(super) fn work_done(&self, key: &str) -> Result<Option<Done>> {
        let Some(row) = self.work_row(key)? else { return Ok(None) };
        let stand = self.stand(&row, self.states()?.as_ref())?;
        let Some((began, ended)) = stand.began.as_deref().zip(stand.ended.as_deref()).filter(|_| stand.over()) else {
            return Ok(None);
        };
        let node = format!("session:{}", row.session);
        let since = |rel| self.names_since(&node, rel, (began, ended));
        Ok(Some(Done {
            at: seconds(ended).unwrap_or_default(),
            said: clean(self.said_last(&node, (began, ended))?.unwrap_or_default().trim()),
            commits: since("committed")?,
            files: since("edited")?,
        }))
    }

    fn said_last(&self, node: &str, (began, ended): (&str, &str)) -> Result<Option<String>> {
        let sql = "SELECT n.body FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'assistant' AND n.body <> '' AND e.at BETWEEN ?2 AND ?3 ORDER BY e.at DESC, n.rowid DESC LIMIT 1";
        self.conn.prepare_cached(sql)?.query_row([node, began, ended], |r| r.get(0)).optional()
    }

    fn stand(&self, row: &Row, states: Option<&States>) -> Result<Stand> {
        if let Some(why) = row.status.strip_prefix("failed: ") {
            return Ok(Stand::new(if refuses(why) { "Refused" } else { "Failed" }, why));
        }
        let taken = !row.away && matches!(row.status.as_str(), "sending" | "given");
        if taken || row.status == "there" && row.now {
            return Ok(Stand::new("Taken", "its agent has it and has not begun"));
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
            .query_row(params![node, format!(", {}\"", row.mark), row.at], |r| r.get(0))
            .optional()?;
        let Some(began) = began else {
            return Ok(Stand::new("Taken", "its agent has it, and nothing is written down yet"));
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

    /// From what the transcript says of the turn that began at `began`.
    fn turn(&self, node: &str, began: &str, states: Option<&States>) -> Result<Stand> {
        let one = |sql: &str, params: &[&dyn rusqlite::ToSql]| {
            self.conn.prepare_cached(sql)?.query_row(params, |r| r.get::<_, Option<String>>(0))
        };
        // What another agent wrote goes into a running turn too, so before the first answer it ends nothing.
        let next = one(
            "SELECT min(e.at) FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' AND e.at > ?2
               AND (substr(n.body, 1, length(?3)) <> ?3 OR EXISTS (SELECT 1 FROM edge a JOIN node s ON s.id = a.src
                 WHERE a.dst = ?1 AND a.rel = 'said_in' AND s.label = 'assistant' AND s.body <> '' AND a.at >= ?2 AND a.at < e.at))",
            &[&node, &began, &NOT_TYPED],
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
        if let Some(why) = self.held_back(&row.session)? {
            return Ok(why);
        }
        if let Some(why) = states.blocked.get(&node) {
            return Ok(why.clone());
        }
        let first = match states.open.get(&node).map(String::as_str) {
            Some("Needs you") => "it begins after its person has answered a question there",
            Some("Working") => {
                "its agent reads it after its present step, or where it cannot, after the turn that runs"
            }
            Some("Stopping") => "it begins after the turn that runs",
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
        let stand = self.stand(&row, states.as_ref())?;
        // It says the same without the note, for an agent whose sandbox lets it only read.
        let _ = self.note_end(&row, &stand);
        if stand.over() {
            // Nobody has to tell it what it reads here.
            let known = "UPDATE follow_up SET back = NULL WHERE (id = ?1 OR thread = 'tell:' || ?1) AND back = 1 AND told = 'session:' || ?2";
            let _ = self.conn.execute(known, params![number, me]);
        }
        self.became(&format!("{TELL}{number}"), &row, &stand, true, program)
    }

    /// `whole` for a session that looks, else for one that hears it by itself.
    fn became(&self, key: &str, row: &Row, stand: &Stand, whole: bool, program: &str) -> Result<String> {
        let node = format!("session:{}", row.session);
        let title = self.about(&node)?.map_or(String::new(), |(_, title, _)| title);
        let mut out = format!("session: {}\ntitle: {}\nstate: {}\n", line(&node, 120), line(&title, 120), stand.says());
        if let Some(began) = &stand.began {
            out += &format!("began: {}\n", ago(began));
        }
        if let (Some(began), Some(ended)) = (&stand.began, &stand.ended) {
            out += &format!("ended: {}\n", ago(ended));
            out += &match self.said_last(&node, (began, ended))? {
                Some(said) => format!("it said last:\n{}\n", short(&said, if whole { RESULT } else { HEARD })),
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
        if let Some(one) = self.exchange(key)?.filter(|one| whole && one.said.len() > 1) {
            out += &format!("what the two said about it:\n{}", self.said(&one));
        }
        let next = match stand.state {
            "Answered" => format!(
                "Its turn is over. To ask back or answer it: `{program} reply {key} \"<words>\"`. Send no thanks."
            ),
            "Waiting" | "Taken" | "Working" => {
                "Go on with your own work, and look again only when you need the answer.".into()
            }
            "Needs its person" => "Only its person can answer that. Tell your own person.".into(),
            _ => "Nothing of it goes on by itself. Tell your person before you tell it again.".into(),
        };
        Ok(format!("## {key}\n{}\n{next}{}", quote(&out), self.without_credit(row, program)?))
    }

    fn without_credit(&self, row: &Row, program: &str) -> Result<String> {
        let paused = turns::paused(&self.conn)?.remove(&row.session);
        Ok(match paused.filter(|pause| pause.why == Why::Credit && !pause.over) {
            Some(_) => {
                format!(" What it knew before it ran out of credit is free: `{program} read session:{}`.", row.session)
            }
            None => String::new(),
        })
    }

    /// Whether a session here still hears by itself what comes of work that it gave, or the answer to its question.
    pub fn awaits(&self, session: &str) -> Result<bool> {
        let sql = "SELECT 1 FROM follow_up f WHERE told = 'session:' || ?1 AND at > unixepoch() - ?2 * 3600 AND (back = 1
                     OR NOT EXISTS (SELECT 1 FROM meta WHERE key = 'ended ' || f.thread) AND mark LIKE 'ask:%' AND status NOT LIKE 'failed%' AND NOT EXISTS (SELECT 1 FROM follow_up a WHERE a.thread = f.thread AND a.mark LIKE 'answers %'))";
        Ok(self.conn.table_exists(None, "follow_up")?
            && self.conn.prepare_cached(sql)?.exists(params![session, PATIENCE])?)
    }

    /// What the sessions here can hear now of the work that they gave: those that are open, also in the middle of a turn.
    /// It starts no session that its person closed. Whoever tells them takes away `back`.
    pub fn reports(&self, program: &str) -> Result<Vec<Report>> {
        let sql = "SELECT id, substr(told, 9), coalesce(thread, 'tell:' || id) FROM follow_up WHERE back = 1 AND told LIKE 'session:%' AND at > unixepoch() - 7 * 86400";
        let waits: Vec<(i64, String, String)> = self
            .conn
            .prepare_cached(sql)?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_>>()?;
        let Some(states) = (if waits.is_empty() { None } else { self.states()? }) else { return Ok(Vec::new()) };
        let mut reports = Vec::new();
        for (number, to, key) in waits {
            let state = states.open.get(&format!("session:{to}")).map(String::as_str);
            if !matches!(state, Some("Ready" | "Working" | "Needs you")) {
                continue;
            }
            let Some(row) = self.told_row(number)? else { continue };
            let stand = self.stand(&row, Some(&states))?;
            let begins = if stand.over() {
                format!("{key} is over: {}.", stand.state)
            } else if row.at < now() - PATIENCE * 3600 {
                format!("{key} is not over after {PATIENCE} hours, and you hear no more of it by itself.")
            } else {
                continue;
            };
            let node = format!("session:{}", row.session);
            let title = self.about(&node)?.map_or(String::new(), |(_, title, _)| title);
            let became = self.became(&key, &row, &stand, false, program)?;
            let says = format!("{begins}\n\n{QUOTES}\n\n{became}\nAll that it said: `{program} read {key}`.");
            let mark = Mark::write(Way::Ends, &key, &number.to_string());
            reports.push(Report {
                number,
                to,
                from: format!("{} ({node}), {mark}", line(&title, 80)),
                says,
                key,
                mark,
            });
        }
        Ok(reports)
    }

    pub(super) fn told_last(&self, session: &str, me: &str, program: &str) -> Result<String> {
        let last = "SELECT id FROM follow_up WHERE session = ?1 AND told = 'session:' || ?2 AND sender IS NULL AND again IS NULL AND (mark IS NULL OR mark LIKE 'tell:%') ORDER BY id DESC LIMIT 1";
        if me.is_empty() || !self.conn.table_exists(None, "follow_up")? {
            return Ok(String::new());
        }
        let number: Option<i64> = self.conn.prepare_cached(last)?.query_row([session, me], |r| r.get(0)).optional()?;
        let Some(number) = number else { return Ok(String::new()) };
        let Some(row) = self.told_row(number)? else { return Ok(String::new()) };
        let stand = self.stand(&row, self.states()?.as_ref())?;
        Ok(format!("You told it {TELL}{number}. {}. More: `{program} read {TELL}{number}`.\n", stand.state))
    }

    pub fn tell_begins(&self, number: i64, program: &str) -> Result<String> {
        let Some(row) = self.told_row(number)? else { return Ok(String::new()) };
        let says = self.stand(&row, self.states()?.as_ref())?.says();
        let back = self.conn.prepare_cached("SELECT 1 FROM follow_up WHERE id = ?1 AND back = 1")?.exists([number])?;
        let next = if back {
            format!(
                "You hear by itself what came of it, as a message, also in the middle of a turn, while AgentMind runs. So do not wait or look for it: go on, or end your turn. After {PATIENCE} hours you hear how far it is."
            )
        } else {
            format!(
                "Nothing of its end comes back by itself. When you need it, look once: `{program} read {TELL}{number}`."
            )
        };
        Ok(format!("This is {TELL}{number}. {says}.\n{next}{}", self.without_credit(&row, program)?))
    }

    /// While that can still be known: a stop is forgotten when its session goes on.
    pub fn note_ends(&self) -> Result<()> {
        // The first try gave it its number.
        let sql = "WITH RECURSIVE up(id, first) AS (
                     SELECT id, id FROM follow_up WHERE status = 'sent' AND told IS NOT NULL AND told NOT LIKE 'tell:%' AND (mark IS NULL OR mark LIKE '%tell:%' AND mark NOT LIKE 'answers %') AND sender IS NULL AND ended IS NULL AND at > unixepoch() - 7 * 86400
                     UNION SELECT up.id, f.again FROM up JOIN follow_up f ON f.id = up.first WHERE f.again IS NOT NULL)
                   SELECT min(first) FROM up GROUP BY id";
        let open = self.conn.prepare_cached(sql)?.query_map([], |r| r.get(0))?.collect::<Result<Vec<i64>>>()?;
        let states = if open.is_empty() { None } else { self.states()? };
        for number in open {
            if let Some(row) = self.told_row(number)? {
                self.note_end(&row, &self.stand(&row, states.as_ref())?)?;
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

    /// Whether a question can go to a session itself: it is open, and nothing keeps it from its next step.
    pub fn takes_questions(&self, node: &str) -> Result<bool> {
        let states = self.states()?;
        let state = states.as_ref().and_then(|states| states.open.get(node)).map(String::as_str);
        Ok(matches!(state, Some("Ready" | "Working" | "Needs you")))
    }

    /// Whether a turn of it runs, here or on another device, as far as that is known.
    pub fn works(&self, node: &str) -> Result<bool> {
        let states = self.states()?;
        let state = states.as_ref().and_then(|states| states.open.get(node)).map(String::as_str);
        Ok(matches!(state, Some("Working" | "Needs you" | "Stopping")))
    }

    /// False only when the engine knows the open sessions and this one, of this computer, is none of them.
    pub(crate) fn may_be_open(&self, session: &str) -> Result<bool> {
        Ok(self.states()?.is_none_or(|states| states.open.contains_key(&format!("session:{session}"))))
    }

    /// Why a finished session can never go on, so that work for it would only wait and fail.
    pub fn never_goes_on(&self, node: &str) -> Result<Option<String>> {
        Ok(self
            .states()?
            .filter(|states| !states.open.contains_key(node))
            .and_then(|mut states| states.blocked.remove(node)))
    }
}

pub(super) fn number(text: &str) -> Option<i64> {
    text.trim().strip_prefix(TELL)?.parse().ok()
}
