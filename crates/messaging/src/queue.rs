//! The follow-ups of a person and what can be done with them while they wait.

use super::delivery::{change, confirm, fail_abandoned, goes, joins, last_used, signal, source, waiting};
use super::outgoing::fail_old;
use super::{
    Agent, Command, Given, Homes, MAX_BYTES, Queued, Res, SCHEMA, agents, claude, codex, data_folder, is_id, log,
    modes, opencode, tell, vscode,
};
use crate::exchange::{NUMBER, Told, arrives, runs_here};
use crate::free::KEPT;
use crate::outgoing::LONGEST;
use agentmind::models::Choice;
use agentmind::store::{MOST_SAID, Store, take_wish};
use agentmind::team::{self, NOT_TYPED, Peer};
use agentmind::turns::Why;
use agentmind::usage;
use agentmind::{models, turns};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::path::Path;

/// Those of `keys` that a row has, see `enqueue_named`.
pub fn having(store: &Store, keys: &[String]) -> Res<Vec<String>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached("SELECT 1 FROM follow_up WHERE key = ?1")?;
    let mut had = Vec::new();
    for key in keys {
        if stmt.exists([key])? {
            had.push(key.clone());
        }
    }
    Ok(had)
}

pub fn enqueue(store: &Store, session: &str, text: &str) -> Res<i64> {
    enqueue_with(store, session, text, &Choice::default())
}

/// From this one on the session works with the `choice`.
pub fn enqueue_with(store: &Store, session: &str, text: &str, choice: &Choice) -> Res<i64> {
    enqueue_named(store, session, text, choice, &[], None)
}

/// `names` are the sessions that the person picked with @ in the window. Nothing else may give them.
/// `key` is the one that the window gave it at Enter, see `follow_up.key`.
pub fn enqueue_named(
    store: &Store,
    session: &str,
    text: &str,
    choice: &Choice,
    names: &[String],
    key: Option<&str>,
) -> Res<i64> {
    check(text)?;
    insert(store, session, text, None, None, choice, names, key)
}

/// Whether the `sender` of a follow-up is a computer that is not connected any more. What comes from one that is counts as typed
/// here (ADR 0045), and nothing else sets a sender apart now. For SQL.
pub(super) const THEIRS: &str =
    "(sender IS NOT NULL AND NOT EXISTS (SELECT 1 FROM computer WHERE id = sender AND NOT removed))";

/// Not a question, an answer or the notice of what came of work: no session that its person closed is started for that
/// alone. But a turn that one of them began goes on. For SQL.
pub(super) const STARTS: &str = "(again IS NOT NULL OR mark LIKE '%continues' OR coalesce(told, '') NOT LIKE 'tell:%'
  AND (mark IS NULL OR mark LIKE 'tell:%' OR mark LIKE 'goes on with tell:%'))";

/// It counts as the words of this computer's user. It can be a command, and whoever calls this has looked whether it is one of
/// `commands`.
pub fn enqueue_from(store: &Store, session: &str, sender: &Peer, text: &str, choice: &Choice) -> Res<i64> {
    may_choose(store, sender, choice)?;
    let agent = arrives(store, session, sender, text)?;
    let (text, told) = named(store, "Follow-up", sender, text)?;
    let by = agent.as_ref().filter(|agent| agent.led).map_or("", |agent| &agent.by);
    if told && choice.mode.is_some() && store.lead_of(by, &format!("session:{session}"))?.is_none() {
        return Err(modes::NOT_YOURS.into());
    }
    let told = agent.or(told.then(Told::default));
    insert(store, session, &text, Some(&sender.id), told.as_ref(), choice, &[], None)
}

pub(super) fn may_choose(store: &Store, sender: &Peer, choice: &Choice) -> Res<()> {
    if choice.mode.is_none() || store.is_connected(&sender.id)? { Ok(()) } else { Err(modes::NOT_YOURS.into()) }
}

/// Also whether an agent there wrote them: it signed them itself (`tell`), so they are never taken for the person's.
pub(super) fn named(store: &Store, what: &str, sender: &Peer, text: &str) -> Res<(String, bool)> {
    if !store.is_connected(&sender.id)? {
        return Ok((signed(what, &sender.name, text)?, false));
    }
    let told = text.starts_with(NOT_TYPED);
    if told { check(text) } else { check_typed(text) }?;
    Ok((text.into(), told))
}

/// Of a person, on the way between two devices. The one with the session knows its commands.
pub(super) fn check_typed(text: &str) -> Res<()> {
    if command(text).is_some() { check_command(text) } else { check(text) }
}

pub fn send_again(store: &Store, session: &str, id: i64) -> Res<i64> {
    again(store, session, id, false)
}

/// Where the session is open, with the login and the mode that it has there.
pub fn send_there(store: &Store, session: &str, id: i64) -> Res<i64> {
    again(store, session, id, true)
}

fn again(store: &Store, session: &str, id: i64, there: bool) -> Res<i64> {
    store.conn.execute_batch(SCHEMA)?;
    let saved = change(store, session, |db| {
        // Pressed twice before the window showed it.
        let sql = "SELECT id FROM follow_up WHERE again = ?1 AND session = ?2 AND status <> 'sent' AND status NOT LIKE 'failed%'";
        if let Some(sent) = db.query_row(sql, params![id, session], |r| r.get(0)).optional()? {
            return Ok(Some(sent));
        }
        let sql = "INSERT INTO follow_up(session, text, sender, key, computer, choice, told, thread, mark, led, back, login, names, named, request, at, again)
                   SELECT session, text, sender, key, computer, iif(?3, NULL, choice), told, thread, mark, led, back, iif(?3, NULL, login), names, named, iif(computer IS NULL, NULL, lower(hex(randomblob(32)))), unixepoch(), id FROM follow_up f
                   WHERE id = ?1 AND session = ?2 AND status LIKE 'failed%' AND text <> ''
                     AND NOT EXISTS (SELECT 1 FROM computer c WHERE c.id IN (f.sender, f.computer) AND c.removed) RETURNING id";
        let id = db.query_row(sql, params![id, session, there], |r| r.get(0)).optional()?;
        if let Some(id) = id {
            agents_first(db, session, id)?;
        }
        turns::speaks(db, session)?;
        Ok(id)
    })?;
    saved.ok_or_else(|| {
        "This cannot be sent again: it did not fail, or the computer that sent it or takes it left the team.".into()
    })
}

/// For Claude Code only one that `commands` names: it can read any other as plain text. For the others `deliver` looks.
pub fn enqueue_command(store: &Store, session: &str, text: &str, choice: &Choice, key: Option<&str>) -> Res<i64> {
    check_command(text)?;
    insert(store, session, text.trim(), None, None, choice, &[], key)
}

/// Empty for an agent that reads them as text, or that cannot be asked now. Can take ten seconds.
pub fn commands(homes: &Homes, agent: Agent, session: &str) -> Vec<Command> {
    match agent {
        _ if crate::line::has(session) => crate::line::ours(session).map(|line| line.commands()).unwrap_or_default(),
        Agent::Claude => agents::claude_commands(&homes.data, session),
        Agent::OpenCode => opencode::commands(&homes.opencode, session).unwrap_or_default(),
        Agent::Copilot => vscode::commands(&homes.vscode, session),
        Agent::Codex => codex::commands(&codex::home_of(homes, session), session),
        Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok | Agent::Cline => Vec::new(),
    }
}

/// The other agents list none without a session.
pub fn finished_commands(store: &Store, homes: &Homes, session: &str) -> Res<Vec<Command>> {
    let Some((path, folder)) = source(store, session)? else { return Ok(Vec::new()) };
    match Agent::of_source(&path) {
        Agent::Claude => {
            // The one that the person chose for it last.
            let account = agentmind::accounts::of(&homes.data, Path::new(&path)).ok().flatten().map(|one| one.folder);
            agents::last_commands(store, &homes.data, Path::new(&folder), Some(account.as_deref()))
        }
        Agent::Codex => Ok(commands(homes, Agent::Codex, session)),
        _ => Ok(Vec::new()),
    }
}

/// For the account that the person just chose for the session, and for no other one.
pub(super) fn enqueue_as(store: &Store, session: &str, text: &str, choice: &Choice) -> Res<i64> {
    let id = enqueue_with(store, session, text, choice)?;
    store.conn.execute("UPDATE follow_up SET login = 1 WHERE id = ?1", [id])?;
    Ok(id)
}

/// Some that the agent knows are not in the list, because they change what it may do. `listed` can take ten seconds.
pub(super) fn offered(text: &str, listed: impl FnOnce() -> Vec<Command>) -> Res<()> {
    match command(text) {
        Some((name, _)) if !listed().iter().any(|command| command.name == name) => {
            Err(format!("The agent does not offer /{name} here now, so nothing was sent.").into())
        }
        _ => Ok(()),
    }
}

pub fn command(text: &str) -> Option<(&str, &str)> {
    let (name, rest) =
        text.trim().strip_prefix('/').map(|text| text.split_once(char::is_whitespace).unwrap_or((text, "")))?;
    (!name.is_empty()).then(|| (name, rest.trim_start()))
}

/// To the end without `before`. Only others that wait change places with it, so none overtakes one that is being sent.
pub fn move_to(store: &Store, session: &str, id: i64, before: Option<i64>) -> Res<()> {
    arrange(store, session, id, before, None)
}

/// It changes places only with others from there, so nobody else waits longer.
pub fn move_from(store: &Store, id: i64, before: Option<i64>, sender: &str) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT session FROM follow_up WHERE id = ?1 AND sender = ?2";
    let session: Option<String> = store.conn.query_row(sql, params![id, sender], |r| r.get(0)).optional()?;
    arrange(store, &session.ok_or(GONE)?, id, before, Some(sender))
}

pub(super) const GONE: &str = "It cannot be moved: it is being sent, was sent already or was removed.";

fn arrange(store: &Store, session: &str, id: i64, before: Option<i64>, sender: Option<&str>) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let moved = change(store, session, |db| put(db, session, id, before, sender))?;
    if moved { Ok(()) } else { Err(GONE.into()) }
}

fn put(db: &Connection, session: &str, id: i64, before: Option<i64>, sender: Option<&str>) -> rusqlite::Result<bool> {
    let Some((order, places)) = order(db, session, id, before, sender)? else { return Ok(false) };
    for (id, place) in order.iter().zip(places) {
        db.execute("UPDATE follow_up SET place = ?2 WHERE id = ?1", [*id, place])?;
    }
    Ok(true)
}

/// When an agent of this person wrote it, it goes before all that waits, but for what other agents wrote before it and
/// what the person sends now.
pub(super) fn agents_first(db: &Connection, session: &str, id: i64) -> rusqlite::Result<()> {
    let agents = format!("(told IS NOT NULL AND NOT {THEIRS})");
    let sql = format!(
        "SELECT id FROM follow_up WHERE session = ?1 AND status = 'waiting' AND computer IS NULL AND NOT {agents} AND now IS NULL
           AND (SELECT {agents} FROM follow_up WHERE id = ?2) ORDER BY coalesce(place, id) LIMIT 1"
    );
    if let Some(before) = db.query_row(&sql, params![session, id], |r| r.get(0)).optional()? {
        put(db, session, id, Some(before), None)?;
    }
    Ok(())
}

/// The new order, and the places they share. `before` can also be one that was taken a moment ago.
pub(super) fn order(
    db: &Connection,
    session: &str,
    id: i64,
    before: Option<i64>,
    sender: Option<&str>,
) -> rusqlite::Result<Option<(Vec<i64>, Vec<i64>)>> {
    let mut stmt = db.prepare_cached(
        "SELECT id, coalesce(place, id) FROM follow_up WHERE session = ?1 AND status IN ('waiting', 'there')
           AND status = (SELECT status FROM follow_up WHERE id = ?2) AND (?3 IS NULL OR sender = ?3) ORDER BY 2",
    )?;
    let rows = stmt.query_map(params![session, id, sender], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let (mut order, places): (Vec<i64>, Vec<i64>) = rows.collect::<Result<Vec<(i64, i64)>, _>>()?.into_iter().unzip();
    let Some(from) = order.iter().position(|other| *other == id) else { return Ok(None) };
    let mut end = i64::MAX;
    if let Some(before) = before {
        let sql = "SELECT coalesce(place, id) FROM follow_up WHERE id = ?1 AND session = ?2";
        let Some(place) = db.query_row(sql, params![before, session], |r| r.get(0)).optional()? else {
            return Ok(None);
        };
        end = place;
    }
    let to = places.iter().enumerate().filter(|(ix, place)| *ix != from && **place < end).count();
    order.remove(from);
    order.insert(to, id);
    Ok(Some((order, places)))
}

/// `was` is the text the person saw: when that is not what is stored, as with a hidden secret, nothing changes.
pub fn reword(store: &Store, session: &str, id: i64, was: &str, text: &str, command: bool) -> Res<()> {
    reword_named(store, session, id, was, (text, &[]), command)
}

/// `names` as in `enqueue_named`: the new words name their own sessions.
pub fn reword_named(
    store: &Store,
    session: &str,
    id: i64,
    was: &str,
    (text, names): (&str, &[String]),
    command: bool,
) -> Res<()> {
    let text = if command { check_command(text).map(|()| text.trim()) } else { check(text).map(|()| text) }?;
    store.conn.execute_batch(SCHEMA)?;
    let changed = change(store, session, |db| {
        // With its old key, OpenCode would answer new words with the old message.
        let sql = "UPDATE follow_up SET text = ?4, key = iif(text = ?4, key, NULL), names = nullif(?5, '')
                   WHERE id = ?1 AND session = ?2 AND text = ?3 AND status = 'waiting' AND sender IS NULL AND told IS NULL RETURNING again";
        let names = names.join("\n");
        let changed =
            db.query_row(sql, params![id, session, was, text, names], |r| r.get::<_, Option<i64>>(0)).optional()?;
        db.execute(EARLIER_TRIES, [changed.flatten()])?;
        Ok(changed)
    })?;
    if changed.is_none() { Err(TOO_LATE.into()) } else { Ok(()) }
}

/// Ends by itself after 30 seconds: whoever edited it can be gone, and the mod takes follow-ups in a program of its
/// own.
pub fn hold(store: &Store, session: &str, id: i64, held: bool) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "UPDATE follow_up SET held = iif(?3, unixepoch() + 30, NULL) WHERE id = ?1 AND session = ?2 AND status = 'waiting'";
    let changed = change(store, session, |db| db.execute(sql, params![id, session, held]))?;
    if changed == 0 && held { Err(TOO_LATE.into()) } else { Ok(()) }
}

pub(super) const KEEPS: &str = "The running turn keeps its model and its mode.";

const TOO_LATE: &str = "It is being sent or was sent already.";

/// In seconds. So long the record of an agent can lack the model that its turn began with.
const RECORD_LACKS: i64 = 60;

/// What of the `choice` cannot go into the turn that runs. What nobody knows counts as a change. Can take ten seconds.
fn changes(store: &Store, homes: &Homes, session: &str, choice: &Choice) -> Res<Choice> {
    let agent = source(store, session)?.map(|(path, _)| Agent::of_source(&path));
    // Nothing but the program itself and its record says the mode: a person can change it at once, and never must a text get
    // more rights than were chosen for it.
    let mode = choice.mode.as_ref().and_then(|_| modes::session_modes(store, homes, session).ok()?.now);
    let mode = choice.mode.clone().filter(|id| mode.is_none_or(|mode| mode.id != *id));
    if matches!(agent, Some(Agent::Claude | Agent::OpenCode)) {
        return Ok(Choice { mode, ..Choice::default() }); // They take another model in the middle of a turn.
    }
    let sql = "SELECT choice FROM follow_up WHERE session = ?1 AND computer IS NULL AND choice IS NOT NULL AND status IN ('given', 'sent')
                 AND claimed_at > unixepoch() - ?2 ORDER BY claimed_at DESC, id DESC";
    let mut stmt = store.conn.prepare_cached(sql)?;
    let went = stmt.query_map(params![session, RECORD_LACKS], |r| Ok(chosen(r.get(0)?)))?;
    let went = went.collect::<Result<Vec<_>, _>>()?;
    let last = |part: fn(&Choice) -> &Option<String>| went.iter().find_map(|one| part(one).clone());
    let used = last_used(store, session)?;
    let (model, effort) = (last(|one| &one.model).or(used.model), last(|one| &one.effort).or(used.effort));
    let same = |id: &String| model.as_ref().is_some_and(|now| models::is_one(id, now));
    Ok(Choice {
        model: choice.model.clone().filter(|id| !same(id)),
        effort: choice.effort.clone().filter(|id| effort.as_ref() != Some(id)),
        mode,
    })
}

/// When the turn has ended by then, it goes as a normal one. One that has left already is fine too: it never goes
/// twice. For a session on another computer `now_there` says whether that one has to hear it. Can take ten seconds.
pub fn send_now(store: &Store, homes: &Homes, session: &str, id: i64) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = format!(
        "SELECT text, status, told IS NULL AND NOT {THEIRS}, computer IS NULL, choice FROM follow_up WHERE id = ?1 AND session = ?2"
    );
    let row = store
        .conn
        .query_row(&sql, params![id, session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .optional()?;
    let (text, status, mine, here, chosen): (String, String, bool, bool, Option<String>) =
        row.ok_or("It was removed.")?;
    if !mine {
        return Err("Only what you wrote can be sent now.".into());
    }
    if status.starts_with("failed") {
        return Err("It was not delivered. Send it again first.".into());
    }
    if command(&text).is_some() {
        return Err("A command is a turn of its own, so it cannot go into the running one.".into());
    }
    let choice = self::chosen(chosen);
    // Another computer knows its agent itself.
    if here
        && status == "waiting"
        && choice != Choice::default()
        && changes(store, homes, session, &choice)? != Choice::default()
    {
        return Err(KEEPS.into());
    }
    change(store, session, |db| {
        let sql = "UPDATE follow_up SET now = 1, held = NULL WHERE id = ?1 AND (status = 'waiting' OR computer IS NOT NULL AND status IN ('sending', 'there'))";
        db.execute(sql, [id])
    })?;
    Ok(())
}

/// The same for one that `sender` sent here.
pub fn send_now_from(store: &Store, homes: &Homes, id: i64, sender: &str) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT session FROM follow_up WHERE id = ?1 AND sender = ?2";
    let session: Option<String> = store.conn.query_row(sql, params![id, sender], |r| r.get(0)).optional()?;
    send_now(store, homes, &session.ok_or("It was removed.")?, id)
}

pub fn remove(store: &Store, session: &str, id: i64) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let removed = change(store, session, |db| {
        let sql = "DELETE FROM follow_up WHERE id = ?1 AND session = ?2 AND (status = 'waiting' OR status LIKE 'failed%') RETURNING again";
        let removed = db.query_row(sql, params![id, session], |r| r.get::<_, Option<i64>>(0)).optional()?;
        db.execute(EARLIER_TRIES, [removed.flatten()])?;
        Ok(removed.is_some())
    })?;
    if removed { Ok(()) } else { Err(TOO_LATE.into()) }
}

pub fn forget(store: &Store, session: &str) -> Res<Vec<String>> {
    store.conn.execute_batch(SCHEMA)?;
    store.conn.execute("DELETE FROM event WHERE session = ?1", [session])?;
    crate::here::forget(&store.conn, session)?;
    crate::suggestions::forget(store, session)?;
    let mut stmt =
        store.conn.prepare("DELETE FROM follow_up WHERE session = ?1 AND computer IS NULL RETURNING text")?;
    Ok(stmt.query_map([session], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// `send_again` leaves the failed row behind the new one, so it has to go with it. `?1` is the one that was sent again.
const EARLIER_TRIES: &str = "WITH RECURSIVE tries(id) AS (SELECT ?1 UNION SELECT f.again FROM follow_up f JOIN tries USING (id) WHERE f.again IS NOT NULL)
  DELETE FROM follow_up WHERE id IN tries AND status LIKE 'failed%'";

pub(super) fn signed(what: &str, name: &str, text: &str) -> Res<String> {
    let signed = team::signed(what, name, text).ok_or("This does not say who sent it.")?;
    check(text)?;
    Ok(signed)
}

#[expect(clippy::too_many_arguments, reason = "each is a column of the one row")]
pub(super) fn insert(
    store: &Store,
    session: &str,
    text: &str,
    sender: Option<&str>,
    told: Option<&Told>,
    choice: &Choice,
    names: &[String],
    key: Option<&str>,
) -> Res<i64> {
    check_session(session)?;
    // It would wait for nothing.
    if source(store, session)?.is_some_and(|(path, _)| Agent::of_source(&path) == Agent::Cline) {
        return Err(crate::cline::ELSEWHERE.into());
    }
    let choice = kept(choice)?;
    store.conn.execute_batch(SCHEMA)?;
    let by_person = told.is_none() && sender.map_or(Ok(true), |id| store.is_connected(id))?;
    let saved = change(store, session, |db| {
        // Checked in the same step, because the sender can be removed at this very moment.
        let sql = format!(
            "INSERT INTO follow_up(session, text, sender, choice, told, at, thread, mark, status, held, led, names, named, key)
               SELECT ?1, ?2, ?3, ?4, ?5, unixepoch(), ?6, ?7, iif(?8, 'kept', 'waiting'), {HELD}, ?9, nullif(?10, ''), ?11, ?12
               WHERE (?3 IS NULL OR EXISTS (SELECT 1 FROM computer WHERE id = ?3 AND NOT removed)) AND {} RETURNING id",
            room()
        );
        if by_person {
            turns::speaks(db, session)?;
        }
        let (text, told) = numbered(db, text, told)?;
        let text = if told.is_some() { runs_here(text) } else { text };
        let (kept, led, named) = told.as_ref().map_or((false, false, false), |told| (told.kept, told.led, told.named));
        let (by, thread, mark) = told.map_or((None, None, None), |told| (Some(told.by), told.thread, told.mark));
        let id = db
            .query_row(
                &sql,
                params![session, text, sender, choice, by, thread, mark, kept, led, names.join("\n"), named, key],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = id {
            agents_first(db, session, id)?;
        }
        Ok(id)
    })?;
    saved.ok_or_else(|| {
        if told.is_some_and(|told| told.thread.is_some()) {
            "This exchange is full, or the computer that sent this is not in the team.".into()
        } else {
            "The computer that sent this is not in the team.".into()
        }
    })
}

/// The wish leaves its list and stands in the queue in one step, so a crash neither loses it nor sends it twice. False when
/// it went already or is gone. Only one that the person started ends a pause. `told` makes what the agent gets of the
/// words of a person.
pub fn run_wish(
    store: &Store,
    session: &str,
    id: &str,
    by_person: bool,
    told: impl FnOnce(&str) -> String,
) -> Res<bool> {
    check_session(session)?;
    if source(store, session)?.is_some_and(|(path, _)| Agent::of_source(&path) == Agent::Cline) {
        return Err(crate::cline::ELSEWHERE.into());
    }
    store.conn.execute_batch(SCHEMA)?;
    // Before the step that saves, because an agent can take ten seconds to list its skills.
    let sql = "SELECT text FROM wishes WHERE id = ?1 AND writer = '' AND text <> '' AND NOT ran";
    let was: Option<String> = store.conn.query_row(sql, [id], |r| r.get(0)).optional()?;
    let words = was.as_deref().map(told);
    change(store, session, |db| {
        let Some(text) = take_wish(db, id)? else { return Ok(false) };
        // shortcut: one that changed in between goes without the note, ask again if that ever happens to somebody.
        let text = words.filter(|_| was.as_ref() == Some(&text)).unwrap_or(text);
        if by_person {
            turns::speaks(db, session)?;
        }
        let sql = "INSERT INTO follow_up(session, text, at, wish) VALUES (?1, ?2, unixepoch(), iif(?3, NULL, 1))";
        db.execute(sql, params![session, text, by_person])?;
        Ok(true)
    })
}

/// The wishes that went to a session by themselves: the id of each in the queue, and once the agent wrote it down, the
/// time of that message.
pub fn ran_wishes(store: &Store, session: &str) -> Res<Vec<(i64, Option<String>)>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached("SELECT id, arrived FROM follow_up WHERE session = ?1 AND wish = 1")?;
    Ok(stmt.query_map([session], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Standstill {
    Empty,
    /// The agent is taking one.
    Leaving,
    /// Something waits there, or failed and needs the person.
    Waits,
}

pub fn standstill(store: &Store, session: &str) -> Res<Standstill> {
    store.conn.execute_batch(SCHEMA)?;
    let sql = format!(
        "SELECT {} OR EXISTS (SELECT 1 FROM follow_up f WHERE session = ?1 AND computer IS NULL AND (status = 'waiting'
             OR status LIKE 'failed%' AND NOT EXISTS (SELECT 1 FROM follow_up a WHERE a.again = f.id))),
           EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND computer IS NULL AND status IN ('sending', 'given'))",
        crate::here::waits("?1")
    );
    let row = |r: &rusqlite::Row| Ok((r.get::<_, bool>(0)?, r.get::<_, bool>(1)?));
    Ok(match store.conn.prepare_cached(&sql)?.query_row([session], row)? {
        (_, true) => Standstill::Leaving,
        (true, _) => Standstill::Waits,
        _ => Standstill::Empty,
    })
}

/// While the command that asked still waits for the answer, that does not go into the turn that runs it. For SQL.
const HELD: &str = "(SELECT q.back FROM follow_up q WHERE q.thread = ?6 AND q.mark = ?6 AND q.mark LIKE 'ask:%' AND ?7 LIKE 'answers %' AND q.back > unixepoch())";
/// Both can write at the same moment, so it is counted in the step that saves. For SQL.
pub(super) fn room() -> String {
    format!(
        "(?6 IS NULL OR (SELECT count(*) FROM follow_up WHERE thread = ?6 AND mark NOT LIKE 'end of %' AND again IS NULL) < {MOST_SAID})"
    )
}

/// Puts in the number of the row when it begins an exchange, and else the number of the message in it.
pub(super) fn numbered(db: &Connection, text: &str, told: Option<&Told>) -> rusqlite::Result<(String, Option<Told>)> {
    let Some(told) = told.filter(|told| told.mark.as_ref().is_some_and(|mark| mark.contains(NUMBER))) else {
        return Ok((text.into(), told.cloned()));
    };
    let next: i64 = if told.mark == told.thread {
        let sql = "SELECT coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'follow_up'), 0) + 1";
        db.query_row(sql, [], |r| r.get(0))?
    } else {
        db.query_row("SELECT count(*) + 1 FROM follow_up WHERE thread = ?1", [&told.thread], |r| r.get(0))?
    };
    let put = |text: &str| text.replace(NUMBER, &next.to_string());
    let (thread, mark) = (told.thread.as_deref().map(put), told.mark.as_deref().map(put));
    Ok((put(text), Some(Told { thread, mark, ..told.clone() })))
}

/// It can come from another computer, and ends on a command line.
pub(super) fn kept(choice: &Choice) -> Res<Option<String>> {
    choice.check()?;
    let lines = [&choice.model, &choice.effort, &choice.mode].map(|id| id.as_deref().unwrap_or_default()).join("\n");
    Ok(Some(lines.trim_end().into()).filter(|lines: &String| !lines.is_empty()))
}

pub(super) fn chosen(kept: Option<String>) -> Choice {
    let mode = |kept: &str| kept.split('\n').nth(2).filter(|id| models::is_id(id)).map(String::from);
    kept.map(|kept| Choice { mode: mode(&kept), ..Choice::from_body(&kept) }).unwrap_or_default()
}

/// The id becomes part of a file name and can come from another device.
pub(super) fn check_session(session: &str) -> Res<()> {
    if is_id(session) { Ok(()) } else { Err("That session does not exist.".into()) }
}

pub fn queued(store: &Store, session: &str) -> Res<Vec<Queued>> {
    select(store, "WHERE session = ?1 ORDER BY coalesce(place, id)", [session])
}

/// Of those that were sent only the ones that say which failure is over.
pub fn all_queued(store: &Store) -> Res<Vec<Queued>> {
    select(store, "WHERE status <> 'sent' OR again IS NOT NULL ORDER BY session, coalesce(place, id)", [])
}

fn select(store: &Store, rest: &str, params: impl rusqlite::Params) -> Res<Vec<Queued>> {
    store.conn.execute_batch(SCHEMA)?;
    let mut stmt = store.conn.prepare_cached(&format!(
        "SELECT id, session, text, status, sender IS NOT NULL OR told IS NOT NULL, computer, at,
           iif(status = 'waiting', strftime('%Y-%m-%d %H:%M', at + {LONGEST}, 'unixepoch', 'localtime'), NULL), again, now, choice, key
         FROM (SELECT * FROM follow_up WHERE status <> 'kept' AND NOT (told IS NOT NULL AND status LIKE 'failed%' AND instr(status, '{}') > 0)) {rest}",
        // Work of another agent that a session without checks refused: that agent hears it, and the person has nothing to do.
        KEPT.replace('\'', "''")
    ))?;
    let rows = stmt.query_map(params, |r| {
        let status: String = r.get(3)?;
        let now = r.get::<_, Option<i64>>(9)? == Some(1);
        // An agent takes one for its running turn at once, but can say so only when it has read it.
        let given = match status.as_str() {
            "given" | "sending" if now && r.get::<_, Option<String>>(5)?.is_none() => Some(Given::Now),
            "given" => Some(Given::NotStarted),
            // Its computer said that it went into the running turn.
            "there" if now => Some(Given::Now),
            _ => None,
        };
        let there = status == "there";
        let sending = status == "sending" || given.is_some();
        let status = if sending || there { "waiting".into() } else { status };
        Ok(Queued {
            id: r.get(0)?,
            session: r.get(1)?,
            text: r.get(2)?,
            status,
            sending,
            given,
            theirs: r.get(4)?,
            computer: r.get(5)?,
            there,
            at: r.get(6)?,
            until: r.get(7)?,
            again: r.get(8)?,
            choice: chosen(r.get(10)?),
            key: r.get(11)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Safe to call from several processes.
pub fn tend(store: &Store) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let tx = Transaction::new_unchecked(&store.conn, TransactionBehavior::Immediate)?;
    if tx.execute("INSERT OR IGNORE INTO meta VALUES ('sent_emptied', '1')", [])? > 0 {
        // Those from before their words were taken out: this makes the trigger do it.
        tx.execute("UPDATE follow_up SET status = status WHERE status = 'sent'", [])?;
    }
    tx.commit()?;
    let sessions = waiting(store)?;
    confirm(store)?;
    fail_abandoned(store, data_folder(store))?;
    fail_old(store)?;
    store.note_ends()?;
    tell::report(store)?;
    crate::lead::go_on(store)?;
    log::tend(store)?;
    // The reader can have found that a session stopped or answered, and time ends a hold and some pauses.
    if let Some(folder) = data_folder(store) {
        for session in sessions {
            // The mod looks at a turn that runs only when the file is new, and can have missed it: while Claude Code asked
            // something, or before the person called that computer theirs.
            let missed = joins(&store.conn, &session)?;
            if missed || goes(&store.conn, &session)? != signal(folder, &session, "waiting").exists() {
                change(store, &session, |_| Ok(()))?;
            }
        }
    }
    Ok(())
}

pub fn go_on(store: &Store, session: &str) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    change(store, session, |db| turns::go_on(db, session))
}

/// `reason` is Claude Code's own word.
pub fn claude_ended(store: &Store, session: &str, reason: &str) -> Res<()> {
    check_session(session)?;
    let why = match reason {
        "aborted" if source(store, session)?.is_some_and(|(path, _)| claude::closes(Path::new(&path))) => return Ok(()),
        "aborted" => Why::Stopped,
        "error" | "refusal" => Why::Error,
        _ => return Ok(()), // Its transcript shows the answer.
    };
    store.conn.execute_batch(SCHEMA)?;
    change(store, session, |db| turns::stops(db, session, why))
}

/// `size` is in tokens.
pub fn claude_window(store: &Store, session: &str, size: i64) -> Res<()> {
    check_session(session)?;
    Ok(usage::sized(&store.conn, &format!("session:{session}"), size)?)
}

pub(super) fn check(text: &str) -> Res<()> {
    // The agents trim the text first, some of them also a byte order mark.
    let start = text.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}');
    if start.is_empty() {
        return Err("Write something first.".into());
    }
    if start.starts_with(['/', '!']) {
        return Err(
            "This cannot start with / or !, because an agent can read that as a command. Put a word before it.".into(),
        );
    }
    // No program can be started with one in its arguments, and a failed follow-up would pause those behind it.
    if text.contains('\0') {
        return Err("This contains a character that no agent can take. Type it again instead of pasting it.".into());
    }
    if text.len() > MAX_BYTES {
        return Err("This is too long. Keep it under 30,000 characters.".into());
    }
    Ok(())
}

pub(super) fn check_command(text: &str) -> Res<()> {
    let (name, rest) = command(text).ok_or("This is not a command.")?;
    // The rest is not looked at, and the name makes sure that there is something.
    check(&format!("{name} {rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delivery::caught_up;
    use agentmind::turns::Why;

    #[test]
    fn a_wish_ends_no_pause_unless_the_person_starts_it() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store.conn.execute_batch(SCHEMA).unwrap();
        for (session, by_person) in [("a", false), ("b", true)] {
            let id = store.add_wish(session, "Dark icons", "").unwrap();
            assert!(run_wish(&store, session, &id, by_person, str::to_uppercase).unwrap());
            assert!(!run_wish(&store, session, &id, by_person, str::to_uppercase).unwrap(), "once");
            // The transcript shows only now that the turn before it was stopped.
            turns::stops(&store.conn, session, Why::Stopped).unwrap();
            store.conn.execute("UPDATE turn SET paused = '2026-01-02T03:04:05.000Z'", []).unwrap();
            assert!(caught_up(&store, &mut None, session));
            assert_eq!(goes(&store.conn, session).unwrap(), by_person);
            let queue = queued(&store, session).unwrap();
            assert_eq!(queue.iter().map(|one| &*one.text).collect::<Vec<_>>(), ["DARK ICONS"]);
        }
        let id = store.add_wish("c", "Dark icons", "session:d").unwrap();
        run_wish(&store, "c", &id, true, str::to_uppercase).unwrap();
        assert_eq!(queued(&store, "c").unwrap()[0].text, "Dark icons", "the words of an agent stay");
    }
}
