//! "Continue here" (ADR 0034): a session that is open in another program goes on in one of ours, as the same session, once
//! there is proof that the other one let go. Until then all that was written for it waits. "Let go" is the way back.

use crate::accounts::{self, Account, home};
use crate::agents::{QUICK, run_set};
use crate::begin::{keeps, moves};
use crate::delivery::{change, goes, open};
use crate::line::{has, ours};
use crate::queue::{check, check_session, enqueue_as, go_on, remove};
use crate::{
    Agent, Blocked, Error, Homes, LiveSession, Res, SCHEMA, What, acp, claude, cut_off, goes_on, known_project, line,
    note, program, source,
};
use agentmind::live::{Did, now};
use agentmind::models::Choice;
use agentmind::secrets::clean;
use agentmind::store::{Store, clip, held};
use agentmind::turns::{self, Why};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The rows are in `meta`, which no other device gets: `here:<session>` while it waits, and `not-here:<session>` with the
/// reason why it did not come.
#[derive(Default)]
struct Waits {
    /// Of the click, in seconds since 1970.
    at: i64,
    /// It goes on with another account, which can be the usual one: that has no id.
    switches: bool,
    account: Option<String>,
    /// The follow-up that was written for that account only.
    words: Option<i64>,
}

impl Waits {
    fn read(row: &str) -> Self {
        let row: Value = serde_json::from_str(row).unwrap_or_default();
        Self {
            at: row["at"].as_i64().unwrap_or(0),
            switches: row["switches"] == true,
            account: row["account"].as_str().map(String::from),
            words: row["words"].as_i64(),
        }
    }
}

/// While this is so, nothing goes to the session. For SQL.
pub(crate) fn waits(session: &str) -> String {
    format!("EXISTS (SELECT 1 FROM meta WHERE key = 'here:' || {session})")
}

pub(crate) fn is_waiting(store: &Store, session: &str) -> Res<bool> {
    Ok(store.conn.prepare_cached(&format!("SELECT {}", waits("?1")))?.query_row([session], |r| r.get(0))?)
}

/// Those that wait to go on here, and with a reason those that could not.
pub fn coming(store: &Store) -> Res<BTreeMap<String, Option<String>>> {
    let sql = "SELECT substr(key, instr(key, ':') + 1), iif(key LIKE 'here:%', NULL, value) FROM meta WHERE key LIKE 'here:%' OR key LIKE 'not-here:%'";
    let mut stmt = store.conn.prepare_cached(sql)?;
    Ok(stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
}

/// Whether the provider can prove that another program let go of a session, and goes on with it over a program of ours.
fn can(agent: Agent, transcript: &str) -> bool {
    match agent {
        Agent::Claude | Agent::Codex => true,
        // Version 2 has no list of what is open.
        Agent::Grok => transcript.ends_with("updates.jsonl"),
        Agent::Copilot | Agent::Kiro | Agent::Antigravity => acp::takes(transcript),
        Agent::Cursor | Agent::OpenCode | Agent::Cline => false,
    }
}

/// Only after a click of the person. `account` also has the words that they wrote to it, with what they chose for them. Can
/// take ten seconds.
pub fn continue_here(store: &Store, session: &str, account: Option<(Option<&Account>, &str, &Choice)>) -> Res<()> {
    check_session(session)?;
    store.conn.execute_batch(SCHEMA)?;
    let (path, _) = source(store, session)?.ok_or("That session is not on this computer.")?;
    let agent = Agent::of_source(&path);
    if !can(agent, &path) || account.is_some() && !accounts::same_session(&path) {
        return Err(
            "Its agent does not tell when another program lets go of a session, so it cannot go on here.".into()
        );
    }
    if !goes_on(agent)? {
        return Err(Error::NoCommand(program(agent).into()));
    }
    account.map_or(Ok(()), |(_, text, _)| check(text))?;
    let mut row = Waits {
        at: now(),
        switches: account.is_some(),
        account: account.and_then(|(to, ..)| to).map(|to| to.id.clone()),
        words: None,
    };
    save(store, session, &row)?;
    note(&store.conn, session, What::ComesHere, "");
    if let Some((_, text, choice)) = account {
        let choice = keeps(store, session, &path, choice)?;
        row.words = Some(enqueue_as(store, session, text, &choice)?);
        save(store, session, &row)?;
    }
    Ok(())
}

fn save(store: &Store, session: &str, row: &Waits) -> Res<()> {
    let Waits { at, switches, account, words } = row;
    let row = json!({ "at": at, "switches": switches, "account": account, "words": words }).to_string();
    change(store, session, |db| {
        forget(db, session)?;
        db.execute("INSERT INTO meta(key, value) VALUES ('here:' || ?1, ?2)", params![session, row]).map(drop)
    })
}

pub(crate) fn forget(db: &Connection, session: &str) -> rusqlite::Result<()> {
    db.execute("DELETE FROM meta WHERE key IN ('here:' || ?1, 'not-here:' || ?1)", [session]).map(drop)
}

/// It stays where it is open, and what waits goes there, also the words that were for another account.
pub fn stay(store: &Store, session: &str) -> Res<()> {
    check_session(session)?;
    store.conn.execute_batch(SCHEMA)?;
    let sql = "SELECT value FROM meta WHERE key = 'here:' || ?1";
    let row: Option<String> = store.conn.query_row(sql, [session], |r| r.get(0)).optional()?;
    let row: Waits = row.map(|row| Waits::read(&row)).unwrap_or_default();
    if let Some(words) = row.words {
        store.conn.execute("UPDATE follow_up SET login = NULL WHERE id = ?1", [words])?;
    }
    change(store, session, |db| forget(db, session))
}

/// The question can start a program, so after this many seconds it comes less often.
const SOON: i64 = 120;
const SELDOM: Duration = Duration::from_secs(30);

/// When each was looked at last, and how often it did not open since the other program let go.
static LOOKED: Mutex<BTreeMap<String, (Instant, u8)>> = Mutex::new(BTreeMap::new());

/// Opens those that the other program let go of. Their follow-ups then go as always.
pub(crate) fn look(store: &Store, homes: &Homes, agent: Agent) -> Res<()> {
    let mut stmt = store.conn.prepare_cached("SELECT substr(key, 6), value FROM meta WHERE key LIKE 'here:%'")?;
    let all = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(String, String)>, _>>()?;
    for (session, row) in all {
        let Some((path, folder)) = source(store, &session)? else { continue };
        if Agent::of_source(&path) != agent {
            continue;
        }
        let row = Waits::read(&row);
        let known = held(&LOOKED).get(&session).copied();
        if known.is_some_and(|(at, _)| now() - row.at > SOON && at.elapsed() < SELDOM) {
            continue;
        }
        let tries = known.map_or(0, |(_, tries)| tries);
        held(&LOOKED).insert(session.clone(), (Instant::now(), tries));
        let live = LiveSession::free(agent, session.as_str(), folder);
        let why = match take(store, homes, &live, &path, &row) {
            Ok(false) | Err(Error::Blocked(Blocked::OpenElsewhere)) => continue,
            Ok(true) => None,
            // AgentMind asks for the account when a message goes.
            Err(Error::OtherAccount) => Some("This session was started with another Claude account. Write to it, and AgentMind asks which one it goes on with.".to_string()),
            // The other program can need a moment until it is quite gone.
            Err(Error::Told(_)) if tries == 0 => {
                held(&LOOKED).insert(session.clone(), (Instant::now(), 1));
                continue;
            }
            Err(why) => Some(clip(&clean(&why.to_string()), 300)),
        };
        held(&LOOKED).remove(&session);
        // The other account did not get them, and they are for no other one.
        if let Some(words) = row.words.filter(|_| why.is_some()) {
            let _ = remove(store, &session, words);
        }
        change(store, &session, |db| {
            forget(db, &session)?;
            // A message that waits says itself what is wrong.
            let Some(why) = why.as_ref().filter(|_| !goes(db, &session).unwrap_or(false)) else { return Ok(()) };
            db.execute("INSERT INTO meta(key, value) VALUES ('not-here:' || ?1, ?2)", [&session, why]).map(drop)
        })?;
    }
    Ok(())
}

/// False while the other program has it. The others are looked at by `open`, right before it starts anything.
fn take(store: &Store, homes: &Homes, live: &LiveSession, path: &str, row: &Waits) -> Res<bool> {
    if has(&live.session) {
        return Ok(true);
    }
    let mut job = None;
    if live.agent == Agent::Claude {
        let Some(left) = claude::left(&homes.data, &live.session)? else { return Ok(false) };
        job = left;
    } else if !can(live.agent, path) {
        return Err(Blocked::OpenElsewhere.into());
    }
    if row.switches {
        let to = accounts::chosen(&homes.data, live.agent, row.account.as_deref())?;
        moves(homes, &live.session, path, &known_project(store, &live.cwd)?, to.as_ref())?;
        go_on(store, &live.session)?; // That account has credit of its own.
    }
    if live.agent == Agent::Claude {
        claude::look_again(&live.session);
    }
    open(store, homes, live, job.as_ref()).map(|()| true)
}

/// Ends our program, so that the person can open the session somewhere else. `sure` says that they know what else ends.
/// What waits stays until they go on with it here. Can take fifteen seconds.
pub fn let_go(store: &Store, homes: &Homes, session: &str, sure: bool) -> Res<()> {
    check_session(session)?;
    let line = ours(session).ok_or("AgentMind does not run this session, so there is nothing to let go.")?;
    let live = line.live();
    let works = live.busy == Some(true) || live.needs_you.is_some();
    if !sure && (works || !line.behind().is_empty()) {
        return Err("It works, so it was not let go.".into());
    }
    if works {
        let turn = line.join().0.into_iter().rev().find_map(|(did, _)| match did {
            Did::Turn(turn) => Some(turn),
            _ => None,
        });
        // So its transcript says that it was stopped. What does not stop ends with its program.
        if let Some(turn) = turn {
            let _ = line.stop(&turn);
        }
    }
    let ended = line.close();
    line::end(session);
    cut_off::over(&homes.data, live.agent, session);
    store.conn.execute_batch(SCHEMA)?;
    line.settle(store)?;
    change(store, session, |db| {
        // Else what waits would start it again at once.
        if works || goes(db, session)? { turns::stops(db, session, Why::Stopped) } else { Ok(()) }
    })?;
    note(&store.conn, session, What::LetGo, "");
    if ended { Ok(()) } else { Err("Its program does not end. End it yourself.".into()) }
}

/// Opens a session of Claude Code in Claude's own app (<https://code.claude.com/docs/en/desktop#coming-from-the-cli>), only
/// after a click. Claude Code itself refuses one that is open somewhere else.
pub fn open_in_app(store: &Store, homes: &Homes, session: &str) -> Res<()> {
    check_session(session)?;
    if has(session) {
        return Err("AgentMind still runs this session. Let it go first.".into());
    }
    let (path, folder) = source(store, session)?.ok_or("That session is not on this computer.")?;
    if Agent::of_source(&path) != Agent::Claude {
        return Err("Only sessions of Claude Code open in Claude's app.".into());
    }
    let own = home(&homes.data, Path::new(&path));
    let set = |command: &mut std::process::Command| {
        accounts::enter(command, Agent::Claude, own.as_deref());
        command.current_dir(&folder);
    };
    run_set("claude", &["--desktop", "--resume", session], &set, QUICK)?.checked().map(drop)
}
