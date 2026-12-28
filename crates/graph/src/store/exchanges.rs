//! What two agent sessions say to each other about one question or one piece of work. The messages are rows of the queue
//! with the same `thread`, and each has a `mark` that also ends the name above its words. So they are found again in the
//! conversations, on whatever device these are.

use super::facts::{ago_since, short};
use super::tells::{Done, TELL, goes_on};
use super::{Store, line, quote};
use crate::ingest::Agent;
use crate::live::now;
use crate::secrets::clean;
use crate::steps;
use crate::team::{Mark, Way, told_agent, writer};
use rusqlite::{OptionalExtension, Result, params};

pub const ASK: &str = "ask:";
/// In one exchange, from both together.
pub const MOST_SAID: usize = 20;
/// In seconds after the last message, or after the end of the work.
const OPEN: i64 = 24 * 3600;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Party {
    /// As the graph here knows it, with `session:`. Empty when its agent did not say which session it is.
    pub session: String,
    pub title: String,
    pub agent: Option<Agent>,
    /// The name of its device. None for this one.
    pub computer: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Said {
    /// Its number in the queue.
    pub id: i64,
    /// By the session that began the exchange.
    pub first: bool,
    /// Without secrets. Empty while the conversation that has them was not read, or when it is gone.
    pub words: String,
    /// In seconds since 1970.
    pub at: i64,
    /// "Waiting", "Taken" when its agent has it, "Read" or "Failed".
    pub state: &'static str,
    /// AgentMind says with it what came of the work.
    pub end: bool,
    /// It has not left the queue here, so a person can still remove it.
    pub queued: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Exchange {
    /// The number that both sides use, as in `ask:57` and `tell:42`.
    pub id: String,
    /// The same, and the device where it began when that is another one: two devices can have the same numbers.
    pub key: String,
    /// Else it is work.
    pub question: bool,
    pub began: Party,
    pub other: Party,
    /// Of work as in `Store::read`. Of a question "Waiting", "Taken", "Answered", "Unanswered", "Failed" or "Refused".
    pub state: String,
    /// As the rest of a sentence. Can be empty.
    pub why: String,
    /// Both can still write in it.
    pub open: bool,
    /// A person here ended it.
    pub closed: bool,
    pub began_at: i64,
    pub last_at: i64,
    pub said: Vec<Said>,
    /// What came of work that is over.
    pub done: Option<Done>,
}

/// Who waits for whom, by their ids here with `session:`.
#[derive(Clone, PartialEq, Debug)]
pub struct Waiting {
    pub who: String,
    pub whom: String,
    /// A question that the other agent has read, so an answer comes only while it works.
    pub read: bool,
}

impl Exchange {
    /// Who gets a message.
    pub fn to(&self, said: &Said) -> &Party {
        if said.first { &self.other } else { &self.began }
    }
}

struct Row {
    id: i64,
    session: String,
    told: String,
    status: String,
    mark: Mark,
    raw: String,
    text: String,
    at: i64,
    taken: bool,
}

/// The note that a person ended it.
fn closed(key: &str) -> String {
    format!("ended {key}")
}

/// `text` as in `ask:57`, or `ask:57@<session>` when the number alone means two.
fn named(text: &str) -> Option<(&str, &str)> {
    let (id, other) = text.trim().split_once('@').unwrap_or((text.trim(), ""));
    let number = id.strip_prefix(ASK).or_else(|| id.strip_prefix(TELL))?;
    number.parse::<i64>().ok().map(|_| (id, other))
}

impl Store {
    fn said_rows(&self, key: &str) -> Result<Vec<Row>> {
        // One that was sent again stands for the one that failed.
        let sql = "SELECT session, coalesce(told, ''), status, mark, text, coalesce(at, 0),
                     status IN ('sending', 'given') AND computer IS NULL OR status = 'there' AND now = 1, id
                   FROM follow_up f WHERE thread = ?1 AND NOT EXISTS (SELECT 1 FROM follow_up g WHERE g.again = f.id) ORDER BY id";
        let row = |r: &rusqlite::Row| {
            let raw: String = r.get(3)?;
            let Some(mark) = Mark::read(&raw) else { return Ok(None) };
            Ok(Some(Row {
                id: r.get(7)?,
                session: r.get(0)?,
                told: r.get(1)?,
                status: r.get(2)?,
                mark,
                raw,
                text: r.get(4)?,
                at: r.get(5)?,
                taken: r.get::<_, Option<bool>>(6)? == Some(true),
            }))
        };
        let rows = self.conn.prepare_cached(sql)?.query_map([key], row)?.collect::<Result<Vec<_>>>()?;
        Ok(rows.into_iter().flatten().collect())
    }

    pub fn exchange(&self, key: &str) -> Result<Option<Exchange>> {
        if !self.conn.table_exists(None, "follow_up")? {
            return Ok(None);
        }
        let rows = self.said_rows(key)?;
        let Some(begun) = rows.iter().find(|row| row.mark.way == Way::Begins) else { return Ok(None) };
        let question = begun.mark.id.starts_with(ASK);
        let answered = rows.iter().any(|row| row.mark.way == Way::Answers);
        let closed = self.meta(&closed(key))?.is_some();
        let count = rows.iter().filter(|row| row.mark.way != Way::Ends).count();
        let mut last_at = rows.iter().map(|row| row.at).max().unwrap_or_default();
        let (state, why, over) = if question {
            let (state, why) = match begun.status.as_str() {
                _ if answered => ("Answered", String::new()),
                status if status.starts_with("failed") => {
                    let why = status.trim_start_matches("failed").trim_start_matches(": ");
                    (if super::tells::refuses(why) { "Refused" } else { "Failed" }, why.into())
                }
                _ if last_at < now() - OPEN => ("Unanswered", String::new()),
                "sent" => ("Taken", String::new()),
                _ if begun.taken => ("Taken", String::new()),
                _ => ("Waiting", String::new()),
            };
            (state, why, true)
        } else {
            let (state, why, ended) = self.work_state(key)?;
            last_at = last_at.max(ended.unwrap_or_default());
            (state, why, ended.is_some() || !goes_on(state))
        };
        let said = rows
            .iter()
            .map(|row| {
                Ok(Said {
                    id: row.id,
                    first: matches!(row.mark.way, Way::Begins | Way::GoesOn),
                    words: self.words_of(row)?,
                    at: row.at,
                    state: match row.status.as_str() {
                        status if status.starts_with("failed") => "Failed",
                        "sent" | "kept" => "Read",
                        _ if row.taken => "Taken",
                        _ => "Waiting",
                    },
                    end: row.mark.way == Way::Ends,
                    queued: row.status == "waiting",
                })
            })
            .collect::<Result<_>>()?;
        Ok(Some(Exchange {
            id: begun.mark.id.clone(),
            key: key.into(),
            question,
            began: self.party(&begun.told)?,
            other: self.party(&format!("session:{}", begun.session))?,
            state: state.into(),
            why: clean(&why),
            // A turn that ends with a question back looks the same as one that ends the work, so that ends nothing here.
            closed,
            open: !closed && state != "Refused" && count < MOST_SAID && (!over || last_at > now() - OPEN),
            began_at: begun.at,
            last_at,
            said,
            done: if question || goes_on(state) { None } else { self.work_done(key)? },
        }))
    }

    fn words_of(&self, row: &Row) -> Result<String> {
        let text = if row.text.is_empty() {
            // The queue forgets what was delivered, and the conversation has it.
            let sql = "SELECT n.body FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' AND n.label = 'user'
                         AND instr(n.body, ', ' || ?2 || '\"') > 0 AND e.at >= strftime('%Y-%m-%dT%H:%M:%fZ', ?3 - 3600, 'unixepoch') ORDER BY e.at LIMIT 1";
            let said = self.conn.prepare_cached(sql)?.query_row(params![row.session, row.raw, row.at], |r| r.get(0));
            said.optional()?.unwrap_or_default()
        } else {
            row.text.clone()
        };
        Ok(clean(writer(&text).1.trim()))
    }

    fn party(&self, session: &str) -> Result<Party> {
        let Some((id, title, _)) = (if session.is_empty() { None } else { self.about(session)? }) else {
            return Ok(Party { session: session.into(), title: "another session".into(), ..Party::default() });
        };
        let sql = "SELECT body FROM node WHERE id = ?1";
        let body: Option<String> = self.conn.prepare_cached(sql)?.query_row([&id], |r| r.get(0)).optional()?;
        let agent = match steps::transcript(&self.conn, &id)?.0 {
            Some(path) => Some(Agent::of_source(&path)),
            None => body.as_deref().and_then(told_agent),
        };
        let computer = self.owner(&id)?.map(|(_, name, _)| name);
        Ok(Party { title: line(&clean(&title), 120), agent, computer, session: id })
    }

    /// The newest first. Those of one session, by its id here without `session:`, or all.
    pub fn exchanges(&self, session: Option<&str>) -> Result<Vec<Exchange>> {
        if !self.conn.table_exists(None, "follow_up")? {
            return Ok(Vec::new());
        }
        let sql = "SELECT thread FROM follow_up WHERE thread IS NOT NULL AND (?1 IS NULL OR session = ?1 OR told = 'session:' || ?1)
                   GROUP BY thread ORDER BY max(id) DESC LIMIT 200";
        let keys: Vec<String> =
            self.conn.prepare_cached(sql)?.query_map([session], |r| r.get(0))?.collect::<Result<_>>()?;
        keys.iter().filter_map(|key| self.exchange(key).transpose()).collect()
    }

    /// Neither session can write in it any more, and nobody hears by itself what comes of it.
    pub fn end_exchange(&self, key: &str) -> Result<()> {
        self.set_meta(&closed(key), "1")?;
        self.conn.execute("UPDATE follow_up SET back = NULL WHERE thread = ?1 AND back = 1", [key])?;
        Ok(())
    }

    /// Of the last day, because an exchange is over after that. Work that its giver does not want to hear of is left out.
    pub fn waiting(&self) -> Result<Vec<Waiting>> {
        if !self.conn.table_exists(None, "follow_up")? {
            return Ok(Vec::new());
        }
        let sql = "SELECT thread, told, 'session:' || session, status = 'sent' OR now = 1 FROM follow_up b
                   WHERE at > unixepoch() - ?1 AND told LIKE 'session:_%' AND status NOT LIKE 'failed%'
                     AND NOT EXISTS (SELECT 1 FROM follow_up g WHERE g.again = b.id) AND NOT EXISTS (SELECT 1 FROM meta WHERE key = 'ended ' || thread)
                     AND (mark LIKE 'ask:%' AND NOT EXISTS (SELECT 1 FROM follow_up a WHERE a.thread = b.thread AND a.mark LIKE 'answers %')
                       OR mark LIKE 'tell:%' AND (sender IS NOT NULL OR EXISTS (SELECT 1 FROM follow_up w WHERE w.thread = b.thread AND w.back = 1)))
                   ORDER BY id DESC LIMIT 50";
        let row = |r: &rusqlite::Row| {
            let read = r.get::<_, Option<bool>>(3)? == Some(true);
            Ok((r.get::<_, String>(0)?, Waiting { who: r.get(1)?, whom: r.get(2)?, read }))
        };
        let all = self.conn.prepare_cached(sql)?.query_map([OPEN], row)?.collect::<Result<Vec<_>>>()?;
        let goes_on = |(key, one): (String, Waiting)| -> Result<Option<Waiting>> {
            if key.starts_with(ASK) {
                return Ok(Some(one));
            }
            Ok(goes_on(self.work_state(&key)?.0).then_some(Waiting { read: false, ..one }))
        };
        all.into_iter().filter_map(|one| goes_on(one).transpose()).collect()
    }

    /// The key of the exchange that `text` names, for the session `me`. The error is a sentence for its agent.
    pub fn exchange_of(&self, text: &str, me: &str) -> Result<std::result::Result<String, String>> {
        let Some((id, other)) = named(text) else {
            return Ok(Err(format!("`{}` is no number of an exchange, such as ask:57 or tell:42.", line(text, 60))));
        };
        let none = || format!("Your session has no {id}. Only the two sessions of an exchange can write in it.");
        if me.is_empty() || !self.conn.table_exists(None, "follow_up")? {
            return Ok(Err(none()));
        }
        let sql = "SELECT DISTINCT thread FROM follow_up WHERE (thread = ?1 OR thread LIKE ?1 || '@%') AND (session = ?2 OR told = 'session:' || ?2)";
        let keys: Vec<String> =
            self.conn.prepare_cached(sql)?.query_map([id, me], |r| r.get(0))?.collect::<Result<_>>()?;
        let mut all = keys.iter().filter_map(|key| self.exchange(key).transpose()).collect::<Result<Vec<_>>>()?;
        let mine = format!("session:{me}");
        let with = |one: &Exchange| if one.began.session == mine { one.other.clone() } else { one.began.clone() };
        if !other.is_empty() {
            all.retain(|one| with(one).session.trim_start_matches("session:") == other.trim_start_matches("session:"));
        }
        Ok(match &all[..] {
            [] => Err(none()),
            [one] => Ok(one.key.clone()),
            several => Err(format!(
                "Two devices gave the number {id}. Name the other session too: {}",
                several
                    .iter()
                    .map(|one| format!("{id}@{}", with(one).session.trim_start_matches("session:")))
                    .collect::<Vec<_>>()
                    .join(" or ")
            )),
        })
    }

    /// An exchange as an agent reads it. `me` is the agent's own id of the session that looks.
    pub fn read_exchange(&self, text: &str, me: &str, program: &str) -> Result<String> {
        let key = match self.exchange_of(text, me)? {
            Ok(key) => key,
            // Everybody may read what sessions say.
            Err(why) => match named(text).filter(|_| !why.starts_with("Two")) {
                Some((id, _)) => id.into(),
                None => return Ok(why),
            },
        };
        let Some(one) = self.exchange(&key)? else {
            return Ok(format!("There is no {}, or a person took it out of the queue.", line(text, 60)));
        };
        let who = |party: &Party| format!("{} ({})", party.title, line(&party.session, 120));
        let why = if one.why.is_empty() { String::new() } else { format!(": {}", line(&one.why, 300)) };
        let mut out = format!(
            "{} from: {}\nto: {}\nstate: {}{why}\n",
            if one.question { "question" } else { "work" },
            who(&one.began),
            who(&one.other),
            one.state
        );
        out += &self.said(&one);
        let mine = format!("session:{me}");
        let next = if one.closed {
            "A person ended it, so nobody can write in it any more.".into()
        } else if one.open && !me.is_empty() && [&one.began, &one.other].iter().any(|party| party.session == mine) {
            format!("To write in it: `{program} reply {} \"<words>\"`.", one.id)
        } else {
            String::new()
        };
        Ok(format!("## {}\n{}{next}", one.id, quote(&out)))
    }

    pub(super) fn said(&self, one: &Exchange) -> String {
        let said = one.said.iter().map(|said| {
            let who = match said {
                Said { end: true, .. } => "AgentMind",
                Said { first: true, .. } => &one.began.title,
                _ => &one.other.title,
            };
            let state = if said.state == "Read" { String::new() } else { format!(", {}", said.state.to_lowercase()) };
            let words = if said.words.is_empty() {
                "  (its words are not here)".into()
            } else {
                short(&said.words, (4000, 100))
            };
            format!("{}, {}{state}:\n{words}\n", line(who, 80), ago_since(said.at))
        });
        said.collect()
    }
}
