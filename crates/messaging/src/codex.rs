mod commands;
mod line;
mod server;
mod shared;
mod told;

pub use commands::{commands, skill, skills};
pub use line::start;
use server::switch as change;
pub use server::{ELSEWHERE, is_apart, join, listen, note_joins, permit, runs, stop};
pub use shared::{Place, share_locks};

use crate::accounts::{self, Account};
use crate::agents::{self, QUICK, ask_codex, older};
use crate::delivery::Claimed;
use crate::line::{has, sessions as ours};
use crate::queue::STARTS;
use crate::{Agent, AgentState, Blocked, Homes, LiveSession, REFUSED, Res};
use agentmind::store::Store;
use agentmind::{ingest, models::Choice, modes, turns};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The first Codex that goes on with the sandbox and the approval rule that a session was saved with.
const NEEDED: &str = "0.174.0";
/// The first Codex with `codex queue`, which hands a session that is open elsewhere a message: `Subcommand::Queue` in
/// `codex-rs/cli/src/main.rs` of openai/codex, first in rust-v0.149.0.
const QUEUES: &str = "0.149.0";

pub fn sessions(store: &Store, homes: &Homes) -> Res<Vec<LiveSession>> {
    // Asked first, because one that ends now is not open elsewhere.
    let known = line::ids();
    let mut others = Vec::new();
    for (home, mut live) in open_in(&homes.codexes()) {
        live.retain(|open| !known.contains(&open.session));
        for session in &mut live {
            // From the turns in its transcript. Codex itself does not say it.
            session.busy = turns::busy(&store.conn, &session.session)?;
        }
        note_joins(&home, &mut live);
        others.append(&mut live);
    }
    let mut all = ours(store, Agent::Codex)?;
    others.retain(|open| all.iter().all(|ours| ours.session != open.session));
    if !others.is_empty() && !queues(agents::programs(Agent::Codex).runs.and_then(|copy| copy.version).as_deref()) {
        // What is written waits, until the session is closed there or a newer Codex is found.
        others.iter_mut().for_each(|open| (open.can_send, open.blocked) = (false, Some(Blocked::OldCodex)));
    }
    all.append(&mut others);
    Ok(all)
}

/// Codex holds a lock on `thread-writer-locks/<session>.lock` for as long as a session is open. The homes share them, so
/// each comes once, under the home where it lies.
// shortcut: that folder is not documented, use a session list command when Codex has one.
fn open_in(homes: &[PathBuf]) -> BTreeMap<PathBuf, Vec<LiveSession>> {
    let mut open: BTreeMap<String, &PathBuf> = BTreeMap::new();
    for home in homes {
        let locks = std::fs::read_dir(home.join("thread-writer-locks")).into_iter().flatten().flatten();
        let held = locks.filter(|entry| is_locked(&entry.path()));
        let ids = held.filter_map(|entry| Some(entry.file_name().to_str()?.strip_suffix(".lock")?.to_string()));
        // Not `.coordination.lock`.
        for id in ids.filter(|id| id.len() == 36) {
            open.entry(id).or_insert(home);
        }
    }
    let mut found: BTreeMap<_, Vec<_>> = BTreeMap::new();
    if open.is_empty() {
        return found; // Skips listing every transcript.
    }
    let rollouts = ingest::transcripts(&homes.iter().map(|home| (Agent::Codex, home.as_path())).collect::<Vec<_>>());
    for (id, first) in open {
        let path = newest(&rollouts, &id);
        let meta = path.and_then(|path| first_row(path)).unwrap_or_default();
        let home = path.and_then(|path| homes.iter().find(|home| path.starts_with(home))).unwrap_or(first);
        let session = session(id, meta["payload"]["cwd"].as_str().unwrap_or_default().into(), None);
        found.entry(home.clone()).or_default().push(session);
    }
    found
}

fn session(id: String, cwd: String, busy: Option<bool>) -> LiveSession {
    LiveSession { busy, ..LiveSession::free(Agent::Codex, id, cwd) }
}

fn transcript(home: &Path, session: &str) -> Option<PathBuf> {
    newest(&ingest::transcripts(&[(Agent::Codex, home)]), session).cloned()
}

/// After an edit in Codex a session goes on in a newer file, `…-<session>_<segment>.jsonl`. Its rights are those in there.
fn newest<'a>(all: &'a [(Agent, PathBuf)], session: &str) -> Option<&'a PathBuf> {
    let ends = [format!("{session}.jsonl"), format!("{session}_")];
    let named = all.iter().map(|(_, path)| path).filter(|path| {
        let path = path.to_string_lossy();
        ends.iter().any(|end| path.contains(end))
    });
    // For a moment one can be there compressed as well, and Codex reads the plain one.
    named.max_by_key(|path| (path.to_string_lossy().trim_end_matches(".zst").to_string(), path.ends_with(".jsonl")))
}

/// For whoever does not know the transcript of the session.
pub(crate) fn home_of(homes: &Homes, session: &str) -> Place {
    let all = homes.codexes();
    // Most people have one, and then nothing is looked for.
    let added = &all[1..];
    if let Some(path) =
        added.iter().chain(&all[..1]).filter(|_| !added.is_empty()).find_map(|home| transcript(home, session))
    {
        return homes.codex_of(&path.to_string_lossy()).unwrap_or_else(|_| Place::of(&homes.codex));
    }
    // One that began at this moment. The locks do not say in which home, because all have the same.
    let has = |home: &&PathBuf| server::has(home, session).is_ok();
    Place::of(added.iter().find(has).unwrap_or(&homes.codex))
}

pub(crate) fn is_open(home: &Path, session: &str) -> bool {
    is_locked(&home.join("thread-writer-locks").join(format!("{session}.lock")))
}

/// The transcript lies in `sessions` below the folder of its account.
pub fn is_open_by(transcript: &Path, session: &str) -> bool {
    let sessions = transcript.ancestors().find(|folder| folder.ends_with("sessions"));
    sessions.and_then(Path::parent).is_some_and(|home| is_open(home, session))
}

pub fn is_elsewhere(homes: &Homes, session: &str) -> bool {
    !has(session) && is_open(&home_of(homes, session).home, session)
}

/// A crash leaves the file behind without its lock, so the file alone proves nothing.
fn is_locked(path: &Path) -> bool {
    File::open(path).is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

fn first_row(path: &Path) -> Option<Value> {
    let mut line = String::new();
    ingest::open(path, 0).ok()?.read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// False without Codex.
pub fn goes_on() -> Result<bool, Blocked> {
    type Last = Option<(Instant, Result<bool, Blocked>)>;
    static LAST: Mutex<Last> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, known)) = *last
        && at.elapsed() < Duration::from_secs(30)
    {
        return known;
    }
    let now = keeps(agents::agent(Agent::Codex, false));
    *last = Some((Instant::now(), now));
    now
}

/// True where the version cannot be read: then its own answer says what is wrong. The version is the remembered one,
/// which starts nothing while the file stays the same, because this is asked at every look for open sessions.
pub(crate) fn queues(version: Option<&str>) -> bool {
    !version.is_some_and(|version| older(version, QUEUES))
}

fn keeps(state: AgentState) -> Result<bool, Blocked> {
    match state {
        AgentState::Found { version, .. } if older(&version, NEEDED) => Err(Blocked::UpdateCodex),
        AgentState::Found { version, .. } => Ok(version == NEEDED || older(NEEDED, &version)),
        _ => Ok(false),
    }
}

pub fn finished(store: &Store, live: &[LiveSession]) -> Res<Vec<LiveSession>> {
    let mut stmt = store.conn.prepare_cached(&format!(
        "SELECT s.session, s.cwd, s.path FROM source s
         WHERE s.session IN (SELECT session FROM follow_up WHERE status = 'waiting' AND computer IS NULL AND {STARTS}) GROUP BY s.session",
    ))?;
    let waiting = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<Vec<(String, String, String)>, _>>()?;
    let open = |id: &String| live.iter().any(|open| open.session == *id) || has(id);
    let waiting: Vec<_> =
        waiting.into_iter().filter(|(id, _, path)| Agent::of_source(path) == Agent::Codex && !open(id)).collect();
    if waiting.is_empty() || goes_on() != Ok(true) {
        return Ok(Vec::new());
    }
    Ok(waiting.into_iter().map(|(id, cwd, _)| session(id, cwd, Some(false))).collect())
}

/// A session that is open elsewhere gets the text through Codex's own queue, and the program that has it open does the
/// writing. Codex sees to it that only one program writes in a session. `may_start` is also about a session that would
/// be finished without our program.
pub fn send(
    store: &Store,
    data: &Path,
    place: &Place,
    session: &LiveSession,
    followup: &Claimed,
    may_start: bool,
) -> Res<()> {
    if !has(&session.session) && is_open(&place.home, &session.session) {
        return elsewhere(place, session, followup);
    }
    if may_start {
        unarchive_first(store, place, &session.session)?;
        line::go_on(store, data, place, session, followup)
    } else {
        Err(REFUSED.into())
    }
}

/// None is the usual account. From now on it works on the session, which stays the same one (ADR 0040). Can take half a
/// minute.
pub fn go_on_with(homes: &Homes, session: &str, transcript: &str, account: Option<&Account>) -> Res<()> {
    let login = account.map_or(&homes.codex, |account| &account.folder);
    let place = Place { login: login.clone(), ..homes.codex_of(transcript)? };
    let ours = crate::line::ours(session);
    if ours.as_ref().is_some_and(|line| line.live().busy == Some(true)) {
        return Err(accounts::WORKS.into());
    }
    if ours.is_none() && is_open(&place.home, session) {
        return Err(Blocked::OpenElsewhere.into());
    }
    line::signed_in(&place.login)?;
    crate::line::end(session);
    [&place.home, &place.login].into_iter().try_for_each(|home| share_locks(homes, home))?;
    place.lend(session)?;
    Ok(accounts::go_on_with(&homes.data, session, account.map(|account| &*account.id), None)?)
}

/// A name or the archive, as Codex's app server takes it (`thread/name/set`, `thread/archive`, `thread/unarchive`). A
/// thread that another program holds is asked in the server that has it, and nowhere else: a second writer would break
/// its lock, and a thread of our own line is held by a program that this cannot reach.
pub(crate) fn set_there(homes: &Homes, session: &str, method: &str, params: Value) -> Res<()> {
    set_in(&home_of(homes, session), session, method, params)
}

fn set_in(place: &Place, session: &str, method: &str, mut params: Value) -> Res<()> {
    params["threadId"] = session.into();
    if has(session) || is_open(&place.home, session) {
        let mut host = server::with(&place.home, session)?.ok_or(Blocked::OpenElsewhere)?;
        return host.call(method, params).map(drop);
    }
    let answer = ask_codex(accounts::codex(&place.home), method, Some(params), QUICK)?;
    match answer["error"]["message"].as_str() {
        Some(why) => Err(format!("Codex refused {method}: {why}").into()),
        None => Ok(()),
    }
}

/// Codex refuses a turn in an archived thread, and here a session comes back from the archive when something happens in
/// it. The reader has followed the file into `archived_sessions`, so its path says where it lies.
fn unarchive_first(store: &Store, place: &Place, session: &str) -> Res<()> {
    let archived = crate::source(store, session)?.is_some_and(|(path, _)| {
        let path = Path::new(&path);
        path.components().any(|part| part.as_os_str() == "archived_sessions") && path.exists()
    });
    if archived { set_in(place, session, "thread/unarchive", Value::Object(Default::default())) } else { Ok(()) }
}

/// The session gets the text only after Codex accepted the `choice`.
fn elsewhere(place: &Place, session: &LiveSession, followup: &Claimed) -> Res<()> {
    let (text, choice) = (&followup.text, &followup.choice);
    if text.is_empty() {
        return Err(Blocked::OpenElsewhere.into()); // It was only to be opened here.
    }
    // That program has the login from before, and the person chose another one with this.
    if place.moved() && followup.login {
        return Err(Blocked::OpenElsewhere.into());
    }
    let home = &place.home;
    let Some(text) = commands::run(place, &session.session, text, choice)? else { return Ok(()) };
    if *choice != Choice::default() {
        change(home, &session.session, choice)?;
    }
    agents::send(accounts::codex(home), session, &text)
}

/// The sandbox, the permission profile that is the same, when Codex asks, and who decides then.
pub(crate) fn settings(mode: &str) -> Result<[&'static str; 4], &'static str> {
    match mode {
        "read-only" => Ok(["read-only", ":read-only", "on-request", "user"]),
        "workspace" => Ok(["workspace-write", ":workspace", "on-request", "user"]),
        "approve-for-me" => Ok(["workspace-write", ":workspace", "on-request", "auto_review"]),
        "full-access" => Ok(["danger-full-access", ":danger-full-access", "never", "user"]),
        _ => Err(modes::REFUSED),
    }
}

/// From the last turn in its transcript.
pub(crate) fn present(transcript: &Path) -> Option<&'static str> {
    mode_of(&crate::modes::last(transcript, "turn_context")?)
}

/// None for rights that the person put together themselves.
pub(crate) fn mode_of(turn: &Value) -> Option<&'static str> {
    let turn = &turn["payload"];
    let own = turn["active_permission_profile"]["id"].as_str().is_some_and(|id| !id.starts_with(':'));
    match (turn["sandbox_policy"]["type"].as_str()?, turn["approvals_reviewer"] == "auto_review") {
        _ if own => None,
        ("read-only", false) => Some("read-only"),
        ("workspace-write", false) => Some("workspace"),
        ("workspace-write", true) => Some("approve-for-me"),
        ("danger-full-access", _) => Some("full-access"),
        _ => None,
    }
}

pub(crate) fn last_turn(transcript: &Path) -> Option<String> {
    Some(crate::modes::last(transcript, "turn_context")?["timestamp"].as_str()?.into())
}

/// Also for a finished one that can go on.
pub fn can_choose(place: &Place, session: &str) -> Res<()> {
    if has(session) {
        return Ok(());
    }
    if is_open(&place.home, session) {
        return server::has(&place.home, session);
    }
    if goes_on()? {
        Ok(())
    } else {
        Err("AgentMind cannot go on with a finished Codex session on this computer.".into())
    }
}

/// `can` is what `goes_on` says. A session can also close between the listing and the sending.
fn able(can: Result<bool, Blocked>, folder: &Path) -> Res<()> {
    if !can.map_err(|why| why.to_string())? {
        return Err("Nothing was sent: AgentMind could not read the version of Codex, and an older one can forget what a session may do.".into());
    }
    if folder.is_dir() { Ok(()) } else { Err(Blocked::FolderGone.into()) }
}

#[cfg(test)]
mod tests;
