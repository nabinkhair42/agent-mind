//! What stands as a suggested task in the conversation of a session (ADR 0042): those of Claude's app, and what an agent
//! asks to start with `agentmind start`. Here is what the person clicked, so that each starts once, on whichever device.

use crate::Res;
use crate::approval::{Approval, What, approvals};
use agentmind::store::Store;
use agentmind::suggested::{Stage, Suggestion};
use rusqlite::{OptionalExtension, params};

/// A row is there from the click on. One of an approval also has its text, because the approval goes with its answer.
const CLICKED: &str = "CREATE TABLE IF NOT EXISTS suggestion_click(
  id TEXT PRIMARY KEY, session TEXT NOT NULL, began TEXT, -- the session, which can be deleted since
  why TEXT, -- it did not begin
  gone INTEGER NOT NULL DEFAULT 0, -- the person put it away
  at TEXT, title TEXT, brief TEXT)";

/// The id of an approval as a suggestion.
const APPROVAL: &str = "approval:";

const CUT_OFF: &str =
    "AgentMind was closed while it started. Look at the board whether it is there before you start it again.";

fn of_approval(approval: &Approval) -> Option<(String, Suggestion)> {
    let (What::Start(_), Some(plan)) = (&approval.what, &approval.plan) else { return None };
    let title = plan.task.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let suggestion = Suggestion {
        id: approval_id(approval.id),
        after: String::new(),
        title: title.into(),
        brief: plan.task.clone(),
        plan: Some(plan.clone()),
        stage: Stage::Open,
    };
    Some((approval.at.clone(), suggestion))
}

pub fn approval_id(id: i64) -> String {
    format!("{APPROVAL}{id}")
}

/// The oldest first. `session` is the agent's own id of one of this device.
pub fn suggestions(store: &Store, session: &str) -> Res<Vec<Suggestion>> {
    store.conn.execute_batch(CLICKED)?;
    let node = format!("session:{session}");
    let mut all: Vec<(String, Suggestion)> = Vec::new();
    for one in store.suggested(&node)? {
        let stage = match clicked(store, &one.id)? {
            Some(Click::Began(node)) => Stage::Began(node),
            Some(Click::Gone) => continue,
            Some(Click::Starting) => Stage::Starting,
            _ if one.dismissed => continue,
            failed => match one.began {
                Some(session) => session.map_or(Stage::BeganThere, Stage::Began),
                None if one.expired => Stage::Expired,
                None if one.how.away => Stage::OnlyThere,
                None => failed.map_or(Stage::Open, |click| match click {
                    Click::Failed(why) => Stage::Failed(why),
                    _ => Stage::Open,
                }),
            },
        };
        let Some(after) = store.answer_at(&node, &one.at)? else { continue };
        all.push((one.at, Suggestion { id: one.id, after, title: one.title, brief: one.brief, plan: None, stage }));
    }
    let asked = approvals(store)?;
    for (at, mut one) in asked.iter().filter(|one| one.session == session).filter_map(of_approval) {
        if clicked(store, &one.id)?.is_none()
            && let Some(after) = store.answer_at(&node, &at)?
        {
            one.after = after;
            all.push((at, one));
        }
    }
    let sql = "SELECT id, at, title, brief FROM suggestion_click WHERE session = ?1 AND at IS NOT NULL AND NOT gone";
    let answered = store
        .conn
        .prepare_cached(sql)?
        .query_map([session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<Vec<(String, String, String, String)>, _>>()?;
    for (id, at, title, brief) in answered {
        let stage = match clicked(store, &id)? {
            Some(Click::Began(node)) => Stage::Began(node),
            _ => Stage::Starting,
        };
        let Some(after) = store.answer_at(&node, &at)? else { continue };
        all.push((at, Suggestion { id, after, title, brief, plan: None, stage }));
    }
    all.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(all.into_iter().map(|(_, one)| one).collect())
}

enum Click {
    Starting,
    Failed(String),
    Began(String),
    Gone,
}

fn clicked(store: &Store, id: &str) -> Res<Option<Click>> {
    let sql = "SELECT gone, why, began FROM suggestion_click WHERE id = ?1";
    let row = |r: &rusqlite::Row| {
        let (gone, why, began): (bool, Option<String>, Option<String>) = (r.get(0)?, r.get(1)?, r.get(2)?);
        Ok(match (began, why) {
            (Some(node), _) => Click::Began(node),
            _ if gone => Click::Gone,
            (_, Some(why)) => Click::Failed(why),
            _ => Click::Starting,
        })
    };
    Ok(store.conn.prepare_cached(sql)?.query_row([id], row).optional()?)
}

/// False when somebody was faster, here or on another device: then nothing may start.
pub fn click(store: &Store, session: &str, id: &str, approval: Option<&Approval>) -> Res<bool> {
    store.conn.execute_batch(CLICKED)?;
    let (at, one) = approval.and_then(of_approval).unzip();
    let (title, brief) = one.map(|one| (one.title, one.brief)).unzip();
    let sql = "INSERT INTO suggestion_click(id, session, at, title, brief) VALUES (?1, ?2, ?3, ?4, ?5)
               ON CONFLICT(id) DO UPDATE SET why = NULL WHERE why IS NOT NULL AND NOT gone";
    Ok(store.conn.execute(sql, params![id, session, at, title, brief])? > 0)
}

/// `node` is the session, with `session:`.
pub fn click_began(store: &Store, id: &str, node: &str) -> Res<()> {
    store.conn.execute("UPDATE suggestion_click SET began = ?2 WHERE id = ?1", [id, node])?;
    Ok(())
}

/// An approval has its answer then, and its agent asks again when it wants to.
pub fn click_failed(store: &Store, id: &str, why: &str) -> Res<()> {
    if id.starts_with(APPROVAL) {
        store.conn.execute("DELETE FROM suggestion_click WHERE id = ?1", [id])?;
    } else {
        store.conn.execute("UPDATE suggestion_click SET why = ?2 WHERE id = ?1", [id, why])?;
    }
    Ok(())
}

/// Nothing starts any more from a suggestion that the person put away, and one that began stays.
pub fn put_away(store: &Store, session: &str, id: &str) -> Res<()> {
    store.conn.execute_batch(CLICKED)?;
    let sql = "INSERT INTO suggestion_click(id, session, gone) VALUES (?1, ?2, 1)
               ON CONFLICT(id) DO UPDATE SET gone = 1 WHERE why IS NOT NULL";
    store.conn.execute(sql, [id, session])?;
    Ok(())
}

/// When the engine begins, nothing can be starting.
pub fn starts_cut_off(store: &Store) -> Res<()> {
    store.conn.execute_batch(CLICKED)?;
    let lost = "why IS NULL AND NOT gone AND began IS NULL";
    store.conn.execute(&format!("DELETE FROM suggestion_click WHERE at IS NOT NULL AND {lost}"), [])?;
    store.conn.execute(&format!("UPDATE suggestion_click SET why = ?1 WHERE {lost}"), [CUT_OFF])?;
    Ok(())
}

/// The words that a deleted session has here. The clicks stay: a copy of the session can have the same suggestions.
pub(crate) fn forget(store: &Store, session: &str) -> Res<()> {
    store.conn.execute_batch(CLICKED)?;
    store.conn.execute("DELETE FROM suggestion_click WHERE session = ?1 AND at IS NOT NULL", [session])?;
    Ok(())
}

#[cfg(test)]
mod tests;
