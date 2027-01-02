use super::computers::number;
use super::shares::{Shared, holds};
use crate::accounts::{self, Accounts};
use crate::error::Res;
use crate::ingest::Agent;
use crate::models::Choice;
use crate::store::{LATEST_TIME, Store, index_later, index_now, put_edge, put_node};
use crate::usage;
use rusqlite::{OptionalExtension, Result, Transaction, TransactionBehavior, params};
use std::borrow::Cow;

/// What is shared. A new kind or relation must be added here, or it stays on this computer.
/// An AgentMind that does not know it skips the whole row, so a row it knows must never get a new relation.
const KINDS: [&str; 6] = ["session", "message", "commit", "project", "subagent", "submessage"];
const LINKS: [(&str, &str, &str); 9] = [
    ("message", "said_in", "session"),
    ("session", "in", "project"),
    ("session", "edited", "file"),
    ("session", "committed", "commit"),
    ("submessage", "said_in", "subagent"),
    ("subagent", "part_of", "session"),
    ("subagent", "started_by", "subagent"),
    ("subagent", "edited", "file"),
    ("subagent", "committed", "commit"),
];
const MAX_BATCH_ROWS: usize = 2000;
const MAX_BATCH_BYTES: usize = 512 * 1024;
pub(super) const MAX_ROW_BYTES: usize = 1024 * 1024;
// shortcut: a session shares only its newest links up to this size, about 2,500 files, send links apart if too few.
const MAX_LINK_BYTES: usize = 256 * 1024;
/// Most we keep from one computer. 126,000 messages take about 200 MB.
pub(super) const MAX_HELD: i64 = 4 << 30;

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

/// A node together with the edges that start at it: its id, then label, body and time, or None once it was
/// removed, then the relation, target and time of each edge.
pub type Row = (String, Option<[String; 3]>, Vec<[String; 3]>);

#[derive(Debug, Default)]
pub struct Batch {
    pub rows: Vec<Row>,
    pub cursor: i64,
    pub more: bool,
}

impl Store {
    /// Fails for a computer that is not in the team.
    pub fn cursor(&self, peer: &str) -> Result<i64> {
        self.conn.query_row("SELECT cursor FROM computer WHERE id = ?1 AND NOT removed", [peer], |r| r.get(0))
    }

    /// Like `cursor`, but goes back to rows whose time was too far ahead when they came. Once that time is here, they
    /// are read again and get it. Not sooner, or they would stand above the real work until then.
    pub fn resume(&mut self, peer: &str) -> Result<i64> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let key = format!("ahead:{}", number(&tx, peer)?);
        let passed = format!(
            "SELECT substr(value, 1, instr(value, ' ') - 1) FROM meta WHERE key = ?1 AND substr(value, instr(value, ' ') + 1) <= {NOW}"
        );
        if let Some(from) = tx.query_row(&passed, [&key], |r| r.get::<_, String>(0)).optional()? {
            tx.execute("UPDATE computer SET cursor = min(cursor, CAST(?2 AS INTEGER)) WHERE id = ?1", [peer, &from])?;
            tx.execute("DELETE FROM meta WHERE key = ?1", [&key])?;
        }
        tx.commit()?;
        self.cursor(peer)
    }

    pub fn changes(&mut self, after: i64) -> Result<Batch> {
        self.changes_as(&Shared::Everything, after)
    }

    /// What `device` gets of the changes: only its projects when its person chose some (ADR 0055).
    pub fn changes_for(&mut self, device: &str, after: i64) -> Result<Batch> {
        let shared = self.shared_with(device);
        self.changes_as(&shared, after)
    }

    fn changes_as(&mut self, shared: &Shared, after: i64) -> Result<Batch> {
        let only = shared.projects();
        let tx = self.conn.transaction()?;
        let last: i64 = tx.query_row("SELECT coalesce(max(seq), 0) FROM change", [], |r| r.get(0))?;
        let mut out = Batch { cursor: last.max(after), ..Batch::default() };
        // The accounts of this computer stay unnamed for a device that gets only some projects.
        let known = accounts::added(&tx).filter(|_| only.is_none());
        let mut stmt = tx.prepare_cached("SELECT seq, id FROM change WHERE seq > ?1 ORDER BY seq")?;
        let mut found = stmt.query([after])?;
        let (mut bytes, mut count) = (0, 0);
        while let Some(r) = found.next()? {
            let mut row = read_row(&tx, &r.get::<_, String>(1)?)?;
            count += 1;
            // A removal names nothing that could still be looked up, so it cannot be told apart.
            let hidden = only.is_some_and(|only| row.1.is_none() || !holds(&tx, only, &row.0).unwrap_or(false));
            if let Some(only) = only {
                row.2.retain(|[rel, target, _]| match rel.as_str() {
                    "in" => only.contains(target),
                    "edited" => only.iter().any(|project| in_project(project, target)),
                    "started_by" => holds(&tx, only, target).unwrap_or(false),
                    _ => true,
                });
            }
            tell_agent(&tx, &mut row, known.as_ref())?;
            bytes += size(&row);
            // The peer would skip anything else.
            if !hidden && valid(&row) {
                out.rows.push(row);
            }
            if bytes >= MAX_BATCH_BYTES || count >= MAX_BATCH_ROWS {
                (out.cursor, out.more) = (r.get(0)?, true);
                break;
            }
        }
        Ok(out)
    }

    /// Stores a batch of a peer's own rows together with how far we got, so a cut connection loses nothing.
    /// `peer` must come from the connection, because it decides whose rows these are.
    pub fn apply(&mut self, peer: &str, batch: &Batch) -> Res<()> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n = number(&tx, peer)?;
        let (now, limit): (String, String) =
            tx.query_row(&format!("SELECT {NOW}, {LATEST_TIME}"), [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let (mut grown, mut ahead) = (0, String::new());
        index_later(&tx)?;
        for row in batch.rows.iter().filter(|row| valid(row)) {
            let mut row = Cow::Borrowed(row);
            let latest = times(&row).max().unwrap_or_default();
            // One of the two clocks is wrong. As something that happens now, it does not stay the newest for good.
            if latest >= limit.as_str() {
                ahead = ahead.max(latest.into());
                let (_, text, links) = row.to_mut();
                let times = text.iter_mut().map(|[_, _, at]| at).chain(links.iter_mut().map(|[_, _, at]| at));
                times.filter(|at| **at >= limit).for_each(|at| at.clone_from(&now));
            }
            grown += store_row(&tx, n, &row)?;
        }
        if !ahead.is_empty() {
            tx.execute(
                "INSERT INTO meta SELECT 'ahead:' || n, cursor || ' ' || ?2 FROM computer WHERE n = ?1
                 ON CONFLICT(key) DO UPDATE SET value = substr(value, 1, instr(value, ' ')) || max(substr(value, instr(value, ' ') + 1), ?2)",
                params![n, ahead],
            )?;
        }
        index_now(&tx)?;
        let held: i64 = tx.query_row(
            "UPDATE computer SET held = held + ?2, cursor = ?3, synced_at = iif(?4, synced_at, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             WHERE n = ?1 RETURNING held",
            params![n, grown, batch.cursor, batch.more],
            |r| r.get(0),
        )?;
        if held > MAX_HELD {
            return Err("it has sent more than the 4 GB that AgentMind keeps from one computer".into());
        }
        Ok(tx.commit()?)
    }
}

fn read_row(tx: &Transaction, id: &str) -> Result<Row> {
    let text = tx
        .prepare_cached("SELECT label, body, at FROM node WHERE id = ?1")?
        .query_row([id], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]))
        .optional()?;
    let (mut links, mut bytes) = (Vec::new(), 0);
    let mut stmt =
        tx.prepare_cached("SELECT rel, dst, at FROM edge WHERE src = ?1 AND rel <> 'from' ORDER BY at DESC")?;
    let mut found = stmt.query([id])?;
    while let Some(r) = found.next()?.filter(|_| text.is_some()) {
        let link: [String; 3] = [r.get(0)?, r.get(1)?, r.get(2)?];
        bytes += link.iter().map(String::len).sum::<usize>();
        if bytes > MAX_LINK_BYTES {
            break;
        }
        links.push(link);
    }
    Ok((id.into(), text, links))
}

/// Which agent a session has. Only the name of its transcript says that, and that stays here, so it goes along as the
/// third line of the session's body, after the model and the effort. The lines after it say how many tokens it used.
/// `known` names the accounts in the lines, as `accounts::added`.
fn tell_agent(tx: &Transaction, (id, text, _): &mut Row, known: Option<&Accounts>) -> Result<()> {
    let (Some(session), Some([_, body, _])) = (id.strip_prefix("session:"), text) else { return Ok(()) };
    let path: Option<String> = tx
        .prepare_cached("SELECT path FROM source WHERE session = ?1 LIMIT 1")?
        .query_row([session], |r| r.get(0))
        .optional()?;
    if let Some(path) = path {
        let Choice { model, effort, .. } = Choice::from_body(body);
        let mut lines =
            vec![model.unwrap_or_default(), effort.unwrap_or_default(), Agent::of_source(&path).name().into()];
        lines.extend(usage::tell(tx, id, &known.map(|known| known.logins_of(&path)).unwrap_or_default())?);
        *body = lines.join("\n");
    }
    Ok(())
}

/// None from an older AgentMind.
pub fn told_agent(body: &str) -> Option<Agent> {
    body.split('\n').nth(2).and_then(Agent::named)
}

/// Returns by how many bytes the graph grew.
fn store_row(tx: &Transaction, n: i64, row: &Row) -> Result<i64> {
    let (id, kind) = (stored_id(n, &row.0), kind_of(&row.0));
    let old = read_row(tx, &id)?;
    let mut counted = 0;
    tx.prepare_cached("DELETE FROM edge WHERE src = ?1")?.execute([&id])?;
    if let Some([label, body, at]) = &row.1 {
        let mut body = body.clone();
        if kind == "session" {
            let end = body.match_indices('\n').nth(2).map_or(body.len(), |(end, _)| end);
            let told = body.split_off(end);
            counted = usage::hear(tx, &id, told_agent(&body), told.lines())?;
        }
        put_node(tx, &id, kind, label, &body, at)?;
        // `put_node` keeps the later time, but the owner knows best. Without one from the owner, ours stays.
        tx.prepare_cached("UPDATE node SET at = ?2 WHERE id = ?1 AND at <> ?2 AND ?2 <> ''")?.execute([&id, at])?;
        if kind == "session" {
            put_edge(tx, &id, "from", &format!("teammate:@{n}"), "")?;
        }
    } else {
        // Its tokens stay, as on the computer where it was deleted (ADR 0021).
        tx.prepare_cached("DELETE FROM node WHERE id = ?1")?.execute([&id])?;
    }
    for [rel, target, at] in &row.2 {
        let stored = stored_id(n, target);
        let had = || old.2.iter().find(|[r, t, _]| r == rel && *t == stored).map_or(at, |[_, _, at]| at);
        let at = if at.is_empty() { had() } else { at };
        if let Some(label) = label_of(target) {
            put_node(tx, &stored, kind_of(target), label, "", at)?;
        }
        put_edge(tx, &id, rel, &stored, at)?;
    }
    for [_, target, _] in old.2.iter().filter(|[_, target, _]| label_of(target).is_some()) {
        tx.prepare_cached("DELETE FROM node WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM edge WHERE dst = ?1)")?
            .execute([target])?;
    }
    Ok(size(&read_row(tx, &id)?) as i64 - size(&old) as i64 + 200 * counted)
}

/// `file:<name>:<path>` of `project:<name>`.
fn in_project(project: &str, file: &str) -> bool {
    let (Some(name), Some(rest)) = (project.strip_prefix("project:"), file.strip_prefix("file:")) else { return false };
    rest.strip_prefix(name).is_some_and(|path| path.starts_with(':'))
}

fn times((_, text, links): &Row) -> impl Iterator<Item = &str> {
    text.iter().map(|[_, _, at]| at.as_str()).chain(links.iter().map(|[_, _, at]| at.as_str()))
}

fn valid(row: &Row) -> bool {
    let (id, text, links) = row;
    let kind = kind_of(id);
    let time = |at: &str| at.is_empty() || (at.len() <= 40 && at.is_ascii() && at.as_bytes()[0].is_ascii_digit());
    KINDS.contains(&kind)
        && !is_shared(id)
        && size(row) <= MAX_ROW_BYTES
        && (text.is_some() || links.is_empty())
        && times(row).all(time)
        && links.iter().all(|[rel, target, _]| LINKS.contains(&(kind, rel, kind_of(target))))
}

/// Bytes, with some room for what the tables and their indexes add. Nothing is kept of a removed row.
fn size((id, text, links): &Row) -> usize {
    let Some(text) = text else { return 0 };
    let bytes = |parts: &[String; 3]| parts.iter().map(String::len).sum::<usize>();
    200 + id.len() + bytes(text) + links.iter().map(|link| 100 + 2 * bytes(link)).sum::<usize>()
}

pub(super) fn kind_of(id: &str) -> &str {
    id.split_once(':').map_or("", |(kind, _)| kind)
}

fn is_shared(id: &str) -> bool {
    ["project:", "file:"]
        .iter()
        .any(|kind| id.strip_prefix(kind).is_some_and(|name| !name.starts_with("local/") && !name.starts_with('@')))
}

fn stored_id(n: i64, id: &str) -> String {
    match id.split_once(':') {
        Some((kind, name)) if !is_shared(id) => format!("{kind}:@{n}/{name}"),
        _ => id.into(),
    }
}

/// The label of a shared project or of any file, which is part of its id: `file:<project>:<path>`.
fn label_of(id: &str) -> Option<&str> {
    match id.split_once(':')? {
        ("file", name) => name.split_once(':').map(|(_, path)| path),
        ("project", name) if is_shared(id) => Some(name),
        _ => None,
    }
}
