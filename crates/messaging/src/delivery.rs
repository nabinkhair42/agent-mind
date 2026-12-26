//! How a follow-up reaches its agent, once and in order, and how we know that it did.

mod add_on;

use super::begin::{REFUSED, may_start};
use super::queue::{chosen, command, commands, offered};
use super::{
    Agent, Error, Homes, LiveSession, Res, SCHEMA, acp, claude, codex, data_folder, free, live_sessions, modes,
    opencode, runs_itself, unsure, vscode,
};
use crate::queue::THEIRS;
pub use add_on::{CLAUDE_KEEPS, claude_done, claude_next, renew_mods, signs};
pub(crate) use add_on::{let_go, mod_is_new, plugin_alive, signal};
use agentmind::ingest::Ingester;
use agentmind::models::Choice;
use agentmind::opencode::Database;
use agentmind::store::{Store, clean_body};
use agentmind::turns::Why;
use agentmind::{attached, pictures, steps, turns};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

/// Delivers what the sessions of one agent can take now, and returns how many it took. Safe to call from several
/// processes, and at the same time for every agent.
pub fn deliver(store: &Store, homes: &Homes, agent: Agent) -> Res<usize> {
    store.conn.execute_batch(SCHEMA)?;
    // Before the agent is asked: what was read by now is over, or its session says that it works.
    confirm(store)?;
    let (mut late, mut any, mut wanted) = (late(store)?, false, Vec::new());
    // The mod in each open Claude Code session asks for its own, so nobody has to know what these do.
    let waiting = if agent == Agent::Claude { Default::default() } else { waiting(store)? };
    for session in late.iter().map(|(_, session)| session).chain(&waiting) {
        // One that was not read yet can be anybody's.
        let source = source(store, session)?;
        any |= source.as_ref().is_none_or(|(path, _)| Agent::of_source(path) == agent);
        wanted.extend(
            source.filter(|(path, _)| Agent::of_source(path) == agent).map(|(_, folder)| (session.clone(), folder)),
        );
    }
    let mut live = Vec::new();
    if any {
        let mut stmt = store.conn.prepare_cached(&format!(
            "SELECT DISTINCT session FROM follow_up WHERE status = 'waiting' AND computer IS NULL AND {THEIRS}"
        ))?;
        let theirs = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
        let refused: Vec<_> = wanted
            .iter()
            .filter(|(session, _)| theirs.contains(session) && !may_start(store, agent, session).unwrap_or(false))
            .cloned()
            .collect();
        let start: Vec<_> = wanted.iter().filter(|one| !refused.contains(one)).cloned().collect();
        let listed = match agent {
            Agent::OpenCode => opencode::sessions(&homes.opencode, &start),
            Agent::Copilot => vscode::sessions(&homes.vscode, &start)
                .and_then(|open| Ok([open, over_acp(store, agent, &start)?].concat())),
            Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => over_acp(store, agent, &start),
            _ => live_sessions(store, homes, agent),
        };
        // Without an answer nothing can be sent, and nothing is late.
        let Ok(open) = listed else { return Ok(0) };
        live = open;
        late.retain(|(_, session)| {
            wanted.iter().any(|(known, _)| known == session) || live.iter().any(|open| open.session == *session)
        });
        give_up(store, &live, &late)?;
        refuse(
            store,
            agent,
            refused
                .iter()
                .map(|(session, _)| session)
                .filter(|session| live.iter().all(|open| open.session != **session)),
        )?;
    }
    if agent == Agent::Claude {
        return claude::deliver(store, homes);
    }
    // After the agent gave its state, so that a stop until then is seen.
    let finished = if agent == Agent::Codex && any { codex::finished(store, &live)? } else { Vec::new() };
    live.retain(|s| caught_up(store, &s.session));
    if agent == Agent::Codex {
        // After a stop, an open one keeps what it gets, and starts it only when the person wrote there.
        live.retain(|s| !turns::stopped(&store.conn, &s.session).unwrap_or(true));
    }
    live.extend(finished.into_iter().filter(|s| caught_up(store, &s.session)));
    deliver_to(store, &live, |session, followup| hand_over(store, homes, session, followup))
}

/// Fails what teammates sent to finished sessions of which nobody knows the rights.
fn refuse<'a>(store: &Store, agent: Agent, refused: impl Iterator<Item = &'a String>) -> Res<()> {
    for session in refused {
        // What it wrote down since the last reading can name its rights.
        if !caught_up(store, session) || may_start(store, agent, session)? {
            continue;
        }
        let sql = format!(
            "UPDATE follow_up SET status = ?2 WHERE session = ?1 AND status = 'waiting' AND computer IS NULL AND {THEIRS}"
        );
        change(store, session, |db| db.execute(&sql, params![session, format!("failed: {REFUSED}")]))?;
    }
    Ok(())
}

/// Gives a follow-up to its agent, in the way that this one has.
fn hand_over(store: &Store, homes: &Homes, session: &LiveSession, followup: &Claimed) -> Res<()> {
    let Claimed { key, text, now, choice, .. } = followup;
    match session.agent {
        // The person took "My device" back while it waited.
        _ if !followup.by_person() && choice.mode.is_some() => Err(modes::NOT_YOURS.into()),
        agent if let Err(why) = free::check(store, homes, agent, &session.session, followup) => Err(why),
        Agent::Codex if *now && codex::join(&homes.codex, &session.session, key, text)? => Ok(()),
        Agent::Codex => {
            let may_start = followup.sender.is_none() || may_start(store, Agent::Codex, &session.session)?;
            free::around(&homes.data, &session.session, choice, || {
                codex::send(&homes.codex, session, text, may_start, choice)
            })
        }
        _ if runs_itself(store, &session.session)? => {
            acp::send(store, &homes.data, session, followup, followup.sender.is_none())
        }
        Agent::OpenCode | Agent::Copilot => {
            offered(text, || commands(homes, session.agent, &session.session))?;
            let (text, pictures) = with_pictures(&homes.data, text, followup.sender.as_deref())?;
            let words = Words { key, text: &text, now: *now, pictures: &pictures, choice };
            match session.agent {
                Agent::OpenCode => opencode::send(&homes.opencode, &session.session, &words),
                _ => vscode::send(
                    &homes.vscode,
                    &session.session,
                    &words,
                    turns::went_on(&store.conn, &session.session)?,
                ),
            }
        }
        Agent::Claude | Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok => {
            Err("AgentMind cannot send follow-ups to this agent.".into())
        }
    }
}

/// The sessions whose programs AgentMind runs, and the finished ones of `start` that it can run again.
fn over_acp(store: &Store, agent: Agent, start: &[(String, String)]) -> Res<Vec<LiveSession>> {
    Ok([acp::sessions(store, agent)?, acp::finished(store, agent, start)?].concat())
}

/// A picture for an agent that takes it itself: its kind and its bytes in base64.
pub(super) type Sent = (&'static str, String);

/// What a session of OpenCode or VS Code gets.
pub(super) struct Words<'a> {
    /// The same one never arrives twice.
    pub key: &'a str,
    pub text: &'a str,
    /// The turn that runs reads it, and it does not wait for the next one.
    pub now: bool,
    pub pictures: &'a [Sent],
    pub choice: &'a Choice,
}

/// The words of a follow-up and its pictures. A command has no place for them, so there their paths stay in the text.
/// They also stay when a teammate names a picture that another person sent.
pub(super) fn with_pictures(data: &Path, text: &str, sender: Option<&str>) -> Res<(String, Vec<Sent>)> {
    let foreign = |path: &String| {
        sender.is_some_and(|sender| {
            pictures::copy(data, path)
                .is_some_and(|copy| !copy.starts_with(attached::theirs(&pictures::folder(data), sender)))
        })
    };
    let taken = if command(text).is_some() {
        None
    } else {
        Some(pictures::taken(text)).filter(|(_, copies)| !copies.iter().any(foreign))
    };
    let (words, copies) = taken.unwrap_or_else(|| (text.into(), Vec::new()));
    let sent = copies.iter().map(|path| Ok(pictures::encoded(data, path)?)).collect::<Res<Vec<_>>>()?;
    // An agent takes no empty text. The graph leaves this out again.
    Ok((if words.trim().is_empty() && !sent.is_empty() { "[Image #1]".into() } else { words }, sent))
}

/// The sessions here that have something waiting.
pub(super) fn waiting(store: &Store) -> Res<Vec<String>> {
    let mut stmt = store
        .conn
        .prepare_cached("SELECT DISTINCT session FROM follow_up WHERE status = 'waiting' AND computer IS NULL")?;
    Ok(stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// The transcript of a session here, which names its agent, and its folder.
pub(super) fn source(store: &Store, session: &str) -> Res<Option<(String, String)>> {
    let mut stmt = store.conn.prepare_cached("SELECT path, cwd FROM source WHERE session = ?1 LIMIT 1")?;
    Ok(stmt.query_row([session], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
}

/// Reads what a session wrote down until now, if it has a follow-up that would go. The reader can be behind, most of all
/// right after the start, and a stop that it has not seen yet would not hold the follow-up back.
pub(super) fn catch_up(store: &Store, session: &str) -> Res<()> {
    spoke(store, session)?;
    let Some(graph) = store.conn.path().filter(|path| !path.is_empty()) else { return Ok(()) };
    if !goes(&store.conn, session)? {
        return Ok(());
    }
    let mut stmt = store.conn.prepare_cached("SELECT path FROM source WHERE session = ?1")?;
    let paths = stmt.query_map([session], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
    let (mut own, mut ingester) = (Store::open(Path::new(graph))?, Ingester::new());
    for path in &paths {
        let agent = Agent::of_source(path);
        if let (Agent::OpenCode, Some((db, id))) = (agent, path.rsplit_once('#')) {
            let Some(db) = Database::open(Path::new(db))? else { continue };
            if let Some(session) = db.sessions.iter().find(|s| s.id == id) {
                db.read(&mut ingester, &mut own, session)?;
            }
        } else if let Some(file) = steps::file(path) {
            ingester.file(&mut own, agent, &file)?;
        }
    }
    spoke(store, session)
}

/// `catch_up`, or false when a follow-up has to wait because the session could not be read.
pub(super) fn caught_up(store: &Store, session: &str) -> bool {
    let read = catch_unwind(AssertUnwindSafe(|| catch_up(store, session)))
        .unwrap_or_else(|_| Err("an unexpected problem in AgentMind".into()));
    read.inspect_err(|e| eprintln!("agentmind: a follow-up waits, because its session could not be read: {e}")).is_ok()
}

/// New words end a pause also when the stop before them was read only after them. Like `turns::speaks`.
fn spoke(store: &Store, session: &str) -> Res<()> {
    let sql = format!(
        "UPDATE turn SET go_on = said.at FROM (SELECT max(at) AS at FROM follow_up
           WHERE session = ?1 AND status = 'waiting' AND computer IS NULL AND (NOT {THEIRS} AND told IS NULL OR again IS NOT NULL)) AS said
         WHERE session = ?1 AND coalesce(why, '') <> 'credit' AND said.at > max(unixepoch(paused), coalesce(go_on, 0))"
    );
    store.conn.prepare_cached(&sql)?.execute([session])?;
    Ok(())
}

/// Claude sessions are left out: the plugin running inside each one collects its own messages. Each session gets one,
/// and the next one only when the agent wrote that one down and is free again. After an error an agent can take
/// everything it has at once and lose it.
pub(super) fn deliver_to(
    store: &Store,
    live: &[LiveSession],
    send: impl Fn(&LiveSession, &Claimed) -> Res<()>,
) -> Res<usize> {
    let mut given = 0;
    for session in live.iter().filter(|s| s.agent != Agent::Claude && s.can_send) {
        let next = match session.busy {
            _ if free(store, session)? => claim(store, &session.session)?,
            Some(true) if session.joins && session.needs_you.is_none() => claim_now(store, &session.session)?,
            _ => None,
        };
        let Some(followup) = next else { continue };
        // A panic must not keep the follow-ups to other agents waiting.
        let result = catch_unwind(AssertUnwindSafe(|| send(session, &followup))).unwrap_or_else(|_| Err(UNSURE.into()));
        let status = match &result {
            Ok(()) if followup.sender.is_none() && command(&followup.text).is_some() => "sent".to_string(),
            Ok(()) => "given".into(),
            // Nothing was sent. The person says when it goes on.
            Err(Error::LastTurnFailed) => {
                change(store, &session.session, |db| turns::stops(db, &session.session, Why::Error))?;
                "waiting".into()
            }
            Err(e) => format!("failed: {e}"),
        };
        if matches!(result, Err(Error::IdTaken)) {
            store.conn.execute("UPDATE follow_up SET key = NULL WHERE id = ?1", [followup.id])?;
        }
        set_status(store, &session.session, followup.id, &status)?;
        given += result.is_ok() as usize;
    }
    Ok(given)
}

/// Whether a session can take a follow-up. A busy one waits, so that a follow-up never joins the turn that is running,
/// whatever the agent would do with it. So does one that needs its user, and one that may be busy. Codex itself never
/// says, but its transcript does.
fn free(store: &Store, session: &LiveSession) -> Res<bool> {
    Ok(session.needs_you.is_none()
        && match session.busy {
            Some(busy) => !busy,
            None => session.agent == Agent::Codex && !turns::runs(&store.conn, &session.session)?,
        })
}

/// Finds the follow-ups that an agent took in what it wrote down since: then it has started on them. That also puts right
/// what was given up on while the agent had it.
pub(super) fn confirm(store: &Store) -> Res<()> {
    let taken: Vec<(i64, String, String, String, i64)> = store
        .conn
        .prepare_cached(
            // One that was sent again counts from its first try, which can be the one that arrived.
            "SELECT id, session, text, status, coalesce((SELECT min(claimed_at) FROM follow_up e WHERE e.session = f.session AND e.key = f.key), claimed_at)
             FROM follow_up f WHERE computer IS NULL AND claimed_at IS NOT NULL
               AND (status IN ('sending', 'given') OR status LIKE 'failed%' AND claimed_at > unixepoch() - 7 * 86400
                 AND NOT EXISTS (SELECT 1 FROM follow_up g WHERE g.session = f.session AND g.key = f.key AND g.id > f.id))
             ORDER BY claimed_at, id",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<Result<_, _>>()?;
    for (id, session, text, status, since) in taken {
        if status.starts_with("failed") && !unsure(&status) {
            continue;
        }
        if let Some(at) = arrived(store, &session, &text, since)? {
            let sql = "UPDATE follow_up SET status = 'sent', arrived = ?2 WHERE id = ?1 AND status = ?3";
            change(store, &session, |db| db.execute(sql, params![id, at, status]))?;
        }
    }
    Ok(())
}

/// When the agent wrote down a follow-up that it was given at `since`: the first message with its words after the last
/// one that was found. No agent but OpenCode writes our id beside them.
// shortcut: a text that begins with `<` can look like one that a tool wrote, so the reader leaves it out and this never
// finds it. Read the ids that Codex and VS Code give when that happens.
fn arrived(store: &Store, session: &str, text: &str, since: i64) -> Res<Option<String>> {
    let said: Vec<(String, String)> = store
        .conn
        .prepare_cached(
            "SELECT n.body, e.at FROM edge e JOIN node n ON n.id = e.src
             WHERE e.dst = 'session:' || ?1 AND e.rel = 'said_in' AND e.at >= strftime('%Y-%m-%dT%H:%M:%S', ?2, 'unixepoch')
               AND e.at > coalesce((SELECT max(arrived) FROM follow_up WHERE session = ?1), '') AND n.label = 'user' ORDER BY e.at",
        )?
        .query_map(params![session, since], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    if said.is_empty() {
        return Ok(None);
    }
    // An agent can change the ends of lines and trim the text.
    let words = |text: &str| pictures::split(text).1.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let wanted = words(&clean_body(text.trim()));
    Ok(said.into_iter().find(|(body, _)| words(body) == wanted).map(|(_, at)| at))
}

/// How long an agent that is free may take to start on a follow-up. Codex looks every 10 seconds for new ones.
const LATE: i64 = 120;

/// The follow-ups that an agent took and has not started on, while its session did nothing.
pub(super) fn late(store: &Store) -> Res<Vec<(i64, String)>> {
    let sql = format!(
        "SELECT f.id, f.session FROM follow_up f LEFT JOIN node n ON n.id = 'session:' || f.session
         WHERE f.status = 'given' AND max(f.claimed_at, coalesce(unixepoch(n.at), 0)) < unixepoch() - {LATE}"
    );
    Ok(store.conn.prepare_cached(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
}

/// Says of the late ones that nothing shows that they arrived, unless their agent works on something else. They never go
/// again by themselves.
pub(super) fn give_up(store: &Store, live: &[LiveSession], late: &[(i64, String)]) -> Res<()> {
    for (id, session) in late {
        let open = live.iter().find(|s| s.session == *session);
        if open.map_or(Ok(true), |s| free(store, s))? {
            set_status(store, session, *id, &format!("failed: {NOT_STARTED}"))?;
        }
    }
    Ok(())
}

/// "sent" always wins, because it is certain. Anything else only replaces "sending" and "given": a row that was already
/// given up on must not go back to waiting after the user has seen it fail. Those behind one that failed wait for the
/// person, because the next one could fail the same way.
pub(super) fn set_status(store: &Store, session: &str, id: i64, status: &str) -> Res<()> {
    change(store, session, |db| {
        let changed = db.execute(
            "UPDATE follow_up SET status = ?2 WHERE id = ?1 AND (status IN ('sending', 'given') OR ?2 = 'sent')",
            params![id, status],
        )?;
        let others = "SELECT EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND status = 'waiting')";
        // What a teammate may not do says nothing about the next one.
        let stops = status.starts_with("failed") && !status.ends_with(REFUSED) && !status.ends_with(free::KEPT);
        if changed > 0 && stops && db.query_row(others, [session], |r| r.get(0))? {
            turns::stops(db, session, Why::Error)?;
        }
        Ok(())
    })
}

/// The follow-up of session `?1` that goes next. None while its queue is paused, or while somebody edits it.
pub(super) fn next() -> String {
    let paused = turns::PAUSED;
    format!(
        "SELECT id FROM (SELECT id, held FROM follow_up WHERE session = ?1 AND status = 'waiting' ORDER BY now IS NULL, coalesce(place, id) LIMIT 1)
         WHERE coalesce(held, 0) <= unixepoch() AND NOT EXISTS (SELECT 1 FROM turn t WHERE t.session = ?1 AND {paused})"
    )
}

/// The mode that the one which goes next was sent with.
pub(super) fn next_mode(store: &Store, session: &str) -> Res<Option<String>> {
    let sql = format!("SELECT choice FROM follow_up WHERE id = ({})", next());
    Ok(chosen(store.conn.query_row(&sql, [session], |r| r.get(0)).optional()?.flatten()).mode)
}

/// The one that the person wants in the running turn.
const NEXT_NOW: &str = "SELECT id FROM follow_up WHERE session = ?1 AND status = 'waiting' AND now = 1 ORDER BY coalesce(place, id) LIMIT 1";

/// Whether the Claude Code mod in a session has something to do: one that can go, or one that it is sending.
pub(super) fn goes(db: &Connection, session: &str) -> rusqlite::Result<bool> {
    let sql = format!(
        "SELECT EXISTS ({}) OR EXISTS ({NEXT_NOW}) OR EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND status = 'sending')",
        next()
    );
    db.prepare_cached(&sql)?.query_row([session], |r| r.get(0))
}

/// Makes a change and then matches the session's `.waiting` file to the table, inside one write transaction,
/// so a message added at the same moment never loses its file.
pub(super) fn change<T>(
    store: &Store,
    session: &str,
    apply: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> Res<T> {
    let tx = Transaction::new_unchecked(&store.conn, TransactionBehavior::Immediate)?;
    let result = apply(&tx)?;
    // The mod only runs beside sessions of this computer.
    if let Some(folder) = data_folder(store).filter(|_| !session.starts_with('@')) {
        let file = signal(folder, session, "waiting");
        if goes(&tx, session)? || signal(folder, session, "renew").exists() {
            std::fs::create_dir_all(folder.join("claude"))?;
            std::fs::write(file, "")?;
        } else {
            let _ = std::fs::remove_file(file);
        }
    }
    tx.commit()?;
    Ok(result)
}

/// A follow-up that is being sent.
pub(super) struct Claimed {
    pub(super) id: i64,
    pub(super) text: String,
    /// The computer of a teammate. None for this one and for another one of the same person.
    pub(super) sender: Option<String>,
    /// Another agent session of this computer wrote it. It goes by the rules for what the person writes, and does not count
    /// as their words.
    told: bool,
    /// Tells an agent that it already has this message.
    pub(super) key: String,
    /// It goes into the running turn, and not behind it.
    pub(super) now: bool,
    /// What the session has to work with from this one on.
    pub(super) choice: Choice,
}

impl Claimed {
    /// Whether the person of this computer wrote it, here or on another computer of theirs.
    pub(super) fn by_person(&self) -> bool {
        self.sender.is_none() && !self.told
    }
}

/// Takes the session's first waiting row, unless its queue is paused. One statement, so only one process can win it; a
/// session whose agent has not started on the last one is skipped, so a later message never overtakes an earlier one.
pub(super) fn claim(store: &Store, session: &str) -> Res<Option<Claimed>> {
    let next = take(store, session, &next(), "'sending', 'given'")?;
    // The turn that the person meant is over.
    store.conn.execute(
        "UPDATE follow_up SET now = NULL WHERE session = ?1 AND status IN ('waiting', 'sending') AND now = 1",
        [session],
    )?;
    Ok(next.map(|next| Claimed { now: false, ..next }))
}

/// The same for a session that works: only one that `send_now` marked. It does not wait for the one that began the turn.
fn claim_now(store: &Store, session: &str) -> Res<Option<Claimed>> {
    take(store, session, NEXT_NOW, "'sending'")
}

fn take(store: &Store, session: &str, next: &str, no_other: &str) -> Res<Option<Claimed>> {
    let sql = format!(
        "UPDATE follow_up SET status = 'sending', claimed_at = unixepoch(), key = coalesce(key, lower(hex(randomblob(16))))
         WHERE id = ({next}) AND NOT EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND status IN ({no_other})) RETURNING id, text, iif({THEIRS}, sender, NULL), key, choice, told IS NOT NULL"
    );
    let row = |r: &rusqlite::Row| {
        Ok(Claimed {
            id: r.get(0)?,
            text: r.get(1)?,
            sender: r.get(2)?,
            key: r.get(3)?,
            now: true,
            choice: chosen(r.get(4)?),
            told: r.get(5)?,
        })
    };
    Ok(store.conn.query_row(&sql, [session], row).optional()?)
}

pub(super) const UNSURE: &str =
    "Sending was interrupted, so this may have arrived. Check the session before you send it again.";

pub(super) const NOT_STARTED: &str =
    "The agent took this, but did not start on it. It can still arrive, so check the session before you send it again.";

/// A process that died mid-send may or may not have delivered its row. Sending it again could make an
/// agent do the work twice, so it is marked failed and the user decides. Two minutes is well past the
/// longest a send can take, except in a Claude session whose plugin still runs: it can wait for a turn to end.
pub(super) fn fail_abandoned(store: &Store, data: Option<&Path>) -> Res<()> {
    let mut stmt = store
        .conn
        .prepare("SELECT id, session FROM follow_up WHERE status = 'sending' AND computer IS NULL AND claimed_at < unixepoch() - 120")?;
    let old: Vec<(i64, String)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (id, session) in old {
        if !data.is_some_and(|data| plugin_alive(data, &session)) {
            set_status(store, &session, id, &format!("failed: {UNSURE}"))?;
        }
    }
    Ok(())
}
