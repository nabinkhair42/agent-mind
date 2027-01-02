//! How a follow-up reaches its agent, once and in order, and how we know that it did.

mod add_on;
mod arrived;

use super::begin::{REFUSED, may_start};
use super::queue::{chosen, command, commands, offered};
use super::{
    Agent, Blocked, Error, Homes, LiveSession, Res, SCHEMA, acp, claude, codex, cut_off, data_folder, free, here, lead,
    live_sessions, log, opencode, runs_itself, unsure, vscode,
};
use crate::line::has;
use crate::queue::{STARTS, THEIRS};
pub use add_on::tasks_ended;
pub use add_on::{CLAUDE_KEEPS, claude_done, claude_next, renew_mods, signs};
pub(crate) use add_on::{behind, let_go, mod_is_new, mod_says, not_behind, plugin_alive, signal};
use agentmind::ingest::Ingester;
use agentmind::models::Choice;
use agentmind::opencode::Database;
use agentmind::store::{Lead, Store, held};
use agentmind::turns::Why;
use agentmind::{attached, pictures, steps, turns};
pub use arrived::link;
pub(crate) use arrived::{confirm, fail_abandoned, give_up, in_time, late};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::cell::LazyCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Mutex;

/// Safe to call from several processes, and at the same time for every agent.
pub fn deliver(store: &Store, homes: &Homes, agent: Agent) -> Res<usize> {
    store.conn.execute_batch(SCHEMA)?;
    // Before the agent is asked: what was read by now is over, or its session says that it works.
    confirm(store)?;
    // The graph, opened at most once a round: reading a session needs it open for writing, and opening is not cheap.
    let mut own = None;
    here::look(store, homes, agent)?;
    let elsewhere = |session: &str| agent == Agent::Codex && codex::is_elsewhere(homes, session);
    // Asked once a round, and only when a turn ran there.
    let runs = LazyCell::new(|| match agent {
        Agent::OpenCode => !opencode::is_off(&homes.opencode),
        _ => vscode::runs(&homes.vscode),
    });
    let server = |session: &str| {
        let theirs = agent == Agent::OpenCode || agent == Agent::Copilot && !runs_itself(store, session)?;
        Ok(theirs.then(|| *runs))
    };
    cut_off::go_on(store, &mut own, &homes.data, agent, elsewhere, server)?;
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
        let mut refused: Vec<_> = wanted
            .iter()
            .filter(|(session, _)| theirs.contains(session) && !may_start(store, agent, session).unwrap_or(false))
            .cloned()
            .collect();
        let mut stmt = store.conn.prepare_cached(&format!(
            "SELECT session FROM follow_up WHERE status = 'waiting' AND computer IS NULL GROUP BY session HAVING NOT max({STARTS})"
        ))?;
        let closed = stmt.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
        let start: Vec<_> =
            wanted.iter().filter(|one| !refused.contains(one) && !closed.contains(&one.0)).cloned().collect();
        let listed = match agent {
            Agent::OpenCode => opencode::sessions(&homes.opencode, &start),
            Agent::Copilot => {
                let editor = vscode::sessions(&homes.vscode, &start);
                if editor.is_err() {
                    // Nobody knows anything of its sessions then. Those of the terminal go on without it.
                    let itself = |session: &str| runs_itself(store, session).unwrap_or(false);
                    refused.retain(|(session, _)| itself(session));
                    late.retain(|(_, session)| itself(session));
                }
                over_acp(store, agent, &start).map(|own| [editor.unwrap_or_default(), own].concat())
            }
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
            &mut own,
            agent,
            refused
                .iter()
                .map(|(session, _)| session)
                .filter(|session| live.iter().all(|open| open.session != **session)),
        )?;
    }
    if agent == Agent::Claude {
        return claude::deliver(store, homes, &mut own);
    }
    // After the agent gave its state, so that a stop until then is seen.
    let finished = if agent == Agent::Codex && any { codex::finished(store, &live)? } else { Vec::new() };
    live.retain(|s| caught_up(store, &mut own, &s.session));
    if agent == Agent::Codex {
        // After a stop, one that is open elsewhere keeps what it gets, and starts it only when the person wrote there.
        live.retain(|s| has(&s.session) || !turns::stopped(&store.conn, &s.session).unwrap_or(true));
    }
    live.extend(finished.into_iter().filter(|s| caught_up(store, &mut own, &s.session)));
    deliver_to(store, &live, |session, followup| hand_over(store, homes, session, followup))
}

fn refuse<'a>(
    store: &Store,
    own: &mut Option<Store>,
    agent: Agent,
    refused: impl Iterator<Item = &'a String>,
) -> Res<()> {
    for session in refused {
        // What it wrote down since the last reading can name its rights.
        if !caught_up(store, own, session) || may_start(store, agent, session)? {
            continue;
        }
        let sql = format!(
            "UPDATE follow_up SET status = ?2 WHERE session = ?1 AND status = 'waiting' AND computer IS NULL AND {THEIRS}"
        );
        change(store, session, |db| db.execute(&sql, params![session, format!("failed: {REFUSED}")]))?;
    }
    Ok(())
}

fn hand_over(store: &Store, homes: &Homes, session: &LiveSession, followup: &Claimed) -> Res<()> {
    let Claimed { key, text, now, choice, .. } = followup;
    match session.agent {
        // The person took the role back while it waited.
        _ if let Err(why) = lead::may_choose(store, &session.session, followup) => Err(why),
        agent if let Err(why) = free::check(store, homes, agent, &session.session, followup) => Err(why),
        Agent::Codex => {
            // One that is not read yet is open, and its account is found by that.
            let home = match source(store, &session.session)? {
                Some((path, _)) => homes.codex_of(&path)?,
                None => codex::home_of(homes, &session.session),
            };
            let elsewhere = !has(&session.session);
            if *now
                && elsewhere
                && !(followup.login && home.moved())
                && codex::join(&home, &session.session, key, text)?
            {
                return Ok(());
            }
            let may_start = followup.sender.is_none() || may_start(store, Agent::Codex, &session.session)?;
            free::around(&homes.data, &session.session, choice, || {
                codex::send(store, &homes.data, &home, session, followup, may_start)
            })
        }
        _ if runs_itself(store, &session.session)? => {
            acp::send(store, &homes.data, session, followup, followup.sender.is_none())
        }
        Agent::OpenCode | Agent::Copilot => {
            offered(text, || commands(homes, session.agent, &session.session))?;
            let (text, pictures) = with_pictures(&homes.data, text, followup.sender.as_deref())?;
            let words = Words { key, text: &text, now: *now, pictures: &pictures, choice };
            let sent = match session.agent {
                Agent::OpenCode => opencode::send(&homes.opencode, &session.session, &words, &|| {
                    // It can end after `cut_off::go_on` has looked. A new one would go on with the turn, and nobody would
                    // be told.
                    if cut_off::unfinished(&homes.data, Agent::OpenCode, &session.session) {
                        return Err(Error::CutOff);
                    }
                    crate::agents::start_opencode()
                }),
                _ => vscode::send(
                    &homes.vscode,
                    &session.session,
                    &words,
                    turns::went_on(&store.conn, &session.session)?,
                ),
            };
            if sent.as_ref().err().is_none_or(|why| unsure(&why.to_string())) {
                cut_off::works(store, &homes.data, session.agent, &session.session);
            }
            sent
        }
        Agent::Claude | Agent::Antigravity | Agent::Kiro | Agent::Cursor | Agent::Grok | Agent::Cline => {
            Err("AgentMind cannot send follow-ups to this agent.".into())
        }
    }
}

/// The program of a session that nobody has open, without a word to its agent. An error says that it did not start.
pub(crate) fn open(store: &Store, homes: &Homes, live: &LiveSession, job: Option<&serde_json::Value>) -> Res<()> {
    let nothing = Claimed::nothing();
    match live.agent {
        Agent::Claude => claude::go_on(store, &homes.data, live, job, &nothing),
        _ => hand_over(store, homes, live, &nothing),
    }
}

fn over_acp(store: &Store, agent: Agent, start: &[(String, String)]) -> Res<Vec<LiveSession>> {
    Ok([crate::line::sessions(store, agent)?, acp::finished(store, agent, start)?].concat())
}

/// Its kind and its bytes in base64.
pub(super) type Sent = (&'static str, String);

pub(super) struct Words<'a> {
    /// The same one never arrives twice.
    pub key: &'a str,
    pub text: &'a str,
    pub now: bool,
    pub pictures: &'a [Sent],
    pub choice: &'a Choice,
}

/// A command has no place for pictures, so there their paths stay in the text. They also stay when a teammate names a
/// picture that another person sent.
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

pub(super) fn waiting(store: &Store) -> Res<Vec<String>> {
    let mut stmt = store
        .conn
        .prepare_cached("SELECT DISTINCT session FROM follow_up WHERE status = 'waiting' AND computer IS NULL")?;
    Ok(stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// Its transcript, which names its agent, and its folder.
pub(super) fn source(store: &Store, session: &str) -> Res<Option<(String, String)>> {
    let find = |sql| {
        let mut stmt = store.conn.prepare_cached(sql)?;
        stmt.query_row([session], |r| Ok((r.get(0)?, r.get(1)?))).optional()
    };
    // The helpers of Claude Code can have the id of their session, and come after it.
    let first: Option<(String, String)> =
        find("SELECT path, cwd FROM source WHERE session = ?1 ORDER BY path LIMIT 1")?;
    Ok(match first {
        // After an edit in Codex a session goes on in a newer one.
        Some((path, _)) if Agent::of_source(&path) == Agent::Codex => {
            find("SELECT path, cwd FROM source WHERE session = ?1 ORDER BY path DESC LIMIT 1")?
        }
        first => first,
    })
}

/// The model and the effort that its transcript names last.
pub fn last_used(store: &Store, session: &str) -> Res<Choice> {
    let sql = "SELECT used FROM source WHERE session = ?1 ORDER BY path LIMIT 1";
    let used: Option<String> = store.conn.prepare_cached(sql)?.query_row([session], |r| r.get(0)).optional()?.flatten();
    Ok(used.map(|used| Choice::from_body(&used)).unwrap_or_default())
}

pub(crate) fn read(store: &Store, own: &mut Option<Store>, session: &str) -> Res<()> {
    let Some(graph) = store.conn.path().filter(|path| !path.is_empty()) else { return Ok(()) };
    let mut stmt = store.conn.prepare_cached("SELECT path FROM source WHERE session = ?1")?;
    let paths = stmt.query_map([session], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
    let mut ingester = Ingester::new();
    let own = match own {
        Some(open) => open,
        empty => empty.insert(Store::open(Path::new(graph))?),
    };
    for path in &paths {
        let agent = Agent::of_source(path);
        if let (Agent::OpenCode, Some((db, id))) = (agent, path.rsplit_once('#')) {
            let Some(db) = Database::open(Path::new(db))? else { continue };
            if let Some(session) = db.sessions.iter().find(|s| s.id == id) {
                db.read(&mut ingester, own, session)?;
            }
        } else if let Some(file) = steps::file(path) {
            ingester.file(own, agent, &file)?;
        }
    }
    spoke(store, session)
}

/// In seconds. What keeps a record from being read for a moment, such as a graph that is busy, is over by then.
const READS_AGAIN: i64 = 5 * 60;

/// Since when nothing of a session could be read, and the last try.
pub(super) static UNREAD: Mutex<BTreeMap<String, (i64, i64)>> = Mutex::new(BTreeMap::new());

/// Like `read`. An error has to be said to the person when its second part is true.
pub(super) fn read_in_time(
    store: &Store,
    own: &mut Option<Store>,
    session: &str,
    now: i64,
) -> Result<(), (Error, bool)> {
    let done = catch_unwind(AssertUnwindSafe(|| read(store, own, session)))
        .unwrap_or_else(|_| Err("an unexpected problem in AgentMind".into()));
    let mut all = held(&UNREAD);
    let Err(e) = done else {
        all.remove(session);
        return Ok(());
    };
    let (since, last) = all.entry(session.into()).or_insert((now, now));
    if now - *last > READS_AGAIN {
        *since = now; // Nobody tried meanwhile.
    }
    *last = now;
    Err((e, now - *since >= READS_AGAIN))
}

/// Why nothing was sent.
pub(super) fn unread(e: &Error) -> String {
    format!("AgentMind cannot read the record of this session, so nothing was sent: {e}")
}

/// The reader can be behind, most of all after a start, and a stop it has not seen would not hold the follow-up back.
/// False when a follow-up has to wait because the session could not be read. After a few minutes the first one fails.
pub(super) fn caught_up(store: &Store, own: &mut Option<Store>, session: &str) -> bool {
    caught_up_at(store, own, session, agentmind::live::now()).unwrap_or_else(|e| {
        eprintln!("agentmind: a follow-up waits, because its session could not be read: {e}");
        false
    })
}

pub(super) fn caught_up_at(store: &Store, own: &mut Option<Store>, session: &str, now: i64) -> Res<bool> {
    spoke(store, session)?;
    if !goes(&store.conn, session)? {
        return Ok(true);
    }
    let Err((e, long)) = read_in_time(store, own, session, now) else { return Ok(true) };
    eprintln!("agentmind: a follow-up waits, because its session could not be read: {e}");
    if long && let Some(next) = claim(store, session)? {
        set_status(store, session, next.id, &format!("failed: {}", unread(&e)))?;
    }
    Ok(false)
}

/// New words end a pause also when the stop before them was read only after them. Like `turns::speaks`.
fn spoke(store: &Store, session: &str) -> Res<()> {
    let sql = format!(
        "UPDATE turn SET go_on = said.at FROM (SELECT max(at) AS at FROM follow_up
           WHERE session = ?1 AND status = 'waiting' AND computer IS NULL AND wish IS NULL AND (NOT {THEIRS} AND told IS NULL OR again IS NOT NULL)) AS said
         WHERE session = ?1 AND coalesce(why, '') <> 'credit' AND said.at > max(unixepoch(paused), coalesce(go_on, 0))"
    );
    store.conn.prepare_cached(&sql)?.execute([session])?;
    Ok(())
}

/// One at a time, and the next only when the agent wrote that one down and is free: after an error it can take all it
/// has at once and lose it. Open sessions of Claude Code are not in `live`: their add-on collects its own.
pub(super) fn deliver_to(
    store: &Store,
    live: &[LiveSession],
    send: impl Fn(&LiveSession, &Claimed) -> Res<()>,
) -> Res<usize> {
    let mut given = 0;
    for session in live.iter().filter(|s| s.can_send) {
        let next = match session.busy {
            _ if free(store, session)? => claim(store, &session.session)?,
            Some(true) if session.joins && session.needs_you.is_none() => {
                claim_now(store, &session.session, claude::lent(&session.session))?
            }
            _ => None,
        };
        let Some(followup) = next else { continue };
        let begins = agentmind::live::now();
        // A panic must not keep the follow-ups to other agents waiting.
        let result = catch_unwind(AssertUnwindSafe(|| send(session, &followup))).unwrap_or_else(|_| Err(UNSURE.into()));
        let sure = |e: &Error| {
            !matches!(e, Error::LastTurnFailed | Error::OtherAccount | Error::CutOff | Error::Later | Error::IdTaken)
                && !unsure(&e.to_string())
        };
        if let Err(e) = &result
            && followup.chosen_by_agent()
            && sure(e)
        {
            lead::without_choice(store, &session.session, &followup, &e.to_string())?;
            continue;
        }
        if result.is_ok() {
            lead::note_choice(store, &session.session, &followup, begins)?;
        }
        let status = match &result {
            Ok(()) if followup.sender.is_none() && command(&followup.text).is_some() => "sent".to_string(),
            Ok(()) => "given".into(),
            // Nothing was sent. The person says when it goes on.
            Err(Error::LastTurnFailed) => {
                change(store, &session.session, |db| turns::stops(db, &session.session, Why::Error))?;
                "waiting".into()
            }
            Err(Error::OtherAccount | Error::CutOff | Error::Later) => "waiting".into(),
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

/// So a follow-up never joins the running turn, whatever the agent would do with it. Codex itself never says whether it
/// is busy, but its transcript does.
fn free(store: &Store, session: &LiveSession) -> Res<bool> {
    Ok(session.needs_you.is_none()
        && match session.busy {
            Some(busy) => !busy,
            None => session.agent == Agent::Codex && !turns::runs(&store.conn, &session.session)?,
        })
}

/// "sent" always wins, because it is certain. A row that was already given up on must not go back to waiting. Those
/// behind one that failed wait for the person, because the next one could fail the same way.
pub(super) fn set_status(store: &Store, session: &str, id: i64, status: &str) -> Res<()> {
    change(store, session, |db| {
        if status.ends_with(free::KEPT) && cut_off::asks_person(db, session, id)? {
            return Ok(());
        }
        let changed = db.execute(
            "UPDATE follow_up SET status = ?2 WHERE id = ?1 AND (status IN ('sending', 'given') OR ?2 = 'sent')",
            params![id, status],
        )?;
        let others = "SELECT EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND status = 'waiting')";
        // What a teammate may not do says nothing about the next one. One for another account neither, and where nothing at
        // all goes in, the next one says so itself.
        let open = Blocked::OpenElsewhere.to_string();
        let stops = status.starts_with("failed")
            && ![REFUSED, free::KEPT, open.as_str()].iter().any(|why| status.ends_with(why));
        // Words of an agent, and what AgentMind writes to one, are in no queue of the person: `told` says so for a
        // session here and for one that a teammate's device relayed. Only the sender hears of them (issue 118).
        let mine = "SELECT told IS NULL FROM follow_up WHERE id = ?1";
        let stops = stops && db.query_row(mine, [id], |r| r.get(0))?;
        if changed > 0 && stops && db.query_row(others, [session], |r| r.get(0))? {
            turns::stops(db, session, Why::Error)?;
            // Only this one is the reason now, so `confirm` knows whose stop to lift when it arrives after all.
            let whose = "UPDATE follow_up SET stopped = iif(id = ?2, 1, NULL) WHERE session = ?1 AND (id = ?2 OR stopped IS NOT NULL)";
            db.execute(whose, params![session, id])?;
        }
        Ok(())
    })
}

pub(super) fn given(store: &Store, session: &str, key: &str) -> Res<Option<i64>> {
    let sql = "SELECT id FROM follow_up WHERE session = ?1 AND key = ?2 AND status IN ('sending', 'given') ORDER BY id DESC LIMIT 1";
    Ok(store.conn.query_row(sql, [session, key], |row| row.get(0)).optional()?)
}

pub(super) fn next() -> String {
    let (paused, comes) = (turns::PAUSED, here::waits("?1"));
    format!(
        "SELECT id FROM (SELECT id, held FROM follow_up WHERE session = ?1 AND status = 'waiting' ORDER BY now IS NULL, coalesce(place, id) LIMIT 1)
         WHERE coalesce(held, 0) <= unixepoch() AND NOT {comes} AND NOT EXISTS (SELECT 1 FROM turn t WHERE t.session = ?1 AND {paused})"
    )
}

pub(super) fn next_mode(store: &Store, session: &str) -> Res<Option<String>> {
    let sql = format!("SELECT choice FROM follow_up WHERE id = ({})", next());
    Ok(chosen(store.conn.query_row(&sql, [session], |r| r.get(0)).optional()?.flatten()).mode)
}

/// `send_now` marked it, or an agent of the person wrote it, here or there (ADR 0007). An agent ends no pause, and goes behind
/// the person. Its words with a choice wait, because not every agent can change its model in a turn.
pub(super) fn next_now() -> String {
    let (paused, comes) = (turns::PAUSED, here::waits("?1"));
    format!(
        "SELECT id FROM follow_up WHERE session = ?1 AND status = 'waiting' AND NOT {comes}
           AND NOT {THEIRS} AND (told IS NULL AND now = 1 OR told IS NOT NULL AND choice IS NULL AND coalesce(held, 0) <= unixepoch()
             AND NOT EXISTS (SELECT 1 FROM turn t WHERE t.session = ?1 AND {paused}))
         ORDER BY told IS NOT NULL, coalesce(place, id) LIMIT 1"
    )
}

pub(super) fn joins(db: &Connection, session: &str) -> rusqlite::Result<bool> {
    db.prepare_cached(&format!("SELECT EXISTS ({})", next_now()))?.query_row([session], |r| r.get(0))
}

pub(super) fn goes(db: &Connection, session: &str) -> rusqlite::Result<bool> {
    let sql = format!(
        "SELECT EXISTS ({}) OR EXISTS ({}) OR EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND status = 'sending')",
        next(),
        next_now()
    );
    db.prepare_cached(&sql)?.query_row([session], |r| r.get(0))
}

/// The session's `.waiting` file changes in the same transaction, so a message added at that moment never loses its
/// file.
pub(super) fn change<T>(
    store: &Store,
    session: &str,
    apply: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> Res<T> {
    let tx = Transaction::new_unchecked(&store.conn, TransactionBehavior::Immediate)?;
    let result = apply(&tx)?;
    log::follow(&tx, Some(session)).unwrap_or_else(|e| eprintln!("agentmind: not in the log: {e}"));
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

pub(super) struct Claimed {
    pub(super) id: i64,
    pub(super) text: String,
    /// A computer that is not connected any more, see `queue::THEIRS`. None for this one and for a connected one, whose words have
    /// the rights of the session. What comes with a sender gets narrower rights.
    pub(super) sender: Option<String>,
    /// Another agent session here wrote it: it goes by the rules for the person's words, and does not count as theirs.
    told: bool,
    /// The id of that session as the graph here knows it, with `session:`. Empty when nobody knows it.
    pub(super) by: String,
    /// It is the control room of this session.
    pub(super) lead: Option<Lead>,
    /// So it goes also into a session that works without checks.
    pub(super) pushed: bool,
    /// Its person picked this session with @ in a message to the one that wrote it, when it wrote this.
    pub(super) named: bool,
    pub(super) key: String,
    pub(super) now: bool,
    pub(super) choice: Choice,
    /// The person chose the account of the session with it.
    pub(super) login: bool,
}

impl Claimed {
    /// No words, only the program of the session.
    pub(super) fn nothing() -> Self {
        Self {
            id: 0,
            text: String::new(),
            sender: None,
            told: false,
            by: String::new(),
            lead: None,
            pushed: false,
            named: false,
            key: String::new(),
            now: false,
            choice: Choice::default(),
            login: false,
        }
    }

    pub(super) fn by_person(&self) -> bool {
        self.sender.is_none() && !self.told
    }

    /// Also into a session that works without checks.
    pub(super) fn may_go_free(&self) -> bool {
        self.by_person() || self.pushed || self.named
    }

    pub(super) fn chosen_by_agent(&self) -> bool {
        self.sender.is_none() && self.told && self.choice != Choice::default()
    }
}

/// One statement, so only one process can win it. A session whose agent has not started on the last one is skipped, so
/// a later message never overtakes an earlier one.
pub(super) fn claim(store: &Store, session: &str) -> Res<Option<Claimed>> {
    let next = take(store, session, &next(), "'sending', 'given'", "now")?;
    // The turn that the person meant is over. Without a row the one before it has not started yet, and that turn can
    // still begin, so "send now" stands.
    if next.is_some() {
        store.conn.execute(
            "UPDATE follow_up SET now = NULL WHERE session = ?1 AND status IN ('waiting', 'sending') AND now = 1",
            [session],
        )?;
    }
    Ok(next.map(|next| Claimed { now: false, ..next }))
}

/// It does not wait for the one that began the turn. `mine`: only what the person wrote.
fn claim_now(store: &Store, session: &str, mine: bool) -> Res<Option<Claimed>> {
    let next = next_now();
    let next =
        if mine { format!("SELECT id FROM ({next}) JOIN follow_up USING (id) WHERE told IS NULL") } else { next };
    take(store, session, &next, "'sending'", "1")
}

fn take(store: &Store, session: &str, next: &str, no_other: &str, now: &str) -> Res<Option<Claimed>> {
    let sql = format!(
        "UPDATE follow_up SET status = 'sending', now = {now}, claimed_at = unixepoch(), key = coalesce(key, lower(hex(randomblob(16))))
         WHERE id = ({next}) AND NOT EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND status IN ({no_other})) RETURNING id, text, iif({THEIRS}, sender, NULL), key, choice, told IS NOT NULL, coalesce(told, ''), coalesce(mark, ''), led = 1, login IS NOT NULL, named = 1"
    );
    let row = |r: &rusqlite::Row| {
        let claimed = Claimed {
            id: r.get(0)?,
            text: r.get(1)?,
            sender: r.get(2)?,
            key: r.get(3)?,
            now: true,
            choice: chosen(r.get(4)?),
            told: r.get(5)?,
            login: r.get(9)?,
            by: r.get(6)?,
            lead: None,
            pushed: false,
            named: r.get::<_, Option<bool>>(10)? == Some(true),
        };
        Ok((claimed, r.get::<_, String>(7)?, r.get::<_, Option<bool>>(8)? == Some(true)))
    };
    let mut taken = None;
    if let Some((one, mark, led)) = store.conn.query_row(&sql, [session], row).optional()? {
        let (lead, pushed) = if one.told { lead::role(store, &one.by, session, &mark, led)? } else { (None, false) };
        taken = Some(Claimed { lead, pushed, ..one });
    }
    if let Some(taken) = &taken {
        if taken.choice.model.is_some() {
            store.chose_model(session)?;
        }
        log::follow(&store.conn, Some(session)).unwrap_or_else(|e| eprintln!("agentmind: not in the log: {e}"));
    }
    Ok(taken)
}

pub(super) const UNSURE: &str =
    "Sending was interrupted, so this may have arrived. Check the session before you send it again.";

pub(super) const NOT_STARTED: &str =
    "The agent took this, but did not start on it. It can still arrive, so check the session before you send it again.";
