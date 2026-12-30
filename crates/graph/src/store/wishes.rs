//! What a session does once it is done with its work (ADR 0041). A wish is no node, so it is in no change for the team and no search
//! finds it. The connected devices tell each other, and of two versions the later one counts.

use super::facts::ago;
use super::{ANSWER, LONGEST_TASK, NOTHING, Store, line, quote};
use crate::error::Res;
use crate::live::seconds;
use crate::models::is_id;
use crate::{alone, attached, live, pictures};
use rusqlite::{Connection, OptionalExtension, Result, Row, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Private to this person, unlike the nodes and edges.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS wishes(
  id TEXT PRIMARY KEY, session TEXT NOT NULL, project TEXT NOT NULL, text TEXT NOT NULL, writer TEXT NOT NULL,
  at INTEGER NOT NULL, changed INTEGER NOT NULL, place INTEGER NOT NULL, placed INTEGER NOT NULL,
  allowed INTEGER NOT NULL, now INTEGER NOT NULL, paused INTEGER NOT NULL, ran INTEGER NOT NULL
) WITHOUT ROWID;
";
const COLUMNS: &str = "id, session, project, text, writer, at, changed, place, placed, allowed, now, paused, ran";

/// Between two wishes, so that one can go between them and no other has to change.
const GAP: i64 = 1 << 32;
/// No clock says more milliseconds, and the sum of many wishes still is a number.
const LATEST: i64 = 1 << 45;
const LONGEST_NAME: usize = 100;
/// How long a free session says nothing until its last words count as the end of its turn: in seconds, when its agent does
/// not write that end down, and when it mostly does.
const QUIET: i64 = 10;
const SILENT: i64 = 120;

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Wish {
    pub id: String,
    /// The agent's own id, which is the same on all devices. Empty for one of version 0.8.7, which belonged to a project.
    #[serde(default)]
    pub session: String,
    /// Only without a session.
    pub project: String,
    /// Empty once it is gone. The row stays, so that a device that was offline hears of it.
    pub text: String,
    /// The agent session that wrote it. Empty for the person.
    pub writer: String,
    /// In seconds since 1970, like nothing else here: the next ones are in milliseconds.
    pub at: i64,
    /// When anything but its place was last changed.
    pub changed: i64,
    /// The lower, the sooner.
    pub place: i64,
    pub placed: i64,
    /// The person said yes to what an agent wrote.
    #[serde(default)]
    pub allowed: bool,
    /// The person wants it at once. The device with the session sends it.
    #[serde(default)]
    pub now: bool,
    /// This row is no wish: the list of its session waits. See `pause_wishes`.
    #[serde(default)]
    pub paused: bool,
    /// The queue has it, so no device brings it back.
    #[serde(default)]
    pub ran: bool,
}

impl Wish {
    /// Whether one from another device can be true.
    pub fn is_sound(&self) -> bool {
        let id = self.id.len() == 32 && self.id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));
        let session = self.session.is_empty() || is_id(&self.session);
        let names = self.project.len().max(self.writer.len()) <= 1000;
        let times = [self.at, self.changed, self.placed].iter().all(|at| (0..LATEST).contains(at));
        (id || !self.session.is_empty() && self.id == pause_of(&self.session))
            && session
            && names
            && times
            && self.text.len() <= LONGEST_TASK
            && self.place.unsigned_abs() < 1 << 62
    }

    /// Whether it may start by itself. Without that an agent could keep itself busy on the person's credit.
    pub fn may_run(&self) -> bool {
        !self.session.is_empty() && (self.writer.is_empty() || self.allowed)
    }
}

fn pause_of(session: &str) -> String {
    format!("pause:{session}")
}

/// The id of a session as its wishes have it: `session:@2/abc` and `session:abc` are the same one.
pub fn wisher(session: &str) -> &str {
    let id = session.strip_prefix("session:").unwrap_or(session);
    id.strip_prefix('@').and_then(|id| id.split_once('/')).map_or(id, |(_, id)| id)
}

/// The wishes of one chat on this device.
pub struct WishList {
    /// The session that goes on with the chat, by its agent's own id.
    pub session: String,
    /// The next one first.
    pub wishes: Vec<Wish>,
    pub paused: bool,
    pub archived: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    /// When, in seconds since 1970.
    Well(i64),
    /// With a stop, an error or without credit, and nothing went on since.
    Badly,
    /// It goes on, was cut off, or nobody can tell.
    None,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as i64)
}

fn wish(r: &Row) -> Result<Wish> {
    Ok(Wish {
        id: r.get(0)?,
        session: r.get(1)?,
        project: r.get(2)?,
        text: r.get(3)?,
        writer: r.get(4)?,
        at: r.get(5)?,
        changed: r.get(6)?,
        place: r.get(7)?,
        placed: r.get(8)?,
        allowed: r.get(9)?,
        now: r.get(10)?,
        paused: r.get(11)?,
        ran: r.get(12)?,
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

/// Of one that goes to a session by itself. The queue would refuse it only when its turn comes.
fn sendable(session: &str, text: &str) -> Res<String> {
    let text = checked(text)?;
    if !session.is_empty()
        && (text
            .trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}')
            .starts_with(['/', '!'])
            || text.contains('\0'))
    {
        return Err(
            "A wish cannot start with / or !, because an agent can read that as a command. Put a word before it."
                .into(),
        );
    }
    Ok(text)
}

/// Those of version 0.8.7, also what an older AgentMind adds later. One that is known already stays as it is here.
pub(super) fn take_over(tx: &Transaction) -> Result<()> {
    if tx.table_exists(None, "wish")? && tx.prepare("SELECT 1 FROM wish")?.exists([])? {
        tx.execute_batch(&format!(
            "INSERT OR IGNORE INTO wishes({COLUMNS})
               SELECT id, '', project, text, writer, at, changed, place, placed, 0, 0, 0, 0 FROM wish WHERE text <> '';
             DELETE FROM wish;"
        ))?;
    }
    Ok(())
}

pub(super) fn clean_wishes(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare("SELECT id, text FROM wishes")?;
    for (id, text) in stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>>>()? {
        conn.execute("UPDATE wishes SET text = ?2 WHERE id = ?1", [&id, &pictures::cleaned(&text)])?;
    }
    Ok(())
}

/// When a folder gets a remote, its project has another name from then on.
pub(crate) fn moved(tx: &Connection, old: &str, new: &str) -> Result<()> {
    if old != alone::PROJECT {
        tx.prepare_cached(
            "UPDATE wishes SET project = ?2, changed = max(?3, changed + 1) WHERE project = ?1 AND ?1 <> ?2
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
        let mut stmt = self.conn.prepare_cached(&format!("SELECT {COLUMNS} FROM wishes ORDER BY place, at, id"))?;
        stmt.query_map([], wish)?.collect()
    }

    /// Only grows, and is the same on two devices that have the same wishes.
    pub fn wishes_at(&self) -> Result<i64> {
        self.conn.query_row("SELECT coalesce(sum(changed + placed), 0) FROM wishes", [], |r| r.get(0))
    }

    /// At the end of the list. `writer` is empty for the person.
    pub fn add_wish(&self, session: &str, text: &str, writer: &str) -> Res<String> {
        if !is_id(session) {
            return Err("That session does not exist.".into());
        }
        let (id, text, now) = (pictures::random(), sendable(session, text)?, now());
        self.conn.execute(
            &format!(
                "INSERT INTO wishes({COLUMNS}) SELECT ?1, ?2, '', ?3, ?4, ?5, ?6, coalesce(max(place), 0) + ?7, ?6, 0, 0, 0, 0 FROM wishes"
            ),
            params![id, session, text, writer, now / 1000, now, GAP],
        )?;
        Ok(id)
    }

    /// New words, or another session. One that is gone is back with it, unless it ran. `project` counts without a session.
    pub fn keep_wish(&self, id: &str, session: &str, project: &str, text: &str) -> Res<()> {
        let project = if session.is_empty() { project } else { "" };
        self.change_wish(id, session, project, &sendable(session, text)?)
    }

    pub fn drop_wish(&self, id: &str) -> Res<()> {
        self.change_wish(id, "", "", "")
    }

    fn change_wish(&self, id: &str, session: &str, project: &str, text: &str) -> Res<()> {
        self.conn.execute(
            "UPDATE wishes SET session = ?2, project = ?3, text = ?4, now = 0, changed = max(?5, changed + 1)
             WHERE id = ?1 AND NOT ran AND (session <> ?2 OR project <> ?3 OR text <> ?4)",
            params![id, session, project, text, now()],
        )?;
        Ok(())
    }

    /// The person's yes to what an agent wrote.
    pub fn allow_wish(&self, id: &str) -> Result<()> {
        self.mark_wish("allowed", id, true)
    }

    /// The device with the session sends it at once, see `Wish::now`.
    pub fn want_wish(&self, id: &str, now: bool) -> Result<()> {
        self.mark_wish("now", id, now)
    }

    fn mark_wish(&self, column: &str, id: &str, on: bool) -> Result<()> {
        let sql = format!(
            "UPDATE wishes SET {column} = ?2, changed = max(?3, changed + 1) WHERE id = ?1 AND text <> '' AND {column} <> ?2"
        );
        self.conn.execute(&sql, params![id, on, now()]).map(drop)
    }

    /// The list of the first of these waits, or none of them does. They are the sessions of one chat.
    // A row like the wishes, so that the other devices hear it in the same way.
    pub fn pause_wishes(&self, chat: &[&str], on: bool) -> Result<()> {
        for session in chat.iter().take(if on { 1 } else { chat.len() }) {
            self.conn.execute(
                &format!(
                    "INSERT INTO wishes({COLUMNS}) SELECT ?1, ?2, '', '', '', ?3 / 1000, ?3, 0, 0, 0, 0, ?4, 0 WHERE true
                     ON CONFLICT(id) DO UPDATE SET paused = ?4, changed = max(?3, changed + 1) WHERE paused <> ?4"
                ),
                params![pause_of(session), session, now(), on],
            )?;
        }
        Ok(())
    }

    /// By the agents' own ids.
    pub fn paused_wishes(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached("SELECT session FROM wishes WHERE paused")?;
        stmt.query_map([], |r| r.get(0))?.collect()
    }

    /// Those of the sessions of this device.
    pub fn wish_lists(&self) -> Result<Vec<WishList>> {
        let mut lists: Vec<WishList> = Vec::new();
        let mut all = self.wishes()?;
        all.retain(|wish| !wish.session.is_empty());
        if all.is_empty() {
            return Ok(lists);
        }
        let archived = self.archived()?;
        let newest = |session: &str| self.newest(&format!("session:{session}"));
        let paused = self.paused_wishes()?.iter().map(|session| newest(session)).collect::<Result<Vec<_>>>()?;
        for wish in all {
            if !self.conn.prepare_cached("SELECT 1 FROM source WHERE session = ?1")?.exists([&wish.session])? {
                continue;
            }
            let node = newest(&wish.session)?;
            match lists.iter_mut().find(|list| list.session == wisher(&node)) {
                Some(list) => list.wishes.push(wish),
                None => lists.push(WishList {
                    session: wisher(&node).into(),
                    wishes: vec![wish],
                    paused: paused.contains(&node),
                    archived: archived.contains_key(&node),
                }),
            }
        }
        Ok(lists)
    }

    /// How the last turn of a session of this device ended. `rests` says that it is open and free. Only then its last words
    /// count as an end that its agent did not write down: else a turn that was cut off would look like one.
    pub fn last_end(&self, session: &str, rests: bool) -> Result<End> {
        if self
            .conn
            .prepare_cached("SELECT 1 FROM turn WHERE session = ?1 AND paused IS NOT NULL")?
            .exists([session])?
        {
            return Ok(End::Badly);
        }
        let node = format!("session:{session}");
        let one = |sql: &str| self.conn.prepare_cached(sql)?.query_row([&node], |r| r.get::<_, Option<String>>(0));
        let said =
            "SELECT max(e.at) FROM edge e JOIN node n ON n.id = e.src WHERE e.dst = ?1 AND e.rel = 'said_in' AND";
        let asked = one(&format!("{said} n.label = 'user'"))?;
        let exact = one("SELECT max(ended) FROM turn_time WHERE owner = ?1 AND exact")?;
        let at = |time: &Option<String>| time.as_deref().and_then(seconds);
        if exact >= asked
            && let Some(ended) = at(&exact)
        {
            return Ok(End::Well(ended));
        }
        let answered = one(&format!("{said} n.label = 'assistant' AND n.body <> ''"))?;
        let quiet = if exact.is_some() { SILENT } else { QUIET };
        Ok(match at(&answered) {
            Some(ended) if rests && answered >= asked && now() / 1000 - ended >= quiet => End::Well(ended),
            _ => End::None,
        })
    }

    /// None is the end.
    pub fn move_wish(&self, id: &str, before: Option<&str>) -> Res<()> {
        // It reads first. A transaction that only then begins to write is refused at once while another one writes.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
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
            let sql = "UPDATE wishes SET place = ?2, placed = max(?3, placed + 1) WHERE id = ?1";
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

    /// One as another device has it. Its place counts apart from the rest, so that neither undoes the other.
    pub fn merge_wish(&self, wish: &Wish) -> Res<()> {
        let text = if wish.text.is_empty() { String::new() } else { checked(&wish.text)? };
        let newer = |column: &str| format!("{column} = iif(excluded.changed > changed, excluded.{column}, {column})");
        let newer = ["session", "project", "allowed", "now", "paused"].map(newer).join(", ");
        self.conn.execute(
            &format!(
                "INSERT INTO wishes({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) ON CONFLICT(id) DO UPDATE SET {newer},
                   text = iif(ran OR excluded.ran, '', iif(excluded.changed > changed, excluded.text, text)),
                   changed = max(excluded.changed, changed),
                   place = iif(excluded.placed > placed, excluded.place, place),
                   placed = max(excluded.placed, placed),
                   ran = max(excluded.ran, ran)"
            ),
            params![
                wish.id, wish.session, wish.project, text, wish.writer, wish.at, wish.changed, wish.place, wish.placed,
                wish.allowed, wish.now, wish.paused, wish.ran
            ],
        )?;
        Ok(())
    }

    /// For an agent, which can add one to the list of its own session `me` and read it, and do nothing else with it.
    pub fn wish_of_agent(&self, text: &str, me: &str) -> Res<String> {
        if me.is_empty() {
            return Err("AgentMind does not know which session you are, so nothing was added. Tell your person the idea instead.".into());
        }
        let title = self.about(&format!("session:{me}"))?.map(|(_, title, _)| line(&title, LONGEST_NAME));
        self.add_wish(me, text, &title.filter(|title| !title.is_empty()).unwrap_or("an agent".into()))?;
        Ok("It is on the wish list of your session. It starts only after your person allowed it. Do not start it yourself."
            .into())
    }

    /// The list of the session `me`, or with a part of the name of a project the lists of its sessions.
    pub fn read_wishes(&self, me: &str, project: &str) -> Result<String> {
        if me.is_empty() && project.is_empty() {
            return Ok(
                "AgentMind does not know which session you are. Name a project to see the lists of its sessions."
                    .into(),
            );
        }
        let mut out = String::new();
        let mut nr = 0;
        for wish in self.wishes()? {
            let about = if wish.session.is_empty() { None } else { self.about(&format!("session:{}", wish.session))? };
            let (title, of) =
                about.map_or((String::new(), wish.project.clone()), |(_, title, project)| (title, project));
            let fits = match project {
                "" => wish.session == me,
                project => of.to_lowercase().contains(&project.to_lowercase()),
            };
            if !fits {
                continue;
            }
            nr += 1;
            let writer = if wish.writer.is_empty() { "the person" } else { &wish.writer };
            let session = if wish.session.is_empty() { "none yet".into() } else { line(&title, LONGEST_NAME) };
            let about = format!(
                "session: {session}\nproject: {}\nwritten by: {}, {}{}\n{}",
                line(&of, LONGEST_NAME),
                line(writer, LONGEST_NAME),
                ago(&live::written(wish.at * 1000).unwrap_or_default()),
                if wish.may_run() { "" } else { "\nwaits until the person allows it" },
                pictures::noted(&wish.text)
            );
            let one = format!("## Wish {nr}\n{}\n", quote(&about));
            if out.len() + one.len() > ANSWER {
                out += "Later wishes were left out to keep this answer short.\n";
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

/// The rows stay for the other devices, like that of any wish that is gone.
pub(super) fn drop_wishes_of(tx: &Transaction, sessions: &[String]) -> Result<()> {
    let sql = "UPDATE wishes SET text = '', now = 0, paused = 0, changed = max(?2, changed + 1) WHERE session = ?1 AND (text <> '' OR paused)";
    for session in sessions {
        tx.prepare_cached(sql)?.execute(params![session, now()])?;
    }
    Ok(())
}

/// Takes the words out for the queue, in the step that saves them there. None when it is gone or went already.
pub fn take_wish(conn: &Connection, id: &str) -> Result<Option<String>> {
    let sql = "SELECT text FROM wishes WHERE id = ?1 AND text <> '' AND NOT ran";
    let text = conn.prepare_cached(sql)?.query_row([id], |r| r.get(0)).optional()?;
    let sql = "UPDATE wishes SET ran = 1, now = 0, text = '', changed = max(?2, changed + 1) WHERE id = ?1";
    if text.is_some() {
        conn.prepare_cached(sql)?.execute(params![id, now()])?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests;
