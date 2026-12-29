//! What a person wants to have done later, by project. A wish is no node, so no teammate gets it and no search finds it.
//! The person's own devices tell each other, and of two versions the later one counts (ADR 0037).

use super::facts::ago;
use super::{ANSWER, LONGEST_TASK, NOTHING, Store, line, quote};
use crate::error::Res;
use crate::ingest::Ingester;
use crate::{alone, attached, live, mcp, pictures};
use rusqlite::{Connection, Result, Row, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Private to this person, unlike the nodes and edges.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS wish(
  id TEXT PRIMARY KEY, project TEXT NOT NULL, text TEXT NOT NULL, writer TEXT NOT NULL, at INTEGER NOT NULL,
  changed INTEGER NOT NULL, place INTEGER NOT NULL, placed INTEGER NOT NULL
) WITHOUT ROWID;
";

/// Between two wishes, so that one can go between them and no other has to change.
const GAP: i64 = 1 << 32;
/// No clock says more milliseconds, and the sum of many wishes still is a number.
const LATEST: i64 = 1 << 45;
const LONGEST_NAME: usize = 100;

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Wish {
    pub id: String,
    /// By its name, which is the same on all devices.
    pub project: String,
    /// Empty once it is gone. The row stays, so that a device that was offline hears of it.
    pub text: String,
    /// The agent session that wrote it. Empty for the person.
    pub writer: String,
    /// In seconds since 1970, like nothing else here: the next ones are in milliseconds.
    pub at: i64,
    /// When its words or its project were last changed.
    pub changed: i64,
    /// The lower, the sooner.
    pub place: i64,
    pub placed: i64,
}

impl Wish {
    /// Whether one from another device can be true.
    pub fn is_sound(&self) -> bool {
        let id = self.id.len() == 32 && self.id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));
        let names = self.project.len().max(self.writer.len()) <= 1000;
        let times = [self.at, self.changed, self.placed].iter().all(|at| (0..LATEST).contains(at));
        id && names && times && self.text.len() <= LONGEST_TASK && self.place.unsigned_abs() < 1 << 62
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as i64)
}

fn wish(r: &Row) -> Result<Wish> {
    Ok(Wish {
        id: r.get(0)?,
        project: r.get(1)?,
        text: r.get(2)?,
        writer: r.get(3)?,
        at: r.get(4)?,
        changed: r.get(5)?,
        place: r.get(6)?,
        placed: r.get(7)?,
    })
}

fn checked(text: &str) -> Res<String> {
    let text = pictures::cleaned(text.trim());
    match text.len() {
        0 => Err("A wish needs words".into()),
        LONGEST_TASK.. => Err(format!("A wish can have {LONGEST_TASK} bytes at most").into()),
        _ => Ok(text),
    }
}

pub(super) fn clean_wishes(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare("SELECT id, text FROM wish")?;
    for (id, text) in stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>>>()? {
        conn.execute("UPDATE wish SET text = ?2 WHERE id = ?1", [&id, &pictures::cleaned(&text)])?;
    }
    Ok(())
}

/// When a folder gets a remote, its project has another name from then on.
pub(crate) fn moved(tx: &Connection, old: &str, new: &str) -> Result<()> {
    if old != alone::PROJECT {
        tx.prepare_cached(
            "UPDATE wish SET project = ?2, changed = max(?3, changed + 1) WHERE project = ?1 AND ?1 <> ?2
               AND NOT EXISTS (SELECT 1 FROM node WHERE kind = 'project' AND label = ?1)",
        )?
        .execute(params![old, new, now()])?;
    }
    Ok(())
}

impl Store {
    /// The next one first.
    pub fn wishes(&self) -> Result<Vec<Wish>> {
        let mut all = self.all_wishes()?;
        all.retain(|wish| !wish.text.is_empty());
        Ok(all)
    }

    /// With those that are gone.
    pub fn all_wishes(&self) -> Result<Vec<Wish>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, project, text, writer, at, changed, place, placed FROM wish ORDER BY place, at, id",
        )?;
        stmt.query_map([], wish)?.collect()
    }

    /// Only grows, and is the same on two devices that have the same wishes.
    pub fn wishes_at(&self) -> Result<i64> {
        self.conn.query_row("SELECT coalesce(sum(changed + placed), 0) FROM wish", [], |r| r.get(0))
    }

    /// At the end of the list. `writer` is empty for the person.
    pub fn add_wish(&self, project: &str, text: &str, writer: &str) -> Res<String> {
        let (id, text, now) = (pictures::random(), checked(text)?, now());
        self.conn.execute(
            "INSERT INTO wish SELECT ?1, ?2, ?3, ?4, ?5, ?6, coalesce(max(place), 0) + ?7, ?6 FROM wish",
            params![id, project, text, writer, now / 1000, now, GAP],
        )?;
        Ok(id)
    }

    /// New words or another project. One that is gone is back with it.
    pub fn keep_wish(&self, id: &str, project: &str, text: &str) -> Res<()> {
        self.change_wish(id, project, &checked(text)?)
    }

    pub fn drop_wish(&self, id: &str) -> Res<()> {
        self.change_wish(id, "", "")
    }

    fn change_wish(&self, id: &str, project: &str, text: &str) -> Res<()> {
        self.conn.execute(
            "UPDATE wish SET project = ?2, text = ?3, changed = max(?4, changed + 1)
             WHERE id = ?1 AND (project <> ?2 OR text <> ?3)",
            params![id, project, text, now()],
        )?;
        Ok(())
    }

    /// None is the end.
    pub fn move_wish(&self, id: &str, before: Option<&str>) -> Res<()> {
        let tx = self.conn.unchecked_transaction()?;
        let mut all: Vec<_> = self.wishes()?.into_iter().map(|wish| (wish.id, wish.place)).collect();
        let Some(from) = all.iter().position(|(one, _)| one == id) else { return Ok(()) };
        all.remove(from);
        let to = before.and_then(|before| all.iter().position(|(one, _)| one == before)).unwrap_or(all.len());
        if to == from {
            return Ok(());
        }
        let after = to.checked_sub(1).map(|ix| all[ix].1);
        let place = match (after, all.get(to).map(|(_, place)| *place)) {
            (Some(after), Some(next)) => after + (next - after) / 2,
            (Some(after), None) => after + GAP,
            (None, next) => next.unwrap_or(0) - GAP,
        };
        let put = |id: &str, place: i64| {
            let sql = "UPDATE wish SET place = ?2, placed = max(?3, placed + 1) WHERE id = ?1";
            self.conn.prepare_cached(sql)?.execute(params![id, place, now()])
        };
        if after == Some(place) {
            // No room is left between the two, or two devices gave them the same place.
            all.insert(to, (id.into(), 0));
            for (nr, (id, _)) in all.iter().enumerate() {
                put(id, (nr as i64 + 1) * GAP)?;
            }
        } else {
            put(id, place)?;
        }
        Ok(tx.commit()?)
    }

    /// One as another own device has it. Its words and its place count apart, so that neither undoes the other.
    pub fn merge_wish(&self, wish: &Wish) -> Res<()> {
        let text = if wish.text.is_empty() { String::new() } else { checked(&wish.text)? };
        self.conn.execute(
            "INSERT INTO wish VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT(id) DO UPDATE SET
               project = iif(excluded.changed > changed, excluded.project, project),
               text = iif(excluded.changed > changed, excluded.text, text),
               changed = max(excluded.changed, changed),
               place = iif(excluded.placed > placed, excluded.place, place),
               placed = max(excluded.placed, placed)",
            params![wish.id, wish.project, text, wish.writer, wish.at, wish.changed, wish.place, wish.placed],
        )?;
        Ok(())
    }

    /// For an agent, which can add one and read them all, and do nothing else with them. Without the name of a project
    /// it is the one of `folder`.
    pub fn wish_of_agent(&self, text: &str, project: &str, folder: &Path) -> Res<String> {
        let project = if project.is_empty() {
            Ingester::new().project_of(self, folder)?
        } else {
            match &self.projects_like(project)?[..] {
                [one] => one.clone(),
                [] => return Err("No project has that name. Leave it out for the project of this folder.".into()),
                all => return Err(format!("Several projects fit. Name one of them:\n{}", all.join("\n")).into()),
            }
        };
        let session = mcp::asker().map(|id| self.about(&format!("session:{id}"))).transpose()?.flatten();
        let writer = session.map_or("an agent".into(), |(_, title, _)| line(&title, LONGEST_NAME));
        self.add_wish(&project, text, &writer)?;
        Ok(format!(
            "It is on the wish list of the project {}. Your person starts it when they want it. Do not start it yourself.",
            line(&project, LONGEST_NAME)
        ))
    }

    /// The one with exactly that name, or all with it in theirs.
    fn projects_like(&self, name: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT label FROM node WHERE kind = 'project' AND instr(lower(label), lower(?1)) > 0 ORDER BY label",
        )?;
        let mut all = stmt.query_map([name], |r| r.get(0))?.collect::<Result<Vec<String>>>()?;
        if let Some(ix) = all.iter().position(|one| one == name) {
            all = vec![all.swap_remove(ix)];
        }
        Ok(all)
    }

    /// `project` matches part of its name.
    pub fn read_wishes(&self, project: &str) -> Result<String> {
        let mut out = String::new();
        let fits = |wish: &Wish| wish.project.to_lowercase().contains(&project.to_lowercase());
        for (nr, wish) in self.wishes()?.iter().filter(|wish| fits(wish)).enumerate() {
            let writer = if wish.writer.is_empty() { "the person" } else { &wish.writer };
            let about = format!(
                "project: {}\nwritten by: {}, {}\n{}",
                line(&wish.project, LONGEST_NAME),
                line(writer, LONGEST_NAME),
                ago(&live::written(wish.at * 1000).unwrap_or_default()),
                pictures::noted(&wish.text)
            );
            let one = format!("## Wish {}\n{}\n", nr + 1, quote(&about));
            if out.len() + one.len() > ANSWER {
                out += "Later wishes were left out to keep this answer short. Ask for one project.\n";
                break;
            }
            out += &one;
        }
        Ok(if out.is_empty() { NOTHING.into() } else { out })
    }

    /// So that the pictures and files of a wish are not cleaned up with old ones.
    pub fn keep_files_of_wishes(&self, data: &Path) -> Result<()> {
        for wish in self.wishes()? {
            for (_, copy) in attached::pack(data, &wish.text).map(|(_, files)| files).unwrap_or_default() {
                let _ =
                    std::fs::File::options().write(true).open(copy).map(|file| file.set_modified(SystemTime::now()));
            }
        }
        Ok(())
    }
}

impl Ingester {
    fn project_of(&mut self, store: &Store, folder: &Path) -> Res<String> {
        // Some programs start their MCP servers in the root folder.
        if folder.parent().is_none() {
            return Ok(alone::PROJECT.into());
        }
        let tx = Transaction::new_unchecked(&store.conn, TransactionBehavior::Immediate)?;
        let project = self.project(&tx, &folder.to_string_lossy())?.label;
        tx.commit()?;
        Ok(project)
    }
}

#[cfg(test)]
mod tests;
