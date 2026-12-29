//! Tasks that a session suggests and the person may start. Claude's app shows them as cards: each is a call of a tool of that
//! app, and only its transcript tells what became of it. Private to this computer, like `source`.

use crate::models::Choice;
use crate::secrets::clean;
use crate::steps;
use crate::store::{Store, clip};
use regex::{Regex, bytes};
use rusqlite::{Connection, OptionalExtension, Result, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS suggested(
  owner TEXT NOT NULL, call TEXT NOT NULL, at TEXT NOT NULL, title TEXT NOT NULL, brief TEXT NOT NULL, how TEXT NOT NULL,
  task TEXT, -- the app's own id of it, NULL until the app took it
  asked TEXT, -- the call with which the agent itself began it
  became TEXT, -- dismissed, or the app's own id of the session that began
  PRIMARY KEY(owner, call)) WITHOUT ROWID;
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
    /// How the person calls it. None when there is only one.
    pub account_name: Option<String>,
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

impl Suggestion {
    /// For one that another computer sent.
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
    let began = |task: &str, session: &str| {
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
    }
    // Not what a tool gave back, which can quote anything.
    let said = match row["type"].as_str() {
        Some("user") => steps::texts(&row["message"]["content"]),
        _ => row.to_string(),
    };
    for found in BEGAN.captures_iter(&said) {
        began(&found[1], &found[2])?;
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
    .execute(params![
        owner,
        call,
        row["timestamp"].as_str().unwrap_or_default(),
        title,
        clean(&brief),
        serde_json::to_string(&how).unwrap_or_default()
    ])?;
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
                let began = began.then(|| self.began_there(session, &title, &at)).transpose()?;
                let how = serde_json::from_str(&how).unwrap_or_default();
                Ok(Suggested { id, at, title, brief, how, dismissed, began, expired })
            })
            .collect()
    }

    /// The app names the new session after its task, and nothing else in the graph leads there. None when several fit.
    fn began_there(&self, by: &str, title: &str, at: &str) -> Result<Option<String>> {
        let sql = "SELECT id FROM node n WHERE kind = 'session' AND at >= ?3 AND id <> ?1 AND id NOT LIKE 'session:@%'
                     AND (label = ?2 OR EXISTS (SELECT 1 FROM called WHERE session = n.id AND name = ?2))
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
    Ok(())
}

#[cfg(test)]
mod tests;
