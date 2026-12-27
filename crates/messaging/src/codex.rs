//! Codex's sessions: which are open, which can go on, and the way in for a follow-up to each.

mod commands;
mod server;
mod told;

pub use commands::commands;
use server::switch;
pub use server::{ELSEWHERE, join, listen, note_joins, permit};

use crate::accounts;
use crate::agents::{self, codex_exec, older};
use crate::{Agent, AgentState, Blocked, Homes, LiveSession, REFUSED, Res, What, note_of};
use agentmind::store::{Store, held};
use agentmind::{ingest, models::Choice, modes, turns};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The first Codex that goes on with the sandbox and the approval rule that a session was saved with.
const NEEDED: &str = "0.174.0";

/// Codex holds a lock on `thread-writer-locks/<session>.lock` for as long as a session is open.
// shortcut: that folder is not documented, use a session list command when Codex has one.
pub fn sessions(home: &Path) -> Vec<LiveSession> {
    let open: Vec<String> = std::fs::read_dir(home.join("thread-writer-locks"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| is_locked(&entry.path()))
        .filter_map(|entry| Some(entry.file_name().to_str()?.strip_suffix(".lock")?.to_string()))
        .filter(|id| id.len() == 36) // Not `.coordination.lock`.
        .collect();
    if open.is_empty() {
        return Vec::new(); // Skips listing every transcript.
    }
    let rollouts = ingest::transcripts(&[(Agent::Codex, home)]);
    open.into_iter()
        .map(|id| {
            let rollout = rollouts.iter().find(|(_, path)| path.to_string_lossy().contains(&format!("{id}.jsonl")));
            let meta = rollout.and_then(|(_, path)| first_row(path)).unwrap_or_default();
            session(id, meta["payload"]["cwd"].as_str().unwrap_or_default().into(), None)
        })
        .collect()
}

fn session(id: String, cwd: String, busy: Option<bool>) -> LiveSession {
    LiveSession {
        agent: Agent::Codex,
        session: id,
        cwd,
        busy,
        started_at: None,
        needs_you: None,
        can_send: true,
        blocked: None,
        joins: false,
    }
}

/// The folder of the account that has a session, for whoever does not know its transcript.
pub(crate) fn home_of(homes: &Homes, session: &str) -> PathBuf {
    let has = |home: &PathBuf| {
        let named = |(_, path): &(Agent, PathBuf)| path.to_string_lossy().contains(session);
        is_open(home, session) || ingest::transcripts(&[(Agent::Codex, home)]).iter().any(named)
    };
    // Most people have one, and then nothing is looked for.
    homes.codexes().into_iter().skip(1).find(has).unwrap_or_else(|| homes.codex.clone())
}

pub(crate) fn is_open(home: &Path, session: &str) -> bool {
    is_locked(&home.join("thread-writer-locks").join(format!("{session}.lock")))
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

/// Says which open sessions work, from the turns in their transcripts. Codex itself does not say it.
pub fn note_busy(store: &Store, live: &mut [LiveSession]) -> Res<()> {
    for (session, what, why) in std::mem::take(&mut *held(&NEWS)) {
        note_of(&store.conn, Some(Agent::Codex), &session, what, &why);
    }
    for session in live.iter_mut().filter(|session| session.agent == Agent::Codex) {
        session.busy = if ours().contains_key(&session.session) {
            Some(true)
        } else {
            turns::busy(&store.conn, &session.session)?
        };
    }
    Ok(())
}

/// The sessions that a `codex exec` of ours runs. It takes nothing from Codex's queue: a message that waits there when it
/// ends is started and cut off. So such a session is busy until the program has ended, also after its last row.
/// With each of them the id of that program.
static OURS: Mutex<BTreeMap<String, u32>> = Mutex::new(BTreeMap::new());

fn ours() -> MutexGuard<'static, BTreeMap<String, u32>> {
    OURS.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the log does not have yet: the threads that wait for these programs have no graph.
static NEWS: Mutex<Vec<(String, What, String)>> = Mutex::new(Vec::new());

pub fn began(session: &str, program: u32) {
    ours().insert(session.into(), program);
    held(&NEWS).push((session.into(), What::ProgramStarted, String::new()));
}

/// The name of the turn that a program of ours runs in this session, for `stop`. Codex itself tells it to nobody.
pub fn our_turn(session: &str) -> Option<String> {
    ours().get(session).map(|program| format!("run-{program}"))
}

/// Ends the turn with this name. False when it was over before.
pub fn stop(home: &Path, session: &str, turn: &str) -> Res<bool> {
    let Some(program) = turn.strip_prefix("run-") else { return server::stop(home, session, turn) };
    let runs = || our_turn(session).as_deref() == Some(turn);
    if !runs() {
        return Ok(false);
    }
    // First as Ctrl+C does it, so that Codex notes in the session how the turn ended.
    for how in ["-INT", "-KILL"] {
        agents::end_all(program.parse()?, how);
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            if !runs() {
                return Ok(true);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Err("Codex did not stop. Look at the session.".into())
}

/// Whether the turn with this name still runs. `stop` waits itself for one of a program of ours.
pub fn runs(home: &Path, session: &str, turn: &str) -> Res<bool> {
    if turn.starts_with("run-") {
        Ok(our_turn(session).as_deref() == Some(turn))
    } else {
        server::runs(home, session, turn)
    }
}

/// `code` is how the program ended, when it said so.
pub fn ended(session: &str, code: Option<i32>) {
    ours().remove(session);
    let code = code.map_or(String::new(), |code| format!("code {code}"));
    held(&NEWS).push((session.into(), What::ProgramEnded, code));
}

/// Whether a finished session goes on with a follow-up here, or why Codex cannot do that. False without Codex.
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

/// Whether this Codex keeps what a session may do.
fn keeps(state: AgentState) -> Result<bool, Blocked> {
    match state {
        AgentState::Found { version, .. } if older(&version, NEEDED) => Err(Blocked::UpdateCodex),
        // Not one whose version cannot be read.
        AgentState::Found { version, .. } => Ok(version == NEEDED || older(NEEDED, &version)),
        _ => Ok(false),
    }
}

/// The finished sessions that have a follow-up waiting and can go on. `live` are the open ones.
pub fn finished(store: &Store, live: &[LiveSession]) -> Res<Vec<LiveSession>> {
    let mut stmt = store.conn.prepare_cached(
        "SELECT s.session, s.cwd, s.path FROM source s
         WHERE s.session IN (SELECT session FROM follow_up WHERE status = 'waiting' AND computer IS NULL) GROUP BY s.session",
    )?;
    let waiting = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<Vec<(String, String, String)>, _>>()?;
    let open = |id: &String| live.iter().any(|open| open.session == *id) || ours().contains_key(id);
    let waiting: Vec<_> =
        waiting.into_iter().filter(|(id, _, path)| Agent::of_source(path) == Agent::Codex && !open(id)).collect();
    if waiting.is_empty() || goes_on() != Ok(true) {
        return Ok(Vec::new());
    }
    Ok(waiting.into_iter().map(|(id, cwd, _)| session(id, cwd, Some(false))).collect())
}

/// An open session gets the text through Codex's own queue, and the program that has it open does the writing. A finished
/// one goes on in the background as the same session, with the rights it had. Codex sees to it that only one program
/// writes in a session: when somebody opens it at this moment, it says so and sends nothing.
/// `may_start` says whether this follow-up may start a finished session.
/// With a `choice` an open session changes its model or its mode first, and gets the text only after Codex accepted that.
pub fn send(home: &Path, session: &LiveSession, text: &str, may_start: bool, choice: &Choice) -> Res<()> {
    let Some(text) = commands::run(home, &session.session, text, choice)? else { return Ok(()) };
    if !is_open(home, &session.session) {
        if !may_start {
            return Err(REFUSED.into());
        }
        return go_on(home, goes_on(), session, &text, choice);
    }
    queue(home, session, &text, choice)
}

/// What a mode is made of: the sandbox, the permission profile that is the same, when Codex asks, and who decides then.
pub(crate) fn settings(mode: &str) -> Result<[&'static str; 4], &'static str> {
    match mode {
        "read-only" => Ok(["read-only", ":read-only", "on-request", "user"]),
        "workspace" => Ok(["workspace-write", ":workspace", "on-request", "user"]),
        "approve-for-me" => Ok(["workspace-write", ":workspace", "on-request", "auto_review"]),
        "full-access" => Ok(["danger-full-access", ":danger-full-access", "never", "user"]),
        _ => Err(modes::REFUSED),
    }
}

/// The mode of a session, from the last turn in its transcript. None for rights that the person put together themselves.
pub(crate) fn present(transcript: &Path) -> Option<&'static str> {
    let turn = crate::modes::last(transcript, "turn_context")?;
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

/// When the last turn in a transcript began.
pub(crate) fn last_turn(transcript: &Path) -> Option<String> {
    Some(crate::modes::last(transcript, "turn_context")?["timestamp"].as_str()?.into())
}

fn queue(home: &Path, session: &LiveSession, text: &str, choice: &Choice) -> Res<()> {
    if *choice != Choice::default() {
        switch(home, &session.session, choice)?;
    }
    agents::send(accounts::codex(home), session, text)
}

/// Whether a follow-up can choose a model or a mode for a session: a finished one that can go on, or one in Codex's shared server.
pub fn can_choose(home: &Path, session: &str) -> Res<()> {
    if is_open(home, session) {
        return server::has(home, session);
    }
    if goes_on()? {
        Ok(())
    } else {
        Err("AgentMind cannot go on with a finished Codex session on this computer.".into())
    }
}

/// `can` is what `goes_on` says. A session can also close between the listing and the sending.
fn go_on(home: &Path, can: Result<bool, Blocked>, session: &LiveSession, text: &str, choice: &Choice) -> Res<()> {
    if !can.map_err(|why| why.to_string())? {
        return Err("Nothing was sent: AgentMind could not read the version of Codex, and an older one can forget what a session may do.".into());
    }
    let folder = Path::new(&session.cwd);
    if !folder.is_dir() {
        return Err(Blocked::FolderGone.into());
    }
    match codex_exec(accounts::codex(home), Some(("resume", &session.session)), folder, text, choice) {
        Err(e) if e.to_string().contains("already has an active writer") => queue(home, session, text, choice),
        done => done.map(drop),
    }
}

#[cfg(test)]
mod tests;
