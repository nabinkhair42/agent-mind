//! The search through commits, files and messages.

use super::Graph;
use agentmind::store::held;
use agentmind::team::from_computer;
use rusqlite::{Connection, Result};
use std::collections::{HashMap, HashSet};

#[derive(Clone, PartialEq, Debug)]
pub struct Hit {
    /// "commit", "file", or who said the message.
    pub kind: String,
    pub at: i64,
    /// The message to open at; none for a commit or a file.
    pub message: Option<i64>,
    /// Matches are wrapped in \u{2} and \u{3}.
    pub text: String,
}

/// What a search found in one session.
#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    pub session: String,
    /// The best ones, at most `LINES`.
    pub hits: Vec<Hit>,
    /// How many more there are. None when there are more, but too many matches to count them.
    pub more: Option<usize>,
}

/// How many lines of one session a search gives, so that a long session does not hide the others.
pub(super) const LINES: usize = 3;

impl Graph {
    /// Stops any search still running: only the newest one matters. `apart` has the numbers of the computers whose sessions
    /// are left out.
    pub fn search(&self, query: &str, apart: &HashSet<i64>) -> Result<Vec<Found>> {
        let turn = self.search_turn(|| self.stop_search.interrupt());
        let finder = held(&self.finder);
        if turn != *held(&self.latest_search) {
            return Ok(Vec::new());
        }
        let mut found: Vec<Found> = Vec::new();
        for mut new in search(&finder.conn, query, apart)? {
            // What an earlier session of a chat has belongs to the chat.
            if let Some(newest) = held(&self.chats).get(&new.session) {
                new.session = newest.clone();
            }
            match found.iter_mut().find(|known| known.session == new.session) {
                None => found.push(new),
                Some(known) => {
                    known.hits.extend(new.hits);
                    let cut = known.hits.len().saturating_sub(LINES);
                    known.hits.truncate(LINES);
                    known.more = known.more.zip(new.more).map(|(a, b)| a + b + cut);
                }
            }
        }
        Ok(found)
    }

    /// The number of a new search. Nobody gets the next one before `stop` is done, so it never stops a newer search.
    pub(super) fn search_turn(&self, stop: impl FnOnce()) -> u64 {
        let mut latest = held(&self.latest_search);
        *latest += 1;
        stop();
        *latest
    }
}

/// Wraps the words of a name in which the query stands, as the messages have it.
pub(super) fn marked(name: &str, query: &str) -> String {
    // SQLite's `lower` knows only these letters too, and every place stays the same.
    let (low, query) = (name.to_ascii_lowercase(), query.to_ascii_lowercase());
    let (mut text, mut from) = (String::new(), 0);
    for (at, _) in low.match_indices(&query) {
        if at >= from {
            let end = at + query.len();
            let end = name[end..].find(|c: char| !c.is_alphanumeric()).map_or(name.len(), |more| end + more);
            text += &format!("{}\u{2}{}\u{3}", &name[from..at], &name[at..end]);
            from = end;
        }
    }
    text + &name[from..]
}

// shortcut: past this many matches a session's lines are no longer counted, nor is a session found that has only older
// ones, look up the session of every match if that is ever missed.
const NAMES: usize = 1_000;
const MESSAGES: usize = 5_000;

/// Sessions with matching commits or files, newest first, then those with matching messages: best first, or newest first
/// for a word that is in very many.
fn search(conn: &Connection, query: &str, apart: &HashSet<i64>) -> Result<Vec<Found>> {
    let words: Vec<&str> = query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // One letter matches nearly everything and helps nobody.
    if words.iter().all(|w| w.chars().count() < 2) {
        return Ok(Vec::new());
    }
    let mut search = Search { conn, apart, order: Vec::new(), found: HashMap::new(), cut: false };
    search.names(query.trim())?;
    // Quoting keeps user text from being read as FTS syntax; `*` finds the word still being typed.
    let terms: String = words.iter().map(|w| format!("\"{w}\"* ")).collect();
    let terms = format!("body : ({terms})");
    let best = search.best_messages(&terms)?;
    let texts = search.texts(&terms, &best)?;
    Ok(search.gather(best, texts))
}

/// What matches in one session.
#[derive(Default)]
struct Matches {
    names: Vec<Hit>,
    messages: usize,
    count: usize,
}

struct Match {
    /// Lower is better.
    rank: f64,
    at: String,
    key: i64,
    session: String,
}

struct Search<'a> {
    conn: &'a Connection,
    apart: &'a HashSet<i64>,
    /// The sessions as they are shown.
    order: Vec<String>,
    found: HashMap<String, Matches>,
    /// There were too many matches to count them.
    cut: bool,
}

impl Search<'_> {
    fn left_out(&self, session: &str) -> bool {
        from_computer(session).is_some_and(|n| self.apart.contains(&n))
    }

    /// Finds the ten latest sessions with a commit or a file of this name.
    fn names(&mut self, query: &str) -> Result<()> {
        // Each kind is read from its own small index, newest first, until enough match: a common word stops early, and a
        // rare one never reads the table.
        let newest = |kind: &str| {
            format!(
                "SELECT e.src, '{kind}', coalesce(unixepoch(n.at), 0), n.label, n.at
             FROM node n INDEXED BY node_{kind}_scan JOIN edge e ON e.dst = n.id AND e.rel IN ('committed', 'edited')
             WHERE n.kind = '{kind}' AND e.src LIKE 'session:%' AND instr(lower(n.label), lower(?1)) > 0 ORDER BY n.at DESC LIMIT {NAMES}"
            )
        };
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT * FROM ({}) UNION ALL SELECT * FROM ({}) ORDER BY 5 DESC, 1 LIMIT {NAMES}",
            newest("commit"),
            newest("file")
        ))?;
        let mut rows = stmt.query([query])?;
        let mut read = 0;
        while let Some(row) = rows.next()? {
            read += 1;
            let session: String = row.get(0)?;
            if self.left_out(&session) {
                continue;
            }
            if !self.found.contains_key(&session) {
                if self.order.len() == 10 {
                    continue;
                }
                self.order.push(session.clone());
            }
            let matches = self.found.entry(session).or_default();
            matches.count += 1;
            if matches.names.len() < LINES {
                matches.names.push(Hit {
                    kind: row.get(1)?,
                    at: row.get(2)?,
                    message: None,
                    text: marked(row.get_ref(3)?.as_str()?, query),
                });
            }
        }
        self.cut |= read == NAMES;
        Ok(())
    }

    /// The messages to show, best first.
    fn best_messages(&mut self, terms: &str) -> Result<Vec<Match>> {
        // Ranking looks at every match, so of too many the newest count. None come from here when there are fewer.
        let newest = self.matches(
            terms,
            &format!(
                "WITH hit AS MATERIALIZED (SELECT rowid AS key FROM node_fts WHERE node_fts MATCH ?1)
             SELECT n.rowid, 0.0, e.dst, e.at FROM node n INDEXED BY node_kind_at CROSS JOIN edge e ON e.src = n.id AND e.rel = 'said_in'
             WHERE n.kind = 'message' AND n.rowid IN (SELECT key FROM hit) ORDER BY n.at DESC
             LIMIT (SELECT iif(count(*) > {MESSAGES}, {MESSAGES}, 0) FROM hit)"
            ),
        )?;
        if !newest.is_empty() {
            self.cut = true;
            return Ok(newest);
        }
        // The time stands on the edge too, where reading it does not touch the text of the message.
        self.matches(
            terms,
            "SELECT f.rowid, f.rank, e.dst, e.at FROM node_fts f CROSS JOIN node n ON n.rowid = f.rowid CROSS JOIN edge e ON e.src = n.id AND e.rel = 'said_in'
         WHERE node_fts MATCH ?1 ORDER BY f.rank",
        )
    }

    fn matches(&mut self, terms: &str, sql: &str) -> Result<Vec<Match>> {
        let mut stmt = self.conn.prepare_cached(sql)?;
        let mut rows = stmt.query([terms])?;
        let mut best = Vec::new();
        while let Some(row) = rows.next()? {
            let session = row.get_ref(2)?.as_str()?;
            if self.left_out(session) || best.len() == 50 && !self.found.contains_key(session) {
                continue;
            }
            let matches = self.found.entry(session.into()).or_default();
            matches.count += 1;
            if matches.messages < LINES && best.len() < 50 {
                matches.messages += 1;
                best.push(Match { rank: row.get(1)?, at: row.get(3)?, key: row.get(0)?, session: session.into() });
            }
        }
        // Of equal ones the newest first.
        best.sort_by(|a, b| a.rank.total_cmp(&b.rank).then_with(|| b.at.cmp(&a.at)));
        Ok(best)
    }

    /// Only now the text around the words that match, for the few messages that are shown.
    fn texts(&self, terms: &str, best: &[Match]) -> Result<HashMap<i64, Hit>> {
        let keys = format!("{:?}", best.iter().map(|b| b.key).collect::<Vec<_>>());
        self.conn
            .prepare_cached(
                "SELECT f.rowid, n.label, coalesce(unixepoch(n.at), 0), snippet(node_fts, 1, char(2), char(3), '…', 16)
             FROM node_fts f CROSS JOIN node n ON n.rowid = f.rowid WHERE node_fts MATCH ?1 AND +f.rowid IN (SELECT value FROM json_each(?2))",
            )?
            .query_map([terms, &keys], |r| {
                let key = r.get(0)?;
                // Between the marks when somebody looks for this word.
                let text = r.get::<_, String>(3)?.replace("[\u{2}Picture\u{3}]", "\u{2}Picture\u{3}").replace("[Picture]", "Picture");
                Ok((key, Hit { kind: r.get(1)?, at: r.get(2)?, message: Some(key), text }))
            })?
            .collect()
    }

    fn gather(mut self, best: Vec<Match>, mut texts: HashMap<i64, Hit>) -> Vec<Found> {
        let mut messages: HashMap<String, Vec<Hit>> = HashMap::new();
        for Match { key, session, .. } in best {
            if !self.order.contains(&session) {
                self.order.push(session.clone());
            }
            messages.entry(session).or_default().extend(texts.remove(&key));
        }
        let gather = |session: String| {
            let Matches { names: mut hits, count, .. } = self.found.remove(&session).unwrap_or_default();
            let messages = messages.remove(&session).unwrap_or_default();
            // Names of commits and files leave room for what was said.
            hits.truncate(LINES - messages.len().min(LINES - 1));
            hits.extend(messages);
            hits.truncate(LINES);
            let more = count - hits.len();
            Found { session, hits, more: (more == 0 || !self.cut).then_some(more) }
        };
        self.order.into_iter().map(gather).collect()
    }
}
