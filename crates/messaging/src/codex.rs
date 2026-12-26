//! Codex's sessions: which are open, which can go on, and the way in for a follow-up to each.

mod commands;
mod server;

pub use commands::commands;
use server::switch;
pub use server::{ELSEWHERE, join, listen, note_joins, permit};

use crate::agents::{self, codex_exec, older};
use crate::{Agent, AgentState, Blocked, LiveSession, REFUSED, Res};
use agentmind::{ingest, models::Choice, modes, store::Store, turns};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::io::BufRead;
use std::path::Path;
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

pub fn began(session: &str, program: u32) {
    ours().insert(session.into(), program);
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

pub fn ended(session: &str) {
    ours().remove(session);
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
    agents::send(session, text)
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
    match codex_exec(Some(("resume", &session.session)), folder, text, choice) {
        Err(e) if e.to_string().contains("already has an active writer") => queue(home, session, text, choice),
        done => done.map(drop),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FollowUps;

    #[cfg(unix)]
    #[test]
    fn a_task_of_ours_is_stopped_by_the_name_of_its_turn() {
        let mut child = agents::launch("sleep", &|command| {
            command.arg("60");
            Ok(())
        })
        .unwrap();
        began("ours", child.id());
        let turn = our_turn("ours").unwrap();
        let ends = std::thread::spawn(move || {
            let _ = child.wait();
            ended("ours");
        });
        assert!(!stop(Path::new("/none"), "ours", "run-1").unwrap(), "another turn");
        assert!(stop(Path::new("/none"), "ours", &turn).unwrap());
        ends.join().unwrap();
        assert!(our_turn("ours").is_none() && !stop(Path::new("/none"), "ours", &turn).unwrap());
    }

    #[test]
    fn open_sessions_are_the_locked_ones() {
        let home = std::env::temp_dir().join(format!("agentmind-codex-{}", std::process::id()));
        let (locks, day) = (home.join("thread-writer-locks"), home.join("sessions/2026/01/02"));
        std::fs::create_dir_all(&locks).unwrap();
        std::fs::create_dir_all(&day).unwrap();
        let id = |n: u8| format!("00000000-0000-7000-8000-00000000000{n}");
        let mut held = Vec::new();
        for (n, source) in [(1, "cli"), (2, "vscode"), (3, "cli")] {
            let row = format!(r#"{{"type":"session_meta","payload":{{"cwd":"/w{n}","source":"{source}"}}}}"#);
            let file = day.join(format!("rollout-2026-01-02T03-04-05-{}.jsonl", id(n)));
            if n == 1 {
                // Codex keeps an old transcript compressed until something is added to it.
                let packed = ruzstd::encoding::compress_to_vec(
                    (row + "\n").as_bytes(),
                    ruzstd::encoding::CompressionLevel::Fastest,
                );
                std::fs::write(file.with_extension("jsonl.zst"), packed).unwrap();
            } else {
                std::fs::write(file, row + "\n").unwrap();
            }
            let lock = File::create(locks.join(format!("{}.lock", id(n)))).unwrap();
            if n != 3 {
                lock.lock().unwrap();
                held.push(lock);
            }
        }
        let mut got: Vec<_> = sessions(&home).into_iter().map(|s| (s.session, s.cwd, s.can_send)).collect();
        got.sort();
        drop(held);
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(got, [(id(1), "/w1".into(), true), (id(2), "/w2".into(), true)]);
    }

    #[test]
    fn a_codex_that_would_forget_the_rights_goes_on_with_nothing() {
        // The folder does not exist, so nothing can start here.
        let session = session("a".into(), "/no/such/folder".into(), None);
        let error = |can| go_on(Path::new("/none"), can, &session, "hi", &Choice::default()).unwrap_err().to_string();
        assert_eq!(error(Err(Blocked::UpdateCodex)), Blocked::UpdateCodex.to_string());
        assert!(error(Ok(false)).contains("version"));
        assert!(error(Ok(true)).contains("folder"));
    }

    #[test]
    fn only_a_codex_known_to_be_new_enough_keeps_the_rights() {
        let keeps = |version: &str| keeps(AgentState::Found { version: version.into(), follow_ups: FollowUps::Ready });
        assert_eq!(["", "dev", "0.17x"].map(keeps), [Ok(false); 3]);
        assert_eq!(["0.174.0", "0.180.0-alpha.5.1", "1.0.0"].map(keeps), [Ok(true); 3]);
        assert_eq!(keeps("0.173.9"), Err(Blocked::UpdateCodex));
    }

    #[test]
    fn a_session_works_while_its_transcript_or_our_own_program_says_so() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let busy = |id: &str| {
            let mut live = [
                session(id.into(), String::new(), None),
                LiveSession { agent: Agent::Copilot, ..session("works".into(), String::new(), None) },
            ];
            note_busy(&store, &mut live).unwrap();
            assert_eq!(live[1].busy, None, "another agent speaks for itself");
            live[0].busy
        };
        store.conn.execute_batch(
            "INSERT INTO turn(session, started, ended) VALUES
               ('works', strftime('%Y-%m-%dT%H:%M:%fZ'), ''), ('free', '2026-01-02T03:04:05.000Z', '2026-01-02T03:05:05.000Z')",
        ).unwrap();
        assert_eq!(["works", "free", "never read"].map(busy), [Some(true), Some(false), None]);
        began("free", 0);
        assert_eq!(busy("free"), Some(true), "its last row is there, but the program has not ended");
        ended("free");
        assert_eq!(busy("free"), Some(false));
    }
}
