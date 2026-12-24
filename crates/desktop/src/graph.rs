//! What the window shows, read from the graph.

use agentmind::store::Store;
use rusqlite::{Connection, InterruptHandle, Result, Row, params};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

const PAGE: usize = 60;

/// Two connections, so a slow search never holds up opening a session.
pub struct Graph {
    main: Mutex<Store>,
    finder: Mutex<Store>,
    stop_search: InterruptHandle,
    latest_search: AtomicU64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Agent {
    Claude,
    Codex,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Working,
    Free,
    /// Running, but the agent does not say whether it is busy.
    Running,
    Stopped,
    /// The session is on another computer, so this one cannot tell.
    Unknown,
}

/// What an agent on this computer is doing right now.
#[derive(Clone, PartialEq)]
pub struct Live {
    pub agent: Agent,
    pub state: State,
    pub can_send: bool,
}

/// Running sessions by node id.
pub type LiveMap = HashMap<String, Live>;

#[derive(Clone, PartialEq, Debug)]
pub struct Project {
    pub name: String,
    pub sessions: Vec<Session>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub at: String,
    pub agent: Option<Agent>,
    pub state: State,
    /// Its transcript is on this computer.
    pub here: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Commit {
    pub hash: String,
    pub message: String,
}

/// A project's folder on this computer, where a new task can run.
#[derive(Clone, PartialEq, Debug)]
pub struct Folder {
    pub project: String,
    pub path: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Message {
    pub key: i64,
    pub who: String,
    pub body: String,
    pub at: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Page {
    pub messages: Vec<Message>,
    pub older: bool,
    pub newer: bool,
}

/// Which page of a session to read. The numbers are message keys.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Latest,
    Before(i64),
    After(i64),
    Around(i64),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Hit {
    pub session: String,
    pub title: String,
    pub project: String,
    /// "commit", "file", or who said the message.
    pub kind: String,
    pub at: String,
    /// The message to open at; none for a commit or a file.
    pub message: Option<i64>,
    /// Matches are wrapped in \u{2} and \u{3}.
    pub text: String,
}

impl Graph {
    pub fn open(path: &Path) -> Result<Self> {
        let (main, finder) = (Store::open(path)?, Store::open(path)?);
        Ok(Self {
            main: Mutex::new(main),
            stop_search: finder.conn.get_interrupt_handle(),
            finder: Mutex::new(finder),
            latest_search: AtomicU64::new(0),
        })
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        self.main.lock().unwrap()
    }

    /// Stops any search still running: only the newest one matters.
    pub fn search(&self, query: &str) -> Result<Vec<Hit>> {
        let turn = self.latest_search.fetch_add(1, Ordering::SeqCst) + 1;
        self.stop_search.interrupt();
        let finder = self.finder.lock().unwrap();
        if turn != self.latest_search.load(Ordering::SeqCst) {
            return Ok(Vec::new());
        }
        search(&finder.conn, query)
    }
}

/// Projects with the latest activity first, each with its newest sessions first.
pub fn overview(conn: &Connection, live: &LiveMap) -> Result<Vec<Project>> {
    let agents = agents(conn)?;
    let mut stmt = conn.prepare_cached(
        "SELECT p.label, s.id, s.label, s.at FROM node p
         LEFT JOIN edge e ON e.dst = p.id AND e.rel = 'in'
         LEFT JOIN node s ON s.id = e.src
         WHERE p.kind = 'project' ORDER BY p.at DESC, p.id, s.at DESC",
    )?;
    let mut rows = stmt.query([])?;
    let mut projects: Vec<Project> = Vec::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        if projects.last().is_none_or(|p| p.name != name) {
            projects.push(Project { name, sessions: Vec::new() });
        }
        if let Some(id) = row.get::<_, Option<String>>(1)? {
            let running = live.get(&id);
            let here = running.is_some() || agents.contains_key(&id);
            projects.last_mut().unwrap().sessions.push(Session {
                agent: running.map(|r| r.agent).or_else(|| agents.get(&id).copied()),
                state: running.map_or(if here { State::Stopped } else { State::Unknown }, |r| r.state),
                title: row.get(2)?,
                at: row.get(3)?,
                here,
                id,
            });
        }
    }
    Ok(projects)
}

/// The graph does not name the agent, but Codex names its transcripts `rollout-…`.
fn agents(conn: &Connection) -> Result<HashMap<String, Agent>> {
    conn.prepare_cached("SELECT session, path FROM source")?
        .query_map([], |r| {
            let (session, path): (String, String) = (r.get(0)?, r.get(1)?);
            let codex = path.rsplit(['/', '\\']).next().is_some_and(|f| f.starts_with("rollout-"));
            Ok((format!("session:{session}"), if codex { Agent::Codex } else { Agent::Claude }))
        })?
        .collect()
}

/// Where each project was last worked on here, latest first. Folders that are gone are left out.
pub fn folders(conn: &Connection) -> Result<Vec<Folder>> {
    let mut found: Vec<Folder> = Vec::new();
    let mut stmt = conn.prepare_cached(
        "SELECT p.label, src.cwd FROM source src
         JOIN node s ON s.id = 'session:' || src.session
         JOIN edge e ON e.src = s.id AND e.rel = 'in' JOIN node p ON p.id = e.dst
         WHERE src.cwd <> '' ORDER BY s.at DESC",
    )?;
    let rows = stmt.query_map([], |r| Ok(Folder { project: r.get(0)?, path: r.get(1)? }))?;
    for folder in rows {
        let folder = folder?;
        if !found.iter().any(|f| f.project == folder.project) && Path::new(&folder.path).is_dir() {
            found.push(folder);
        }
    }
    Ok(found)
}

pub fn commits(conn: &Connection, session: &str) -> Result<Vec<Commit>> {
    let labels = linked(conn, session, "committed")?;
    Ok(labels
        .into_iter()
        .map(|label| {
            let (hash, message) = label.split_once(' ').unwrap_or((&label, ""));
            Commit { hash: hash.into(), message: message.into() }
        })
        .collect())
}

pub fn files(conn: &Connection, session: &str) -> Result<Vec<String>> {
    linked(conn, session, "edited")
}

// shortcut: shows the newest 500 commits or files, add paging if a session ever has more.
fn linked(conn: &Connection, session: &str, rel: &str) -> Result<Vec<String>> {
    conn.prepare_cached(
        "SELECT n.label FROM edge e JOIN node n ON n.id = e.dst
         WHERE e.src = ?1 AND e.rel = ?2 ORDER BY n.at DESC, n.label LIMIT 500",
    )?
    .query_map([session, rel], |r| r.get(0))?
    .collect()
}

/// One page of a session, oldest message first.
pub fn messages(conn: &Connection, session: &str, place: Place) -> Result<Page> {
    Ok(match place {
        Place::Latest => {
            let (messages, older) = read(conn, session, "", None)?;
            Page { messages, older, newer: false }
        }
        Place::Before(key) => {
            let (messages, older) = read(conn, session, "<", Some(key))?;
            Page { messages, older, newer: true }
        }
        Place::After(key) => {
            let (messages, newer) = read(conn, session, ">", Some(key))?;
            Page { messages, older: true, newer }
        }
        Place::Around(key) => {
            let (mut messages, older) = read(conn, session, "<=", Some(key))?;
            let (after, newer) = read(conn, session, ">", Some(key))?;
            messages.extend(after);
            Page { messages, older, newer }
        }
    })
}

/// Reads up to a page from `key` in one direction, and says whether there is more that way.
fn read(conn: &Connection, session: &str, from: &str, key: Option<i64>) -> Result<(Vec<Message>, bool)> {
    let order = if from == ">" { "ASC" } else { "DESC" };
    let bound = if from.is_empty() {
        "?2 IS NULL".to_string()
    } else {
        format!("(n.at, n.rowid) {from} (SELECT at, rowid FROM node WHERE rowid = ?2)")
    };
    // Picks the rows first, so sorting a long session never carries its message bodies.
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT m.rowid, m.label, m.body, m.at FROM (
           SELECT n.rowid AS r, n.at AS t FROM edge e JOIN node n ON n.id = e.src
           WHERE e.dst = ?1 AND e.rel = 'said_in' AND {bound}
           ORDER BY n.at {order}, n.rowid {order} LIMIT {})
         JOIN node m ON m.rowid = r ORDER BY t {order}, r {order}",
        PAGE + 1
    ))?;
    let mut messages = stmt
        .query_map(params![session, key], |r| {
            Ok(Message { key: r.get(0)?, who: r.get(1)?, body: r.get(2)?, at: r.get(3)? })
        })?
        .collect::<Result<Vec<_>>>()?;
    let more = messages.len() > PAGE;
    messages.truncate(PAGE);
    if order == "DESC" {
        messages.reverse();
    }
    Ok((messages, more))
}

/// Matching commits and files, then messages with the best match first.
fn search(conn: &Connection, query: &str) -> Result<Vec<Hit>> {
    let words: Vec<&str> = query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // One letter matches nearly everything and helps nobody.
    if words.iter().all(|w| w.chars().count() < 2) {
        return Ok(Vec::new());
    }
    let hit = |r: &Row| {
        Ok(Hit {
            session: r.get(0)?,
            title: r.get(1)?,
            project: r.get(2)?,
            kind: r.get(3)?,
            at: r.get(4)?,
            message: r.get(5)?,
            text: r.get(6)?,
        })
    };
    let mut hits = conn
        .prepare_cached(
            "SELECT s.id, s.label, p.label, n.kind, n.at, NULL, n.label
             FROM node n JOIN edge e ON e.dst = n.id AND e.rel IN ('committed', 'edited')
             JOIN node s ON s.id = e.src JOIN edge ep ON ep.src = s.id AND ep.rel = 'in' JOIN node p ON p.id = ep.dst
             WHERE n.kind IN ('commit', 'file') AND instr(lower(n.label), lower(?1)) > 0
             ORDER BY n.at DESC LIMIT 10",
        )?
        .query_map([query.trim()], hit)?
        .collect::<Result<Vec<_>>>()?;

    // Quoting keeps user text from being read as FTS syntax; `*` finds the word still being typed.
    let terms: String = words.iter().map(|w| format!("\"{w}\"* ")).collect();
    hits.extend(
        conn.prepare_cached(
            "SELECT s.id, s.label, p.label, n.label, n.at, n.rowid, f.text
             FROM (SELECT rowid AS r, rank AS score, snippet(node_fts, 1, char(2), char(3), '…', 16) AS text
                   FROM node_fts WHERE node_fts MATCH ?1 ORDER BY rank LIMIT 50) f
             JOIN node n ON n.rowid = f.r JOIN edge e ON e.src = n.id AND e.rel = 'said_in'
             JOIN node s ON s.id = e.dst JOIN edge ep ON ep.src = s.id AND ep.rel = 'in' JOIN node p ON p.id = ep.dst
             ORDER BY f.score, n.at DESC",
        )?
        .query_map([format!("body : ({terms})")], hit)?
        .collect::<Result<Vec<_>>>()?,
    );
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind::store::{put_edge, put_node};

    fn graph(name: &str) -> Graph {
        let path = std::env::temp_dir().join(format!("agentmind-desktop-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let graph = Graph::open(&path).unwrap();
        let mut store = graph.store();
        let tx = store.conn.transaction().unwrap();
        for (project, at) in [("me/old", "2026-01-01"), ("me/new", "2026-03-01"), ("me/empty", "2025-01-01")] {
            put_node(&tx, &format!("project:{project}"), "project", project, "", at).unwrap();
        }
        for (id, project, at) in [("a", "me/new", "2026-02-01"), ("b", "me/new", "2026-03-01"), ("c", "me/old", "2026-01-01")] {
            put_node(&tx, &format!("session:{id}"), "session", &format!("Title {id}"), "", at).unwrap();
            put_edge(&tx, &format!("session:{id}"), "in", &format!("project:{project}"), at).unwrap();
        }
        for i in 0..150 {
            // Every ten messages share a time, so paging has to break ties.
            let (id, at) = (format!("message:a:{i}"), format!("2026-02-01T00:{:02}", i / 10));
            put_node(&tx, &id, "message", "user", &format!("note {i} about coupons"), &at).unwrap();
            put_edge(&tx, &id, "said_in", "session:a", &at).unwrap();
        }
        put_node(&tx, "commit:x", "commit", "1a2b3c4 Add coupons", "", "2026-02-01").unwrap();
        put_edge(&tx, "session:a", "committed", "commit:x", "2026-02-01").unwrap();
        for (path, session, cwd) in [("/x/rollout-1.jsonl", "a", "/"), ("/x/b.jsonl", "b", "/no/such/folder")] {
            tx.execute(
                "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, ?3, '', 0)",
                [path, session, cwd],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        drop(store);
        graph
    }

    #[test]
    fn projects_and_sessions_are_grouped_newest_first() {
        let graph = graph("group");
        let live = LiveMap::from([(
            "session:b".into(),
            Live { agent: Agent::Claude, state: State::Working, can_send: true },
        )]);
        let projects = overview(&graph.store().conn, &live).unwrap();
        let names: Vec<_> = projects.iter().map(|p| (p.name.as_str(), p.sessions.len())).collect();
        assert_eq!(names, [("me/new", 2), ("me/old", 1), ("me/empty", 0)]);
        let states: Vec<_> =
            projects.iter().flat_map(|p| &p.sessions).map(|s| (s.id.as_str(), s.state, s.agent, s.here)).collect();
        assert_eq!(
            states,
            [
                ("session:b", State::Working, Some(Agent::Claude), true),
                ("session:a", State::Stopped, Some(Agent::Codex), true),
                ("session:c", State::Unknown, None, false),
            ]
        );
    }

    #[test]
    fn folders_that_are_gone_are_not_offered() {
        let graph = graph("folders");
        let found = folders(&graph.store().conn).unwrap();
        assert_eq!(found, [Folder { project: "me/new".into(), path: "/".into() }]);
    }

    #[test]
    fn paging_reads_every_message_once_and_in_order() {
        let graph = graph("page");
        let store = graph.store();
        let page = |place| messages(&store.conn, "session:a", place).unwrap();
        let mut all = page(Place::Latest);
        assert_eq!(all.messages.last().unwrap().body, "note 149 about coupons");
        while all.older {
            let mut before = page(Place::Before(all.messages[0].key));
            before.messages.append(&mut all.messages);
            all = before;
        }
        let bodies: Vec<_> = all.messages.iter().map(|m| m.body.clone()).collect();
        assert_eq!(bodies, (0..150).map(|i| format!("note {i} about coupons")).collect::<Vec<_>>());

        let middle = page(Place::Around(all.messages[75].key));
        assert!(middle.older && middle.newer);
        assert_eq!(middle.messages[59].body, "note 75 about coupons");
        let end = page(Place::After(all.messages[140].key));
        assert_eq!((end.messages.len(), end.newer), (9, false));
    }

    #[test]
    fn search_finds_messages_commits_and_half_typed_words() {
        let graph = graph("search");
        let hits = graph.search("coup").unwrap();
        assert_eq!((hits[0].kind.as_str(), hits[0].message), ("commit", None));
        assert_eq!(hits.len(), 51);
        assert!(hits[1].text.contains("\u{2}coupons\u{3}"), "{}", hits[1].text);
        assert_eq!(graph.search("note 7 coupons").unwrap()[0].session, "session:a");
        for nothing in ["", "c", "\" OR *", "user", "zebra"] {
            assert!(graph.search(nothing).unwrap().is_empty(), "{nothing}");
        }
    }

    #[test]
    fn commits_are_split_into_hash_and_message() {
        let graph = graph("commits");
        let store = graph.store();
        let commits = commits(&store.conn, "session:a").unwrap();
        assert_eq!((commits[0].hash.as_str(), commits[0].message.as_str()), ("1a2b3c4", "Add coupons"));
        assert!(files(&store.conn, "session:a").unwrap().is_empty());
    }
}
