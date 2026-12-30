//! Tasks that a session suggests and the person may start. Claude's app shows them as cards: each is a call of a tool of that
//! app, and only its transcript tells what became of it. Private to this computer, like `source`.

use crate::models::Choice;
use crate::rollout::is_id;
use crate::secrets::clean;
use crate::steps;
use crate::store::{Store, clip};
use regex::{Regex, bytes};
use rusqlite::{Connection, OptionalExtension, Result, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS suggested(
  owner TEXT NOT NULL, call TEXT NOT NULL, at TEXT NOT NULL, title TEXT NOT NULL, brief TEXT NOT NULL, how TEXT NOT NULL,
  task TEXT, -- the app's own id of it, NULL until the app took it
  asked TEXT, -- the call with which the agent itself began it
  became TEXT, -- dismissed, or the app's own id of the session that began
  PRIMARY KEY(owner, call)) WITHOUT ROWID;
-- The sessions that Claude's app began for this one, by the app's own id, with which an answer links them. They stand
-- below it in the sidebar. Codex says it in the new session: there the id is 'thread …', and `session` the one that began it.
CREATE TABLE IF NOT EXISTS app_session(
  owner TEXT NOT NULL, id TEXT NOT NULL, title TEXT NOT NULL, at TEXT NOT NULL,
  session TEXT, -- the id of Claude Code, NULL until the app told it
  PRIMARY KEY(owner, id)) WITHOUT ROWID;
";

const DISMISSED: &str = "dismissed";

/// What comes of a suggestion when the person starts it. They can see all of this before.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Plan {
    pub task: String,
    /// `Agent::name`.
    pub agent: String,
    /// Its id. None: the usual one.
    pub account: Option<String>,
    /// Empty for this device.
    pub computer: String,
    pub device: String,
    pub folder: String,
    pub project: String,
    /// A new worktree with this name.
    pub worktree: Option<String>,
    pub choice: Choice,
    /// Empty when the agent decides.
    pub mode: String,
    pub model: String,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Stage {
    Open,
    Starting,
    /// With the reason. It can be started again.
    Failed(String),
    /// The session, with `session:`.
    Began(String),
    /// In Claude's app, and nobody here knows which session that is.
    BeganThere,
    /// Only Claude's app can start it, because it is for another place, such as the cloud.
    OnlyThere,
    Expired,
}

impl Stage {
    pub fn starts(&self) -> bool {
        matches!(self, Self::Open | Self::Failed(_))
    }
}

/// Its texts are those of an agent, and went through the secret filter.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: String,
    /// The node of the message below which it stands.
    pub after: String,
    pub title: String,
    pub brief: String,
    /// None until somebody asked for it.
    pub plan: Option<Plan>,
    pub stage: Stage,
}

/// What Claude's app and our own `agentmind start` left in the conversation of a session.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Told {
    pub tasks: Vec<Suggestion>,
    /// The app's id of a session, as a link has it, and the session, with `session:`.
    pub links: Vec<(String, String)>,
}

impl Told {
    /// For what another computer sent.
    pub fn checked(self) -> Self {
        Self { tasks: self.tasks.into_iter().map(Suggestion::checked).collect(), ..self }
    }
}

impl Suggestion {
    pub fn checked(self) -> Self {
        let stage = match self.stage {
            Stage::Failed(why) => Stage::Failed(clip(&clean(&why), 300)),
            stage => stage,
        };
        Self { title: clip(&clean(&self.title), TITLE), brief: clean(&self.brief), stage, ..self }
    }
}

const TITLE: usize = 200;

/// The wishes of the agent about how it starts.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct How {
    pub worktree: bool,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// It is for the cloud, another computer or another folder.
    pub away: bool,
}

/// One of Claude's app, as its transcript has it.
#[derive(Clone, PartialEq, Debug)]
pub struct Suggested {
    pub id: String,
    pub at: String,
    pub title: String,
    pub brief: String,
    pub how: How,
    pub dismissed: bool,
    /// None: it did not begin there. Some(None): it did, as a session that is not known here.
    pub began: Option<Option<String>>,
    /// After the seven days for which the app keeps it.
    pub expired: bool,
}

/// So that a row is looked at only when it can have something. `your proposal` stands in the reminder of the next message.
pub(crate) fn told(line: &[u8]) -> bool {
    static MARKS: LazyLock<bytes::Regex> =
        LazyLock::new(|| bytes::Regex::new("ccd_session__|task_id: task_|your proposal task_|local_").expect("valid"));
    MARKS.is_match(line)
}

/// `owner` is the session, with `session:`.
pub(crate) fn read(tx: &Transaction, owner: &str, row: &Value) -> Result<()> {
    static TASK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"task_id: (task_[\w-]+)").expect("a valid pattern"));
    static BEGAN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"The user started your proposal (task_[\w-]+)[^\n]{0,1000}? as session (local_[\w-]+)")
            .expect("a valid pattern")
    });
    static SESSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\blocal_[\w-]+").expect("a valid pattern"));
    // In an attachment the quotes are those of JSON.
    static ENDED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"The session \\?"([^\n]{0,300}?)\\?" you started \((local_[\w-]+)\)"#).expect("a valid pattern")
    });
    static ID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"Its Claude Code session is ([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})\b")
            .expect("a valid pattern")
    });
    if row["isSidechain"] == true {
        return Ok(());
    }
    let parts = || row["message"]["content"].as_array().into_iter().flatten();
    if row["type"] == "assistant" {
        for part in parts().filter(|part| part["type"] == "tool_use") {
            let (name, input) = (part["name"].as_str().unwrap_or_default(), &part["input"]);
            match name.strip_prefix("mcp__ccd_session__") {
                Some("start_session") => suggests(tx, owner, row, &part["id"], input)?,
                Some("dismiss_task") => {
                    tx.prepare_cached(
                        "UPDATE suggested SET became = ?3 WHERE owner = ?1 AND task = ?2 AND became IS NULL",
                    )?
                    .execute(params![owner, input["task_id"].as_str(), DISMISSED])?;
                }
                _ => {}
            }
        }
        return Ok(());
    }
    let at = row["timestamp"].as_str().unwrap_or_default();
    let linked = |id: &str, title: &str, at: &str, session: Option<&str>| {
        let sql = "INSERT INTO app_session(owner, id, title, at, session) VALUES (?1, ?2, ?3, ?4, ?5)
                   ON CONFLICT(owner, id) DO UPDATE SET session = coalesce(excluded.session, session)";
        tx.prepare_cached(sql)?.execute(params![owner, id, clip(&clean(title), TITLE), at, session]).map(drop)
    };
    let began = |task: &str, session: &str| {
        // It began after its task was suggested, and before anybody hears of it.
        let sql = "SELECT title, at FROM suggested WHERE owner = ?1 AND task = ?2";
        let known = |r: &rusqlite::Row| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?));
        if let Some((title, at)) = tx.prepare_cached(sql)?.query_row([owner, task], known).optional()? {
            linked(session, &title, &at, None)?;
        }
        // The agent can have taken its card away because of the start.
        let sql = "UPDATE suggested SET became = ?3 WHERE owner = ?1 AND task = ?2 AND (became IS NULL OR became = ?4)";
        tx.prepare_cached(sql)?.execute([owner, task, session, DISMISSED]).map(drop)
    };
    for part in parts().filter(|part| part["type"] == "tool_result" && part["is_error"] != true) {
        let (Some(call), said) = (part["tool_use_id"].as_str(), steps::texts(&part["content"])) else { continue };
        if let Some(task) = TASK.captures(&said) {
            tx.prepare_cached("UPDATE suggested SET task = ?3 WHERE owner = ?1 AND call = ?2")?
                .execute([owner, call, &task[1]])?;
        }
        let asked = "SELECT task FROM suggested WHERE owner = ?1 AND asked = ?2";
        let asked: Option<String> =
            tx.prepare_cached(asked)?.query_row([owner, call], |r| r.get(0)).optional()?.flatten();
        if let (Some(task), Some(session)) = (asked, SESSION.find(&said)) {
            began(&task, session.as_str())?;
        }
        // Only what the app's own tool gave back: any other one can quote the record of somebody else.
        let sql = "DELETE FROM app_session WHERE owner = ?1 AND id = 'call ' || ?2 RETURNING title, at";
        let started = |r: &rusqlite::Row| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?));
        let started = tx.prepare_cached(sql)?.query_row([owner, call], started).optional()?;
        if let (Some((title, at)), Some(session)) =
            (started.filter(|_| said.contains("Started session")), SESSION.find(&said))
        {
            linked(session.as_str(), &title, &at, None)?;
        }
    }
    // Not what a tool gave back, which can quote anything.
    let said = match row["type"].as_str() {
        Some("user") => steps::texts(&row["message"]["content"]),
        _ => row.to_string(),
    };
    for found in BEGAN.captures_iter(&said) {
        began(&found[1], &found[2])?;
    }
    let ended: Vec<_> = ENDED.captures_iter(&said).collect();
    for (n, found) in ended.iter().enumerate() {
        // Up to the next one, which has an id of its own.
        let from = found.get(0).map_or(0, |all| all.end());
        let to = ended.get(n + 1).and_then(|next| next.get(0)).map_or(said.len(), |next| next.start());
        if let Some(id) = ID.captures(&said[from..to]) {
            linked(&found[2], &found[1], at, Some(&id[1]))?;
        }
    }
    Ok(())
}

/// Codex writes into a new thread which one began it. A message from another thread has the same form and another name.
pub(crate) fn begun(tx: &Transaction, owner: &str, row: &Value) -> Result<()> {
    let p = &row["payload"];
    if p["type"] != "function_call_output"
        || p["name"] != "create_thread"
        || !matches!(p["namespace"].as_str(), Some("codex_tui" | "codex_app"))
    {
        return Ok(());
    }
    let said = steps::texts(&p["output"]);
    let by = said.strip_prefix("<codex_delegation>\n  <source_thread_id>").and_then(|said| said.split_once('<'));
    if let Some((by, _)) = by.filter(|(by, _)| is_id(by)) {
        // A fork repeats the row with its time, and so gets the same id.
        let at = row["timestamp"].as_str().unwrap_or_default();
        let sql = "INSERT OR REPLACE INTO app_session(owner, id, title, at, session) VALUES (?1, ?2, '', ?3, ?4)";
        tx.prepare_cached(sql)?.execute([owner, &format!("thread {at} {by}"), at, by])?;
    }
    Ok(())
}

fn suggests(tx: &Transaction, owner: &str, row: &Value, call: &Value, input: &Value) -> Result<()> {
    let text = |name: &str| input[name].as_str().map(str::trim).filter(|text| !text.is_empty());
    let Some(call) = call.as_str() else { return Ok(()) };
    if let Some(task) = text("proposal_id") {
        tx.prepare_cached("UPDATE suggested SET asked = ?3 WHERE owner = ?1 AND task = ?2")?
            .execute([owner, task, call])?;
    }
    let at = row["timestamp"].as_str().unwrap_or_default();
    if let Some(title) = text("title").filter(|_| input["initiation"] != "own_initiative") {
        // Until the app says which session that is.
        let sql = "INSERT OR REPLACE INTO app_session(owner, id, title, at) VALUES (?1, 'call ' || ?2, ?3, ?4)";
        tx.prepare_cached(sql)?.execute([owner, call, &clip(&clean(title), TITLE), at])?;
    }
    let Some(prompt) = text("prompt").filter(|_| input["initiation"] == "own_initiative") else { return Ok(()) };
    let title = clip(&clean(text("title").or(prompt.lines().next()).unwrap_or_default()), TITLE);
    let brief = text("background").map_or(prompt.into(), |more| format!("{prompt}\n\nBackground:\n{more}"));
    let some = |name: &str| text(name).map(String::from);
    let how = How {
        worktree: input["use_worktree"] == true,
        model: some("model"),
        effort: some("effort"),
        away: text("target").is_some_and(|target| target != "local")
            || ["cwd", "host", "preset", "environment", "repository"].iter().any(|name| text(name).is_some()),
    };
    tx.prepare_cached(
        "INSERT OR REPLACE INTO suggested(owner, call, at, title, brief, how) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![owner, call, at, title, clean(&brief), serde_json::to_string(&how).unwrap_or_default()])?;
    Ok(())
}

impl Store {
    /// The oldest first. `session` has `session:`.
    pub fn suggested(&self, session: &str) -> Result<Vec<Suggested>> {
        type Row = (String, String, String, String, String, Option<String>, bool);
        let all: Vec<Row> = self
            .conn
            .prepare_cached(
                "SELECT task, at, title, brief, how, became, at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-7 days')
                 FROM suggested WHERE owner = ?1 AND task IS NOT NULL ORDER BY at, call",
            )?
            .query_map([session], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
            })?
            .collect::<Result<_>>()?;
        all.into_iter()
            .map(|(id, at, title, brief, how, became, expired)| {
                let dismissed = became.as_deref() == Some(DISMISSED);
                let began = became.is_some() && !dismissed;
                let app = became.filter(|_| began).unwrap_or_default();
                let began = began.then(|| self.of_app(session, &app, &title, &at)).transpose()?;
                let how = serde_json::from_str(&how).unwrap_or_default();
                Ok(Suggested { id, at, title, brief, how, dismissed, began, expired })
            })
            .collect()
    }

    /// Those that are known here, each as the app calls it in the links of this session.
    pub fn app_sessions(&self, session: &str) -> Result<Vec<(String, String)>> {
        let sql = "SELECT id, title, at FROM app_session WHERE owner = ?1 AND id LIKE 'local%'";
        let all = self
            .conn
            .prepare_cached(sql)?
            .query_map([session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<Vec<(String, String, String)>>>()?;
        let known = all.into_iter().map(|(id, title, at)| Ok((self.of_app(session, &id, &title, &at)?, id)));
        let known = known.collect::<Result<Vec<_>>>()?;
        Ok(known.into_iter().filter_map(|(node, id)| Some((id, node?))).collect())
    }

    /// Each session that Claude's app or Codex began for another one, with that one, both with `session:`.
    /// With `guess` also those that only their title tells.
    pub fn app_starters(&self, guess: bool) -> Result<HashMap<String, String>> {
        // A fork has a copy of the record, so the session that was here first counts.
        // shortcut: the first scan reads by path and can take the fork, compare when their files were made if that matters.
        let sql = "SELECT a.id, a.owner, a.title, a.at, 'session:' || a.session FROM app_session a JOIN node n ON n.id = a.owner
                   WHERE a.id NOT LIKE 'call %' ORDER BY a.session IS NULL, n.rowid";
        let mut stmt = self.conn.prepare_cached(sql)?;
        let mut rows = stmt.query([])?;
        let (mut seen, mut certain) = (HashSet::new(), HashMap::new());
        let mut by_title: HashMap<String, Option<String>> = HashMap::new();
        while let Some(r) = rows.next()? {
            let (id, owner): (String, String) = (r.get(0)?, r.get(1)?);
            let codex = id.starts_with("thread ");
            if !seen.insert(id) {
                continue;
            }
            if let Some(session) = r.get(4)? {
                let (began, by) = if codex { (owner, session) } else { (session, owner) };
                certain.entry(began).or_insert(by);
            } else if guess
                && let Some(session) = self.began_there(&owner, &r.get::<_, String>(2)?, &r.get::<_, String>(3)?)?
            {
                // Two that began one with this title: nobody knows whose it is.
                by_title
                    .entry(session)
                    .and_modify(|by| *by = by.take().filter(|by| *by == owner))
                    .or_insert(Some(owner));
            }
        }
        for (session, by) in by_title {
            if let Some(by) = by {
                certain.entry(session).or_insert(by);
            }
        }
        Ok(certain)
    }

    /// `id` is the app's own.
    fn of_app(&self, by: &str, id: &str, title: &str, at: &str) -> Result<Option<String>> {
        let sql = "SELECT 'session:' || session FROM app_session WHERE owner = ?1 AND id = ?2 AND session IS NOT NULL";
        match self.conn.prepare_cached(sql)?.query_row([by, id], |r| r.get(0)).optional()? {
            Some(node) => Ok(Some(node)),
            None => self.began_there(by, title, at),
        }
    }

    /// The app names the new session after its task. None when several fit.
    fn began_there(&self, by: &str, title: &str, at: &str) -> Result<Option<String>> {
        let sql = "SELECT id FROM node n WHERE id IN (SELECT id FROM node INDEXED BY node_session_name WHERE kind = 'session' AND label = ?2
                                                   UNION SELECT session FROM called WHERE name = ?2)
                     AND at >= ?3 AND id <> ?1 AND id NOT LIKE 'session:@%'
                     AND (SELECT min(at) FROM edge WHERE dst = n.id AND rel = 'said_in') >= ?3 LIMIT 2";
        let mut stmt = self.conn.prepare_cached(sql)?;
        let mut all = stmt.query_map([by, title, at], |r| r.get(0))?.collect::<Result<Vec<String>>>()?;
        Ok(if all.len() == 1 { all.pop() } else { None })
    }

    /// The message with which the turn ends that ran at this time, or the last one until now. None before the first one.
    pub fn answer_at(&self, session: &str, at: &str) -> Result<Option<String>> {
        let sql = "SELECT n.id FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in'
                     AND e.at <= coalesce((SELECT min(ended) FROM turn_time WHERE owner = ?1 AND ended >= ?2), '~')
                     AND e.at < coalesce((SELECT min(q.at) FROM edge q JOIN node u ON u.id = q.src
                                          WHERE q.dst = ?1 AND q.rel = 'said_in' AND q.at > ?2 AND u.label = 'user'), '~')
                   ORDER BY e.at DESC, n.rowid DESC LIMIT 1";
        self.conn.prepare_cached(sql)?.query_row([session, at], |r| r.get(0)).optional()
    }
}

pub(crate) fn clean_suggested(conn: &Connection) -> Result<()> {
    let mut all = conn.prepare("SELECT owner, call, title, brief FROM suggested")?;
    let all = all
        .query_map([], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?]))?
        .collect::<Result<Vec<[String; 4]>>>()?;
    for [owner, call, title, brief] in all {
        conn.execute(
            "UPDATE suggested SET title = ?3, brief = ?4 WHERE owner = ?1 AND call = ?2",
            params![owner, call, clean(&title), clean(&brief)],
        )?;
    }
    let mut all = conn.prepare("SELECT owner, id, title FROM app_session")?;
    let all = all.query_map([], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]))?.collect::<Result<Vec<[String; 3]>>>()?;
    for [owner, id, title] in all {
        conn.execute("UPDATE app_session SET title = ?3 WHERE owner = ?1 AND id = ?2", [owner, id, clean(&title)])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
