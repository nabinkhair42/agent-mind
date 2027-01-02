//! Work that one agent session gave another one with `tell`. It is the follow-up in the queue of that session, and
//! `tell:<its number>` in the line above its words finds it again in the conversation, on whatever device that is.

use super::facts::{ago, short};
use super::find::States;
use super::{Store, clip, line, quote};
use crate::background::{State, Tasks};
use crate::ingest::Agent;
use crate::live::{now, seconds};
use crate::secrets::clean;
use crate::steps;
use crate::team::{BELOW, FOR_AGENT, Mark, NOT_TYPED, Way, told_agent};
use crate::turns::{self, Why};
use rusqlite::{Connection, OptionalExtension, Result, params};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

pub const TELL: &str = "tell:";

/// A piece of work that ended with one of these was refused, and did not fail. `KEPT` is what a session without checks
/// said until issue 139: rows from before it, and a device with AgentMind 0.9.1, still have it.
pub const KEPT: &str =
    "This session works without checks, so it takes work only from its person and their control room.";
pub const REFUSED: &str = "Only the person at that computer can go on with this session.";

/// How long a session that is free says nothing until its last words count as its answer: in seconds, when its agent
/// does not write down the end of a turn, and when it does or nobody knows whether it works.
const QUIET: i64 = 10;
const SILENT: i64 = 120;
/// In characters and lines, for the last words.
const RESULT: (usize, usize) = (8000, 200);
/// In hours. After these a session hears how far its work is, also when that is not over.
const PATIENCE: i64 = 12;
/// Where nothing says that a turn is over, only the time without a sign does.
const SEEMS: &str = "it seems done: its agent writes down no end, and nothing came for a while";

/// Whether the message at `e.at` is one that AgentMind put into the running turn of the session `e.dst`. An agent reads such
/// words between two of its own steps and goes on with the same work, so they neither begin a turn nor end one (issue 116).
/// `follow_up.now` says that they went into a running turn, here or on the device that has the session, and only
/// `claim_now` sets it, so it holds for every agent.
///
/// `arrived` is the time of the very row in which the agent wrote them down, and is known only once the reader has found
/// those words again in the transcript. That can be a second after the row itself, and the fault showed in exactly that
/// second, so until then the moment in which AgentMind handed them over stands: every agent writes them down at once.
const JOINED: &str = "SELECT 1 FROM follow_up j WHERE j.session = substr(e.dst, 9) AND j.now = 1
     AND (j.arrived = e.at OR j.arrived IS NULL AND unixepoch(e.at) BETWEEN j.claimed_at - 2 AND j.claimed_at + 120)";

/// The message with which the last turn of a session here began, and when, in seconds since 1970. One that went into a
/// running turn began none, unless that turn was over before the agent read it. Needs the table `follow_up`.
pub fn began_last(conn: &Connection, session: &str) -> Result<Option<(String, i64)>> {
    conn.prepare_cached(&format!(
        "SELECT n.body, unixepoch(e.at) FROM edge e JOIN node n ON n.id = e.src
         WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' AND n.label = 'user' AND (NOT EXISTS ({JOINED})
           OR EXISTS (SELECT 1 FROM turn_time t WHERE t.owner = e.dst AND t.exact AND t.ended < e.at AND t.ended > coalesce(
             (SELECT max(b.at) FROM edge b JOIN node m ON m.id = b.src WHERE b.dst = e.dst AND b.rel = 'said_in' AND m.label = 'user' AND b.at < e.at), '')))
         ORDER BY e.at DESC, n.rowid DESC LIMIT 1"
    ))?
    .query_row([session], |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or_default())))
    .optional()
}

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
    /// That it needs its person, and why: then it is no end, and `back` stays.
    pub needs: Option<String>,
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
    /// As in `tell:42`.
    thread: String,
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
               AND o.status IN ('waiting', 'sending', 'given', 'there') AND coalesce(o.place, o.id) < coalesce(f.place, f.id)), id, coalesce(mark, ''), now = 1,
               coalesce(thread, 'tell:' || id)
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
                thread: r.get(9)?,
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
        let node = format!("session:{}", row.session);
        let works = states.and_then(|states| states.open.get(&node)).is_some_and(|state| state == "Working");
        // Its agent goes on with the same work, and takes these words at its next step.
        if row.status != "sent" && works && row.mark.starts_with("goes on with ") {
            return Ok(Stand::new("Working", "it reads your words after its present step"));
        }
        if row.status != "sent" {
            return Ok(Stand::new("Waiting", self.waits_for(row, states)?));
        }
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
            None => self.turn(row, &node, &began, states)?,
        };
        Ok(Stand { began: Some(began), ..stand })
    }

    /// From what the transcript says of the turn that began at `began`.
    fn turn(&self, row: &Row, node: &str, began: &str, states: Option<&States>) -> Result<Stand> {
        let one = |sql: &str, params: &[&dyn rusqlite::ToSql]| {
            self.conn.prepare_cached(sql)?.query_row(params, |r| r.get::<_, Option<String>>(0))
        };
        // What another agent wrote goes into a running turn too, so before the first answer it ends nothing, and what
        // AgentMind itself put into the running turn ends nothing at all (`JOINED`). Nor does the "Continue" with which it
        // goes on by itself after a cut-off (`cut_off::continues`), here or on the device that has the session.
        let goes_on = format!("{BELOW}Continue");
        let next = one(
            &format!(
                "SELECT min(e.at) FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' AND e.at > ?2
                   AND NOT EXISTS ({JOINED})
                   AND (substr(n.body, 1, length(?3)) <> ?3 OR EXISTS (SELECT 1 FROM edge a JOIN node s ON s.id = a.src
                     WHERE a.dst = ?1 AND a.rel = 'said_in' AND s.label = 'assistant' AND s.body <> '' AND a.at >= ?2 AND a.at < e.at)
                     AND NOT (substr(n.body, -length(?4)) = ?4 OR instr(n.body, ?4 || ?5) > 0))"
            ),
            &[&node, &began, &NOT_TYPED, &goes_on, &FOR_AGENT],
        )?;
        // The last one before somebody else wrote: a command in the background that ends begins another turn.
        let end = one(
            "SELECT max(ended) FROM turn_time WHERE owner = ?1 AND exact AND ended >= ?2 AND ended < coalesce(?3, '~')",
            &[&node, &began, &next],
        )?;
        // The device that has the session says only the last one.
        let there = states.and_then(|states| states.ended.get(node));
        let end = end.max(
            there.filter(|at| at.as_str() >= began && next.as_deref().is_none_or(|next| at.as_str() < next)).cloned(),
        );
        let said = one(
            "SELECT max(e.at) FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'assistant' AND n.body <> '' AND e.at >= ?2 AND e.at < coalesce(?3, '~')",
            &[&node, &began, &next],
        )?;
        let time = |at: &Option<String>| at.as_deref().and_then(seconds);
        let ended = |state, why: &str, at: Option<String>| Ok(Stand { ended: at, ..Stand::new(state, why) });

        let bare = node.trim_start_matches("session:");
        let theirs = states.and_then(|states| states.paused.get(node)).and_then(|(why, since, said)| {
            Some(turns::Pause { why: Why::named(why)?, until: None, since: *since, over: false, said: said.clone() })
        });
        let pause =
            turns::paused(&self.conn)?.remove(bare).or(theirs).filter(|pause| Some(pause.since) >= seconds(began));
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
                Why::Error => ended("Failed", pause.said.as_deref().unwrap_or("its turn ended with an error"), at),
                Why::Credit => ended("Failed", "it ran out of credit", at),
            };
        }
        let busy = match states.filter(|_| next.is_none()) {
            Some(states) => self.busy(row, node, began, states)?,
            None => None,
        };
        if end.is_some() && busy.is_none() {
            return ended("Answered", "", end);
        }
        let exact = there.is_some()
            || self
                .conn
                .prepare_cached("SELECT 1 FROM turn_time WHERE owner = ?1 AND exact LIMIT 1")?
                .exists([node])?;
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
            _ if busy.is_some() => Stand::new("Working", busy.unwrap_or_default()),
            None if self.silent(states, node)? => {
                Stand::new("Working", "as far as known, because its device or its agent cannot be asked now")
            }
            _ if quiet < if exact { SILENT } else { QUIET } || self.unread(node)? => Stand::new("Working", ""),
            _ if said.is_some() => Stand { ended: said, ..Stand::new("Answered", SEEMS) },
            None if quiet >= SILENT => {
                Stand { ended: Some(began.into()), ..Stand::new("Failed", "its session ended without an answer") }
            }
            _ => Stand::new("Working", ""),
        })
    }

    /// Why the work goes on after its agent ended a turn, or while it seems to rest: what it began in the background
    /// still runs, or words of the same work wait in its queue.
    fn busy(&self, row: &Row, node: &str, began: &str, states: &States) -> Result<Option<&'static str>> {
        let Some(state) = states.open.get(node) else { return Ok(None) };
        if matches!(state.as_str(), "Working" | "Stopping" | "Needs you") {
            return Ok(Some(""));
        }
        let queued = "SELECT 1 FROM follow_up WHERE session = ?1 AND (thread = ?2 OR mark LIKE '%continues') AND id <> ?3 AND status IN ('waiting', 'sending', 'given', 'there')";
        if self.conn.prepare_cached(queued)?.exists(params![row.session, row.thread, row.id])? {
            return Ok(Some("more words of this work wait in its queue"));
        }
        let Some(path) = steps::transcript(&self.conn, node)?.0 else { return Ok(None) };
        let since = seconds(began).unwrap_or_default();
        Ok(behind(node, Path::new(&path), since).then_some("what it began in the background still runs"))
    }

    /// The transcript grew since the reader last took it in. A session rests as soon as its turn ends, and its last
    /// words are written down in that moment, so until they are read the words before them would look like its answer.
    fn unread(&self, node: &str) -> Result<bool> {
        let Some(path) = steps::transcript(&self.conn, node)?.0 else { return Ok(false) };
        let sql = "SELECT size FROM source WHERE path = ?1";
        let read: Option<i64> = self.conn.prepare_cached(sql)?.query_row([&path], |r| r.get(0)).optional()?;
        let now = std::fs::metadata(&path).map(|file| file.len());
        Ok(matches!((read, now), (Some(read), Ok(now)) if now > read as u64))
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
        self.became(&format!("{TELL}{number}"), &row, &stand, program)
    }

    fn became(&self, key: &str, row: &Row, stand: &Stand, program: &str) -> Result<String> {
        let node = format!("session:{}", row.session);
        let title = self.about(&node)?.map_or(String::new(), |(_, title, _)| title);
        let mut out = format!("session: {}\ntitle: {}\nstate: {}\n", line(&node, 120), line(&title, 120), stand.says());
        if let Some(began) = &stand.began {
            out += &format!("began: {}\n", ago(began));
        }
        if let (Some(began), Some(ended)) = (&stand.began, &stand.ended) {
            out += &format!("ended: {}\n", ago(ended));
            out += &match self.said_last(&node, (began, ended))? {
                Some(said) => format!("it said last:\n{}\n", short(&said, RESULT)),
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
        if let Some(one) = self.exchange(key)?.filter(|one| one.said.len() > 1) {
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

    /// What the sessions here can hear now of the work that they gave: that it needs its person, once for each question,
    /// and its end. Only those that are open, also in the middle of a turn: it starts no session that its person closed.
    /// Whoever tells them takes away `back`, or notes `needs`.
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
            let node = format!("session:{}", row.session);
            let title = self.about(&node)?.map_or(String::new(), |(_, title, _)| title);
            let named = format!("{key} ({}, {node})", line(&title, 80));
            let heard = "SELECT 1 FROM meta WHERE key = 'needs ' || ?1 AND value = ?2";
            let (begins, needs) = if stand.over() {
                (format!("{named} is over: {}.", stand.says()), None)
            } else if stand.state == "Needs its person"
                && !self.conn.prepare_cached(heard)?.exists([&key, &stand.why])?
            {
                let says = format!(
                    "{named} needs its person: {}. Only they can answer it there. Tell your own person.",
                    stand.why
                );
                (says, Some(stand.why.clone()))
            } else if row.at < now() - PATIENCE * 3600 {
                (
                    format!(
                        "{named} is not over after {PATIENCE} hours, and you hear no more of it by itself: {}.",
                        stand.says()
                    ),
                    None,
                )
            } else {
                continue;
            };
            let says = if needs.is_some() {
                begins
            } else {
                format!("{begins}\n{}", self.heard(&key, &row, &stand, program)?)
            };
            let mark = Mark::write(Way::Ends, &key, &number.to_string());
            reports.push(Report {
                number,
                to,
                from: format!("{} ({node}), {mark}", line(&title, 80)),
                says,
                key,
                mark,
                needs,
            });
        }
        Ok(reports)
    }

    /// What a session hears by itself of the end: the whole answer up to `RESULT`, then one line of facts. Nothing of the
    /// words when the session gave the same report in the exchange itself.
    fn heard(&self, key: &str, row: &Row, stand: &Stand, program: &str) -> Result<String> {
        let node = format!("session:{}", row.session);
        let mut out = String::new();
        if let (Some(began), Some(ended)) = (&stand.began, &stand.ended) {
            let said = self.said_last(&node, (began, ended))?.map(|said| clean(said.trim())).unwrap_or_default();
            let since = seconds(began).unwrap_or_default();
            if said.is_empty() {
                out += "It said nothing.\n";
            } else if self.answered(key, since, &said)? {
                out += "Its own report came in the exchange before this.\n";
            } else {
                out += &quote(&clip(&said, RESULT.0));
                if said.chars().count() > RESULT.0 {
                    out += &format!("The rest: `{program} read {key}`.\n");
                }
            }
            let mut facts = Vec::new();
            for (what, rel) in [("commits", "committed"), ("files", "edited")] {
                facts.extend(self.since(&node, rel, (began, ended), 20)?.map(|all| format!("{what}: {all}")));
            }
            let took = seconds(ended).unwrap_or(since) - since;
            facts.push(format!(
                "it took {}",
                if took < 120 { format!("{took} seconds") } else { format!("{} minutes", took / 60) }
            ));
            out += &quote(&facts.join(" · "));
            let others = "SELECT 1 FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' AND e.at > ?2 AND e.at < ?3 LIMIT 1";
            if self.conn.prepare_cached(others)?.exists([&node, began, ended])? {
                out += "Somebody else wrote to it before it was done, so not all of this has to be about your work.\n";
            }
        }
        if stand.state == "Answered" {
            out += &format!("To ask back: `{program} reply {key} \"<words>\"`.");
        }
        Ok(format!("{}{}", out.trim_end(), self.without_credit(row, program)?))
    }

    /// Whether the session gave this report itself with `reply`, after the work began at `since` in seconds since 1970:
    /// its last words were short, or that reply holds their beginning.
    fn answered(&self, key: &str, since: i64, said: &str) -> Result<bool> {
        let begins: String = said.chars().take(100).collect();
        let sql = "SELECT 1 FROM follow_up WHERE thread = ?1 AND mark LIKE 'answers %' AND at >= ?2 AND (?3 OR instr(text, ?4) > 0)";
        let short = said.chars().count() < 400;
        self.conn.prepare_cached(sql)?.exists(params![key, since, short, begins])
    }

    /// All work that the session `me` gave in the last seven days, with its state and last words: what needs its person
    /// first, then what goes on, then what is over. Free.
    pub fn tasks(&self, me: &str, program: &str) -> Result<String> {
        if me.is_empty() {
            return Ok("AgentMind cannot tell which session you are, so it cannot list your tasks.".into());
        }
        if !self.conn.table_exists(None, "follow_up")? {
            return Ok("You gave no session work in the last 7 days.".into());
        }
        let sql = "SELECT id FROM follow_up WHERE told = 'session:' || ?1 AND sender IS NULL AND again IS NULL AND mark LIKE 'tell:%' AND at > unixepoch() - 7 * 86400 ORDER BY id DESC";
        let numbers = self.conn.prepare_cached(sql)?.query_map([me], |r| r.get(0))?.collect::<Result<Vec<i64>>>()?;
        let states = self.states()?;
        let mut all = Vec::new();
        for number in numbers {
            let Some(row) = self.told_row(number)? else { continue };
            let stand = self.stand(&row, states.as_ref())?;
            let node = format!("session:{}", row.session);
            let title = self.about(&node)?.map_or(String::new(), |(_, title, _)| title);
            let mut out = format!("{TELL}{number} {} ({node}): {}\n", line(&title, 80), stand.says());
            if let Some(began) = &stand.began {
                let ended = stand.ended.clone().unwrap_or_else(|| "~".into());
                if let Some(said) = self.said_last(&node, (began, &ended))? {
                    out += &quote(&format!("last: {}", line(&clean(&said), 200)));
                }
                let facts: Vec<String> = [("commits", "committed"), ("files", "edited")]
                    .into_iter()
                    .map(|(what, rel)| Ok((what, self.names_since(&node, rel, (began, &ended))?.len())))
                    .collect::<Result<Vec<_>>>()?
                    .into_iter()
                    .filter(|(_, n)| *n > 0)
                    .map(|(what, n)| format!("{n} {what}"))
                    .collect();
                if !facts.is_empty() {
                    out += &quote(&facts.join(", "));
                }
            }
            let order = match stand.state {
                "Needs its person" => 0,
                _ if !stand.over() => 1,
                _ => 2,
            };
            all.push((order, out));
        }
        if all.is_empty() {
            return Ok("You gave no session work in the last 7 days.".into());
        }
        all.sort_by_key(|(order, _)| *order);
        let count = |n| all.iter().filter(|(order, _)| *order == n).count();
        let head = format!("{} need their person, {} go on, {} are over.", count(0), count(1), count(2));
        let list: String = all.into_iter().map(|(_, out)| out).collect::<Vec<_>>().join("\n");
        Ok(format!("{head}\n\n{list}\nAll of one: `{program} read tell:<number>`."))
    }

    /// What was done so far in work that the session `me` gave, for another session that goes on with it: its state, the
    /// commits, the files and the last words. Err with the reason when `me` did not give it.
    pub fn task_so_far(&self, key: &str, me: &str) -> Result<std::result::Result<String, String>> {
        let Some(number) = number(key) else { return Ok(Err(format!("{key} is no number of work, such as tell:42."))) };
        let Some(row) = self.told_row(number)?.filter(|_| !me.is_empty()) else {
            return Ok(Err(format!("There is no {key} of your session.")));
        };
        let mine = "SELECT 1 FROM follow_up WHERE id = ?1 AND told = 'session:' || ?2";
        if !self.conn.prepare_cached(mine)?.exists(params![number, me])? {
            return Ok(Err(format!("Your session did not give {key}.")));
        }
        let stand = self.stand(&row, self.states()?.as_ref())?;
        let node = format!("session:{}", row.session);
        let (title, project) = self.about(&node)?.map_or_else(Default::default, |(_, title, project)| (title, project));
        let mut out = format!(
            "This goes on with {key}, which {} ({node}) in the project {} began. Its state: {}.\n",
            line(&title, 80),
            line(&project, 80),
            stand.says()
        );
        if let Some(began) = &stand.began {
            let ended = stand.ended.clone().unwrap_or_else(|| "~".into());
            for (what, rel) in [("Its commits", "committed"), ("The files it changed", "edited")] {
                out += &self
                    .since(&node, rel, (began, &ended), 40)?
                    .map_or(String::new(), |all| format!("{what}: {all}\n"));
            }
            if let Some(said) = self.said_last(&node, (began, &ended))? {
                out += &format!("Its last words:\n{}\n", quote(&clip(&clean(said.trim()), RESULT.0)));
            }
        }
        Ok(Ok(out))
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

    /// A guessed end is not kept: later words of somebody else make it certain, and then it says so.
    fn note_end(&self, row: &Row, stand: &Stand) -> Result<()> {
        let sure = stand.over() && row.ended.is_none() && stand.why != SEEMS;
        if let Some(ended) = stand.ended.as_ref().filter(|_| sure) {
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

    /// The work that other sessions gave the session `session`, by the graph's id without `session:`, each by its first
    /// message.
    pub fn work_given(&self, session: &str) -> Result<Vec<Given>> {
        if !self.conn.table_exists(None, "follow_up")? {
            return Ok(Vec::new());
        }
        // Work from another device begins where its mark is the first part of its thread.
        let sql =
            "SELECT told, back, sender IS NOT NULL, coalesce(thread, 'tell:' || id) FROM follow_up WHERE session = ?1 AND told LIKE 'session:%'
                     AND (coalesce(thread, 'tell:' || id) = 'tell:' || id OR sender IS NOT NULL AND thread = mark || '@' || sender)
                     AND (mark IS NULL OR mark LIKE '%tell:%' AND mark NOT LIKE 'answers %' AND mark NOT LIKE 'end of %')";
        let rows: Vec<(String, Option<i64>, bool, String)> = self
            .conn
            .prepare_cached(sql)?
            .query_map([session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_>>()?;
        let states = if rows.iter().any(|row| row.2) { self.states()? } else { None };
        let mut all = Vec::new();
        for (by, back, away, key) in rows {
            let (state, why, ended) = self.work_state(&key)?;
            let handed = match away {
                true => states.as_ref().and_then(|states| states.handed.get(&key).copied()),
                false => self.handed(&by, ended, back)?,
            };
            all.push(Given { state, guessed: why == SEEMS, handed, by });
        }
        Ok(all)
    }

    /// See `Given::handed`, for work of a session here.
    fn handed(&self, by: &str, ended: Option<i64>, back: Option<i64>) -> Result<Option<i64>> {
        // A report waits in the queue of the giver until it goes, and several of them go as one message.
        let report = "SELECT max(claimed_at) FROM follow_up WHERE session = substr(?1, 9) AND told LIKE 'tell:%'
                        AND mark LIKE 'end of %' AND status = 'sent' AND claimed_at >= ?2";
        Ok(match (ended, back) {
            (Some(ended), Some(0)) => Some(ended),
            (Some(ended), None) => self.conn.prepare_cached(report)?.query_row(params![by, ended], |r| r.get(0))?,
            _ => None,
        })
    }

    /// The work that sessions here gave to those of the computer `computer` in the last seven days, and whose giver had
    /// its end, see `Live::handed` of the crate `sync`.
    pub fn handed_to(&self, computer: &str) -> Result<BTreeMap<String, i64>> {
        if !self.conn.table_exists(None, "follow_up")? {
            return Ok(BTreeMap::new());
        }
        let sql = "SELECT id, told, back FROM follow_up WHERE computer = ?1 AND told LIKE 'session:%' AND sender IS NULL
                     AND coalesce(thread, 'tell:' || id) = 'tell:' || id AND mark LIKE 'tell:%' AND at > unixepoch() - 7 * 86400";
        let rows: Vec<(i64, String, Option<i64>)> = self
            .conn
            .prepare_cached(sql)?
            .query_map([computer], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_>>()?;
        let mut all = BTreeMap::new();
        for (id, by, back) in rows {
            let key = format!("{TELL}{id}");
            if let Some(at) = self.handed(&by, self.work_state(&key)?.2, back)? {
                all.insert(key, at);
            }
        }
        Ok(all)
    }

    /// Whether a person wrote in the session `node` themselves, in AgentMind or where it is open. None when that cannot
    /// be known now: its transcript cannot be read, or grew since the reader took it in.
    pub fn person_wrote(&self, node: &str) -> Result<Option<bool>> {
        let Some(path) = steps::transcript(&self.conn, node)?.0 else { return Ok(None) };
        if !Path::new(&path).exists() || self.unread(node)? {
            return Ok(None);
        }
        let queued = "SELECT 1 FROM follow_up WHERE session = substr(?1, 9) AND told IS NULL";
        let typed = "SELECT 1 FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in'
                       AND n.label = 'user' AND substr(n.body, 1, length(?2)) <> ?2";
        Ok(Some(
            self.conn.table_exists(None, "follow_up")? && self.conn.prepare_cached(queued)?.exists([node])?
                || self.conn.prepare_cached(typed)?.exists([node, NOT_TYPED])?,
        ))
    }

    /// Whether the session `node` said something after `at`, in seconds since 1970.
    pub fn said_since(&self, node: &str, at: i64) -> Result<bool> {
        let sql = "SELECT 1 FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'assistant'
                     AND e.at > strftime('%Y-%m-%dT%H:%M:%fZ', ?2, 'unixepoch')";
        self.conn.prepare_cached(sql)?.exists(params![node, at])
    }
}

/// One piece of work that another session gave, see `Store::work_given`.
#[derive(Clone, PartialEq, Debug)]
pub struct Given {
    /// As `Store::read` says it, such as "Answered".
    pub state: &'static str,
    /// Its end was only guessed from the quiet.
    pub guessed: bool,
    /// When the giver got its end, in seconds since 1970. When it wanted none, the end itself. None while it did not, and
    /// for work from another device, whose giver this device cannot see.
    pub handed: Option<i64>,
    /// The giver, with `session:`.
    pub by: String,
}

/// Whether a command that the agent began in the background since `since`, in seconds since 1970, still runs. Only
/// Claude Code and Copilot write that down. A look reads only what was added to the transcript since the last one.
fn behind(node: &str, path: &Path, since: i64) -> bool {
    static READ: LazyLock<Mutex<HashMap<String, Tasks>>> = LazyLock::new(Mutex::default);
    let agent = Agent::of_source(&path.to_string_lossy());
    if !matches!(agent, Agent::Claude | Agent::Copilot) || !path.exists() {
        return false;
    }
    let mut read = READ.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    // Its session is open, so what runs belongs to the program that has it now.
    let all = read.entry(node.into()).or_default().read(agent, path, Some(0)).unwrap_or_default();
    all.iter().any(|task| task.state == State::Runs && task.began >= since)
}

pub(super) fn number(text: &str) -> Option<i64> {
    text.trim().strip_prefix(TELL)?.parse().ok()
}
