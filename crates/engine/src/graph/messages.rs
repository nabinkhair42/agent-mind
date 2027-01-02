use super::Commit;
use super::sessions::{lines, typed};
use super::work::commit;
use agentmind::ingest::Agent;
use agentmind::live::Blocked;
use agentmind::store::{self, BODY, GOES_ON, clip};
use agentmind::team::{teller, told_agent, writer};
use agentmind::{pictures, secrets, steps};
use agentmind_messaging::{CONTINUE, facts};
use rusqlite::{Connection, OptionalExtension, Result, params};
use std::collections::HashMap;

pub(crate) const PAGE: usize = 60;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Message {
    pub key: i64,
    pub who: String,
    pub body: String,
    /// In local time as `2026-01-31 14:05`, or empty.
    pub at: String,
    /// The seconds since the message before it.
    pub after: Option<i64>,
    /// Since the message before it.
    // shortcut: the graph keeps only the latest edit of a file, so a file shows once, store every edit if that misleads.
    pub files: Vec<String>,
    pub commits: Vec<Commit>,
    /// Since the message before it, and `App::steps` can read what.
    pub worked: bool,
    pub thought: Option<Thought>,
    /// Only on the last thing an agent said in a turn.
    pub ended: Option<Ended>,
    /// For `App::fork` and `App::edit`. None when the agent has no id for it. Where it `cuts_between_turns`, a fork takes only
    /// that of an answer with `ended`.
    pub id: Option<String>,
    /// A chat can have gone through several agents.
    pub agent: Option<Agent>,
    /// The first message of a session that goes on with the one above it.
    pub goes_on: bool,
    /// The model that the session goes on with from this question on, when it had another one before.
    pub model: Option<String>,
    /// The follow-up that became this message of the person, as `messaging::link` found it (issue 110).
    pub row: Option<i64>,
    /// The mode in which a control room put the session before this message, and which one that was.
    pub mode: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Thought {
    /// The latest one, or empty.
    pub title: String,
    /// None when that is not known of every thought.
    pub ms: Option<i64>,
    pub text: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Ended {
    /// In local time as `2026-01-31 14:05`.
    pub at: String,
    pub seconds: Option<i64>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Page {
    /// In local time.
    pub today: String,
    pub messages: Vec<Message>,
    pub older: bool,
    pub newer: bool,
}

/// The numbers are message keys.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Latest,
    Before(i64),
    After(i64),
    /// From this message on, for when it may have changed.
    From(i64),
    Around(i64),
}

/// Plain text.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Question {
    pub key: i64,
    pub ask: String,
    /// Empty until something is said.
    pub answer: String,
}

/// A message that the person wrote, for the prompt box.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Own {
    /// In seconds since 1970, or 0.
    pub at: i64,
    /// With the quotes below it that say which sessions it names.
    pub text: String,
    /// Its key and how many pictures it had, for `App::pictures_again`. None when the text itself names them.
    pub pictures: Option<(i64, usize)>,
}

/// The latest first, or only the very `first` message of the session when that is one, each with its time as the graph
/// has it. What a person wrote on another device counts too, also where an older AgentMind put the name
/// of that device above it, and what an agent wrote never.
pub fn own(conn: &Connection, session: &str, first: bool) -> Result<Vec<(String, Own)>> {
    let order = if first { "ASC" } else { "DESC" };
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT n.rowid, e.at, coalesce(unixepoch(e.at), 0), n.body FROM edge e JOIN node n ON n.id = e.src
         WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' ORDER BY e.at {order}, n.rowid {order} LIMIT ?2"
    ))?;
    let read = stmt.query_map(params![session, if first { 1 } else { -1 }], |r| {
        let (key, time, at, body): (i64, String, i64, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        Ok(written(&body).map(|(count, words)| {
            (time, Own { at, text: words.into(), pictures: (count > 0).then_some((key, count)) })
        }))
    })?;
    read.filter_map(Result::transpose).collect()
}

/// How many pictures it had and its words, when the person wrote it and the graph has all of it.
fn written(body: &str) -> Option<(usize, &str)> {
    let (by, words) = writer(body);
    let own = by.is_none_or(|name| teller(name).is_none());
    let (count, words) = pictures::split(words);
    let words = store::own_words(words);
    let whole = body.chars().count() <= BODY && !secrets::removed(words);
    (own && whole && !is_ours(words) && (count > 0 || !words.trim().is_empty())).then_some((count, words))
}

/// Words of AgentMind that go out as a message of the person.
// shortcut: a person who typed exactly this one word loses it too, mark ours in the queue if that is missed.
pub fn is_ours(words: &str) -> bool {
    words.trim() == CONTINUE || words.trim_start().starts_with(GOES_ON) || Blocked::is_yes(words)
}

pub fn today(conn: &Connection) -> Result<String> {
    conn.query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))
}

pub fn offset(conn: &Connection) -> Result<i64> {
    conn.query_row("SELECT unixepoch('now', 'localtime') - unixepoch('now')", [], |r| r.get(0))
}

pub fn before(conn: &Connection, session: &str) -> Result<Option<String>> {
    Ok(store::before(conn, session)?.map(|(id, _)| id))
}

/// The latest first.
pub fn chain(conn: &Connection, session: &str) -> Result<Vec<String>> {
    let mut all = vec![session.to_string()];
    while let Some(earlier) = before(conn, &all[all.len() - 1])? {
        all.push(earlier);
    }
    Ok(all)
}

/// Oldest message first. Above the session's own messages stand those of the sessions before it, as one conversation.
pub fn messages(conn: &Connection, session: &str, place: Place) -> Result<Page> {
    let chain = chain(conn, session)?;
    let key = match place {
        Place::Latest => None,
        Place::Before(key) | Place::After(key) | Place::From(key) | Place::Around(key) => Some(key),
    };
    let owner = key.map(|key| owner(conn, key)).transpose()?;
    let at = owner.and_then(|owner| chain.iter().position(|id| *id == owner)).unwrap_or(0);
    let own = page(conn, &chain[at], place)?;
    // At the end of one session its neighbour goes on. The others say with `older` and `newer` that there is more.
    let (at, own) = match place {
        Place::Before(_) if own.messages.is_empty() && at + 1 < chain.len() => {
            (at + 1, Page { newer: true, ..page(conn, &chain[at + 1], Place::Latest)? })
        }
        Place::After(_) if own.messages.is_empty() && at > 0 => (at - 1, begin(conn, &chain[at - 1])?),
        _ => (at, own),
    };
    // Without a message nobody could ask for what stands before it.
    let older = own.older || !own.messages.is_empty() && at + 1 < chain.len();
    let mut page = Page { older, newer: own.newer || at > 0, ..own };
    if at > 0 {
        // Nothing of an earlier session can be edited, or branched from, in the one that goes on.
        page.messages.iter_mut().for_each(|message| message.id = None);
    }
    if at + 1 < chain.len() {
        let first = first(conn, &chain[at])?;
        page.messages.iter_mut().for_each(|message| message.goes_on = Some(message.key) == first);
    }
    rows(conn, &chain[at], &mut page.messages)?;
    Ok(page)
}

fn rows(conn: &Connection, session: &str, messages: &mut [Message]) -> Result<()> {
    let Some(first) = messages.iter().map(|message| message.key).min() else { return Ok(()) };
    // Before anything was ever queued the table is not there.
    let Ok(mut stmt) = conn.prepare_cached("SELECT node, id FROM follow_up WHERE session = ?1 AND node >= ?2") else {
        return Ok(());
    };
    let bare = session.strip_prefix("session:").unwrap_or(session);
    let linked: HashMap<i64, i64> =
        stmt.query_map(params![bare, first], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
    messages.iter_mut().for_each(|message| message.row = linked.get(&message.key).copied());
    Ok(())
}

/// Oldest first: its key, its id, whether a person wrote it, and its text when that can have a picture.
pub fn with_pictures(conn: &Connection, session: &str) -> Result<Vec<(i64, String, bool, String)>> {
    conn.prepare_cached(
        "SELECT n.rowid, n.id, n.label = 'user', iif(n.body LIKE '%![%' OR n.body LIKE '%<img%' OR n.body LIKE '%[Picture]%', n.body, '')
         FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' ORDER BY n.at, n.rowid",
    )?
    .query_map([session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
    .collect()
}

fn first(conn: &Connection, session: &str) -> Result<Option<i64>> {
    let sql = "SELECT n.rowid FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' ORDER BY e.at, n.rowid LIMIT 1";
    conn.prepare_cached(sql)?.query_row([session], |r| r.get(0)).optional()
}

fn begin(conn: &Connection, session: &str) -> Result<Page> {
    let Some(first) = first(conn, session)? else { return page(conn, session, Place::Latest) };
    page(conn, session, Place::From(first))
}

fn page(conn: &Connection, session: &str, place: Place) -> Result<Page> {
    let today = today(conn)?;
    let (read, older, newer) = match place {
        Place::Latest => {
            let (messages, older) = read(conn, session, "", None)?;
            (messages, older, false)
        }
        Place::Before(key) => {
            let (messages, older) = read(conn, session, "<", Some(key))?;
            (messages, older, true)
        }
        Place::After(key) => {
            let (messages, newer) = read(conn, session, ">", Some(key))?;
            (messages, true, newer)
        }
        Place::From(key) => {
            let (messages, newer) = read(conn, session, ">=", Some(key))?;
            (messages, true, newer)
        }
        Place::Around(key) => {
            let (mut messages, older) = read(conn, session, "<=", Some(key))?;
            let (after, newer) = read(conn, session, ">", Some(key))?;
            messages.extend(after);
            (messages, older, newer)
        }
    };
    let mut messages = with_work(conn, session, read)?;
    let of = agent(conn, session)?;
    messages.iter_mut().for_each(|message| message.agent = of);
    let cuts = session.starts_with("session:")
        && match steps::transcript(conn, session)?.0 {
            // Whether it is open says nothing about the ids.
            Some(path) => facts::keeps_messages(&path, true).is_none(),
            // The ids come from the device of the session as they are. One of that kind has `:@` in its own.
            None => session.contains(":@") && of.is_some_and(|agent| facts::keeps_messages_there(agent).is_none()),
        };
    if !cuts {
        messages.iter_mut().for_each(|message| message.id = None);
    }
    Ok(Page { today, messages, older, newer })
}

fn agent(conn: &Connection, session: &str) -> Result<Option<Agent>> {
    if let Some(path) = steps::transcript(conn, session)?.0 {
        return Ok(Some(Agent::of_source(&path)));
    }
    let body = conn
        .prepare_cached("SELECT body FROM node WHERE id = ?1 AND kind = 'session'")?
        .query_row([session], |r| r.get::<_, String>(0))
        .optional()?;
    Ok(body.as_deref().and_then(told_agent))
}

struct Timed {
    message: Message,
    said: String,
    before: String,
}

/// The message that comes after what the agent did at `at`. The older Kiro gives all of a turn the time of its question,
/// so nothing with that time was done before the question.
fn after<'a>(read: &'a mut [Timed], at: &str) -> Option<&'a mut Message> {
    let next = read.partition_point(|one| one.said.as_str() < at);
    read[next..].iter_mut().find(|one| one.message.who != "user" || one.said != at).map(|one| &mut one.message)
}

struct Work {
    rel: String,
    label: String,
    at: String,
    local: String,
}

fn with_work(conn: &Connection, session: &str, mut read: Vec<Timed>) -> Result<Vec<Message>> {
    let (Some(first), Some(last)) = (read.first(), read.last()) else { return Ok(Vec::new()) };
    let (first, from, to) = (first.said.clone(), first.before.clone(), last.said.clone());
    let mut stmt = conn.prepare_cached(
        "SELECT e.rel, n.label, e.at, coalesce(strftime('%Y-%m-%d %H:%M', e.at, 'localtime'), '') FROM edge e JOIN node n ON n.id = e.dst
         WHERE e.src = ?1 AND e.rel IN ('edited', 'committed') AND e.at > ?2 AND e.at <= ?3 ORDER BY e.at, n.label",
    )?;
    let work = stmt
        .query_map([session, &from, &to], |r| {
            Ok(Work { rel: r.get(0)?, label: r.get(1)?, at: r.get(2)?, local: r.get(3)? })
        })?
        .collect::<Result<Vec<_>>>()?;
    for Work { rel, label, at, local } in work {
        let Some(message) = after(&mut read, &at) else { continue };
        if rel == "edited" { message.files.push(label) } else { message.commits.push(commit(&label, local)) }
    }
    let mut stmt = conn.prepare_cached(
        "SELECT at, title, ms, text FROM thought WHERE owner = ?1 AND at > ?2 AND at <= ?3 ORDER BY at, rowid",
    )?;
    let thoughts: Vec<(String, Thought)> = stmt
        .query_map([session, &from, &to], |r| {
            Ok((r.get(0)?, Thought { title: r.get(1)?, ms: r.get(2)?, text: r.get(3)? }))
        })?
        .collect::<Result<_>>()?;
    for (at, thought) in thoughts {
        let Some(Message { thought: all, .. }) = after(&mut read, &at) else { continue };
        *all = Some(match all.take() {
            None => thought,
            Some(before) => Thought {
                title: if thought.title.is_empty() { before.title } else { thought.title },
                ms: before.ms.zip(thought.ms).map(|(a, b)| a + b),
                text: before.text || thought.text,
            },
        });
    }
    let mut stmt = conn.prepare_cached("SELECT at FROM worked WHERE owner = ?1 AND at > ?2 AND at <= ?3")?;
    for at in stmt.query_map([session, &from, &to], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>>>()? {
        if let Some(message) = after(&mut read, &at) {
            message.worked = true;
        }
    }
    let mut stmt = conn.prepare_cached(
        "SELECT at, model FROM model_change WHERE owner = ?1 AND model <> '' AND at > ?2
           AND at < coalesce((SELECT min(at) FROM edge WHERE dst = ?1 AND rel = 'said_in' AND at > ?3), '~') ORDER BY at",
    )?;
    let models: Vec<(String, String)> =
        stmt.query_map([session, &from, &to], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
    for (at, model) in models {
        // Some agents write it down before the question that it is for, the others with the first answer after that.
        let next = read.partition_point(|one| one.said < at);
        let asks = |one: &&mut Timed| one.message.who == "user";
        let to = match read.get(next).is_some_and(|one| one.message.who == "user") {
            true => read.get_mut(next),
            false => read[..next].iter_mut().rev().find(asks),
        };
        if let Some(to) = to {
            let elsewhere = if elsewhere(conn, session, &to.said, &at)? { " (changed outside AgentMind)" } else { "" };
            to.message.model = Some(agentmind::models::name(&model) + elsewhere);
        }
    }
    let mut stmt = conn.prepare_cached(
        "SELECT at, words FROM mode_by WHERE owner = ?1 AND at > ?2
           AND at < coalesce((SELECT min(at) FROM edge WHERE dst = ?1 AND rel = 'said_in' AND at > ?3), '~') ORDER BY at",
    )?;
    let modes: Vec<(String, String)> =
        stmt.query_map([session, &from, &to], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
    for (at, words) in modes {
        // The last one too, so that a change after it is seen before something else is said.
        let next = read.partition_point(|one| one.said < at).min(read.len() - 1);
        read[next].message.mode = Some(words);
    }
    // Until something else was said, which may be on the next page.
    let mut stmt = conn.prepare_cached(
        "SELECT ended, coalesce(strftime('%Y-%m-%d %H:%M', ended, 'localtime'), ''), (ms + 500) / 1000 FROM turn_time WHERE owner = ?1 AND ended >= ?2
           AND ended < coalesce((SELECT min(at) FROM edge WHERE dst = ?1 AND rel = 'said_in' AND at > ?3), '~') ORDER BY ended",
    )?;
    let turns: Vec<(String, Ended)> = stmt
        .query_map([session, &first, &to], |r| Ok((r.get(0)?, Ended { at: r.get(1)?, seconds: r.get(2)? })))?
        .collect::<Result<_>>()?;
    for (at, ended) in turns {
        let next = read.partition_point(|one| one.said <= at);
        let message = &mut read[next.max(1) - 1].message;
        // A turn in which nothing was said does not count for the one before it.
        if message.who != "user" && message.ended.is_none() {
            message.ended = Some(ended);
        }
    }
    // The message before the first one stands on another page.
    let sql = "SELECT EXISTS (SELECT 1 FROM turn_time WHERE owner = ?1 AND ended >= ?2 AND ended < ?3)";
    let alone = !from.is_empty() && conn.prepare_cached(sql)?.query_row([session, &from, &first], |r| r.get(0))?;
    rested(&mut read, alone);
    // What was read before the graph noted this: nothing takes a minute without a step. A teammate's id has `:@` in it.
    for Timed { message, .. } in read.iter_mut().filter(|_| !session.contains(":@")) {
        message.worked |= message.who != "user" && message.after.is_some_and(|after| after >= 60);
    }
    Ok(read.into_iter().map(|one| one.message).collect())
}

/// A turn that no message of a person began, but a program did: the time since the turn before it was no work. `alone`
/// says that the first message comes after the end of a turn.
fn rested(read: &mut [Timed], alone: bool) {
    for ix in 0..read.len() {
        let after_end = ix.checked_sub(1).map_or(alone, |before| read[before].message.ended.is_some());
        if read[ix].message.who == "user" || !after_end {
            continue;
        }
        let turn =
            read[ix..].iter().take_while(|one| one.message.who != "user").find_map(|one| one.message.ended.clone());
        let took = turn.and_then(|ended| ended.seconds);
        let after = &mut read[ix].message.after;
        *after = after.zip(took).map(|(after, took)| after.min(took));
    }
}

/// Whether something else changed the model `at` this time, after the person had chosen one here. `asked` is the time of
/// the question that it is for. A choice from the turn before can also be the reason, as long as nothing came of it.
fn elsewhere(conn: &Connection, session: &str, asked: &str, at: &str) -> Result<bool> {
    let sql = "WITH chosen AS (SELECT max(at) AS at FROM model_change WHERE owner = ?1 AND model = '' AND at <= ?3)
               SELECT at < (SELECT coalesce(max(e.at), '') FROM edge e JOIN node n ON n.id = e.src
                            WHERE e.dst = ?1 AND e.rel = 'said_in' AND n.label = 'user' AND e.at < ?2)
                 OR EXISTS (SELECT 1 FROM model_change c WHERE c.owner = ?1 AND c.model <> '' AND c.at > chosen.at AND c.at < ?3)
               FROM chosen WHERE at IS NOT NULL";
    Ok(conn.prepare_cached(sql)?.query_row([session, asked, at], |r| r.get(0)).optional()?.unwrap_or_default())
}

/// A session or a sub-agent. Empty when the message is gone.
pub fn owner(conn: &Connection, message: i64) -> Result<String> {
    let sql = "SELECT e.dst FROM edge e JOIN node n ON n.id = e.src WHERE n.rowid = ?1 AND e.rel = 'said_in'";
    Ok(conn.prepare_cached(sql)?.query_row([message], |r| r.get(0)).optional()?.unwrap_or_default())
}

pub fn node_id(conn: &Connection, row: i64) -> Result<String> {
    conn.prepare_cached("SELECT id FROM node WHERE rowid = ?1")?.query_row([row], |r| r.get(0))
}

/// Oldest first, also of the sessions before it. `from` is the first one.
pub fn questions(conn: &Connection, session: &str, from: Option<i64>) -> Result<Vec<Question>> {
    let mut chain = chain(conn, session)?;
    let owner = from.map(|key| owner(conn, key)).transpose()?;
    let known = owner.and_then(|owner| chain.iter().position(|id| *id == owner));
    chain.truncate(known.map_or(chain.len(), |at| at + 1));
    let mut all = Vec::new();
    for (n, id) in chain.iter().rev().enumerate() {
        all.extend(asked_in(conn, id, from.filter(|_| n == 0 && known.is_some()))?);
    }
    Ok(all)
}

fn asked_in(conn: &Connection, session: &str, from: Option<i64>) -> Result<Vec<Question>> {
    // Who spoke first, without the texts: most messages are neither a question nor the start of an answer.
    // The time alone comes first, because only that is in the index: the messages before it are never looked at.
    let said: Vec<(i64, bool)> = conn
        .prepare_cached(
            "SELECT n.rowid, n.label = 'user' FROM edge e JOIN node n ON n.id = e.src
             WHERE e.dst = ?1 AND e.rel = 'said_in' AND e.at >= coalesce((SELECT at FROM node WHERE rowid = ?2), '')
               AND (?2 IS NULL OR (e.at, n.rowid) >= (SELECT at, rowid FROM node WHERE rowid = ?2))
             ORDER BY e.at, n.rowid",
        )?
        .query_map(params![session, from], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_>>()?;
    let mut body = conn.prepare_cached("SELECT substr(body, 1, 1500) FROM node WHERE rowid = ?1")?;
    let mut body = |key: i64| body.query_row([key], |r| r.get::<_, String>(0));
    let mut all: Vec<Question> = Vec::new();
    let mut open = false;
    for (key, you) in said {
        if !you {
            if std::mem::take(&mut open)
                && let Some(last) = all.last_mut()
            {
                last.answer = clip(&lines(&body(key)?).collect::<Vec<_>>().join(" "), 300);
            }
            continue;
        }
        let ask = body(key)?;
        // What another agent session wrote is no question of a person, and the answer below it can still be for the one above.
        if writer(&ask).0.and_then(teller).is_some() {
            continue;
        }
        let ask = typed(&ask);
        let ask = clip(&lines(&ask).next().unwrap_or_else(|| ask.trim().into()), 200);
        all.push(Question { key, ask, answer: String::new() });
        open = true;
    }
    Ok(all)
}

/// `from` compares with `key`, and no `key` begins at the end. Says whether there is more that way.
fn read(conn: &Connection, session: &str, from: &str, key: Option<i64>) -> Result<(Vec<Timed>, bool)> {
    let order = if from.starts_with('>') { "ASC" } else { "DESC" };
    let bound = if from.is_empty() {
        "?2 IS NULL".to_string()
    } else {
        format!("(t, r) {from} (SELECT at, rowid FROM node WHERE rowid = ?2)")
    };
    // Picks the rows first, so sorting a long session never carries its message bodies.
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT m.rowid, m.label, m.body, coalesce(strftime('%Y-%m-%d %H:%M', t, 'localtime'), ''), unixepoch(t) - unixepoch(before), t,
           coalesce(before, ''), m.id
         FROM (
           SELECT * FROM (
             SELECT n.rowid AS r, n.at AS t, lag(n.at) OVER (ORDER BY n.at, n.rowid) AS before
             FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in')
           WHERE {bound} ORDER BY t {order}, r {order} LIMIT {})
         JOIN node m ON m.rowid = r ORDER BY t {order}, r {order}",
        PAGE + 1
    ))?;
    let mut messages = stmt
        .query_map(params![session, key], |r| {
            // `message:<session>:<its own id>`
            let id = r.get::<_, String>(7)?.rsplit(':').next().map(String::from);
            let (key, who, body, at, after) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?);
            let message = Message { key, who, body, at, after, id, ..Message::default() };
            Ok(Timed { message, said: r.get(5)?, before: r.get(6)? })
        })?
        .collect::<Result<Vec<_>>>()?;
    let more = messages.len() > PAGE;
    messages.truncate(PAGE);
    if order == "DESC" {
        messages.reverse();
    }
    Ok((messages, more))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rest_before_a_turn_that_a_program_began_is_no_work() {
        let one = |who: &str, after: i64, took: Option<i64>| Timed {
            message: Message {
                who: who.into(),
                after: Some(after),
                ended: took.map(|seconds| Ended { at: String::new(), seconds: Some(seconds) }),
                ..Message::default()
            },
            said: String::new(),
            before: String::new(),
        };
        let mut read = [
            one("user", 9, None),
            one("assistant", 60, Some(60)),
            one("assistant", 1200, None),
            one("assistant", 4, Some(10)),
            one("user", 500, None),
            one("assistant", 90, None),
            one("assistant", 70, Some(160)),
            one("assistant", 700, None),
        ];
        rested(&mut read, false);
        let after: Vec<_> = read.iter().map(|one| one.message.after).collect();
        assert_eq!(after[..4], [Some(9), Some(60), Some(10), Some(4)]);
        assert_eq!(after[4..], [Some(500), Some(90), Some(70), None], "the last turn still runs");
        let mut page = [one("assistant", 1200, Some(10))];
        rested(&mut page, true);
        assert_eq!(page[0].message.after, Some(10), "a page that begins with it");
    }
}
