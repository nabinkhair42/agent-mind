//! Turns that ended with their program, because AgentMind quit or something crashed. A small file says that a turn runs, and
//! how often it was begun again without an answer. One that is there without a program goes on with "Continue". The agents of
//! ADR 0022 take no id with a message, so there the person says it. The servers of OpenCode and of VS Code are not ours, and
//! nobody may start them for that, so there the person says it too. OpenCode's goes on with the turn when it starts again.

use crate::claude::look_again;
use crate::delivery::{change, confirm, read, set_status, source};
use crate::line;
use crate::silent::CONTINUE;
use crate::{Agent, Res, SCHEMA, is_id};
use agentmind::store::Store;
use agentmind::turns::{self, Why};
use rusqlite::OptionalExtension;
use std::path::{Path, PathBuf};

const TRIES: u32 = 3;
const CUT: &str = "This was cut off when AgentMind ended.";
const ENOUGH: &str = "This was cut off three times and got no answer. Open the session to go on.";

/// For an agent whose server is not ours.
fn ended(agent: Agent) -> &'static str {
    match agent {
        Agent::OpenCode => "OpenCode's background server ended in the middle of this.",
        _ => "VS Code ended in the middle of this.",
    }
}

fn folder(data: &Path, agent: Agent) -> PathBuf {
    data.join(format!("{}-line", agent.name()))
}

/// `answered` says that the agent answered in it, so the tries before it count no more.
pub fn runs(data: &Path, agent: Agent, session: &str, answered: bool) {
    let file = folder(data, agent).join(session);
    if answered || !file.exists() {
        let _ = std::fs::create_dir_all(folder(data, agent)).and_then(|()| std::fs::write(file, "0"));
    }
}

/// Whether a turn ran there of which nobody has seen the end.
pub fn unfinished(data: &Path, agent: Agent, session: &str) -> bool {
    folder(data, agent).join(session).exists()
}

pub fn over(data: &Path, agent: Agent, session: &str) {
    let _ = std::fs::remove_file(folder(data, agent).join(session));
}

/// Like `runs`, for a server that is not ours. When it works again after a turn was cut off, nobody has to hear of that any
/// more.
pub fn works(store: &Store, data: &Path, agent: Agent, session: &str) {
    if !is_id(session) || unfinished(data, agent, session) {
        return;
    }
    runs(data, agent, session, false);
    let sql = "DELETE FROM follow_up WHERE session = ?1 AND text = ?2 AND status = 'failed: ' || ?3";
    let told = store.conn.execute_batch(SCHEMA).map_err(Into::into);
    let told = told.and_then(|()| change(store, session, |db| db.execute(sql, [session, CONTINUE, ended(agent)])));
    if let Err(e) = told {
        eprintln!("agentmind: the word about a cut-off turn stays: {e}");
    }
}

/// Also in a program of the person. Only Codex writes that down, and what runs on a server that is not ours the end of each
/// turn, or its error.
fn done(store: &Store, on_server: bool, session: &str) -> Res<bool> {
    let sql = if on_server {
        "SELECT coalesce(max(coalesce((SELECT max(ended) FROM turn_time WHERE owner = 'session:' || ?1), ''),
                coalesce((SELECT paused FROM turn WHERE session = ?1), ''))
            >= (SELECT max(at) FROM edge WHERE dst = 'session:' || ?1 AND rel = 'said_in'), 0)"
    } else {
        "SELECT EXISTS (SELECT 1 FROM turn WHERE session = ?1 AND started <> '' AND ended >= started AND paused IS NULL)"
    };
    Ok(store.conn.query_row(sql, [session], |r| r.get(0))?)
}

/// Words that the agent has not written down go again: should Claude Code have them after all, it knows them by their
/// id. Else what waits for the session anyway goes in place of our word. `elsewhere` says that the person has a session
/// open in a program of their own, so it is theirs to go on. `server` says whether the server of a session runs, and None
/// where it has none that is not ours. While that runs, it runs the turns too.
pub fn go_on(
    store: &Store,
    own: &mut Option<Store>,
    data: &Path,
    agent: Agent,
    elsewhere: impl Fn(&str) -> bool,
    server: impl Fn(&str) -> Res<Option<bool>>,
) -> Res<()> {
    let files = std::fs::read_dir(folder(data, agent)).into_iter().flatten().flatten();
    for session in files.filter_map(|file| file.file_name().into_string().ok()).filter(|name| is_id(name)) {
        // The reader has not found a new session yet.
        if line::ours(&session).is_some_and(|line| line.live().busy == Some(true)) || source(store, &session)?.is_none()
        {
            continue;
        }
        // A turn that ended since the folder was listed took its file with it.
        if !unfinished(data, agent, &session) {
            continue;
        }
        let server = server(&session)?;
        if server == Some(true) {
            continue;
        }
        if elsewhere(&session) {
            over(data, agent, &session);
            continue;
        }
        let sql = "SELECT EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND computer IS NULL AND status IN ('waiting', 'sending'))";
        // What waits for a server stays until the person says so. OpenCode would first go on with the old turn.
        if server.is_none() && store.conn.query_row(sql, [&session], |r| r.get(0))? {
            continue;
        }
        // Nobody took its last notes when AgentMind ended, so its transcript says how far it came.
        if let Err(e) = read(store, own, &session) {
            eprintln!("agentmind: a cut-off turn waits, because its session could not be read: {e}");
            continue;
        }
        confirm(store)?;
        if done(store, server.is_some(), &session)? || !store.stands(&format!("session:{session}"))? {
            over(data, agent, &session);
            continue;
        }
        // Codex wrote down that the turn broke off, as after a stop. The person did not stop it.
        turns::speaks(&store.conn, &session)?;
        let sql = "SELECT id FROM follow_up WHERE session = ?1 AND computer IS NULL AND status = 'given' ORDER BY id DESC LIMIT 1";
        let given: Option<i64> = store.conn.query_row(sql, [&session], |r| r.get(0)).optional()?;
        let file = folder(data, agent).join(&session);
        let tries: u32 = std::fs::read_to_string(&file).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0);
        let (enough, why) = match agent {
            _ if server.is_some() => (true, ended(agent)),
            Agent::Claude | Agent::Codex => (tries >= TRIES, ENOUGH),
            _ => (true, CUT),
        };
        if enough {
            over(data, agent, &session);
        } else {
            std::fs::write(file, (tries + 1).to_string())?;
        }
        match given {
            Some(row) if enough => set_status(store, &session, row, &format!("failed: {why}"))?,
            Some(row) => {
                look_again(&session);
                set_status(store, &session, row, "waiting")?;
            }
            None => says(store, &session, CONTINUE, enough.then_some(why))?,
        }
    }
    Ok(())
}

/// The words that the conversation does not have, or else our own, stand there as failed.
pub fn fails(store: &Store, session: &str, row: Option<i64>, why: &str) -> Res<()> {
    let Some(row) = row else { return says(store, session, CONTINUE, Some(why)) };
    set_status(store, session, row, &format!("failed: {why}"))?;
    change(store, session, |db| turns::stops(db, session, Why::Error))
}

/// With `why` they stand there as failed, so that the person sees it and can send them again.
pub fn says(store: &Store, session: &str, words: &str, why: Option<&str>) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    let status = why.map_or("waiting".into(), |why| format!("failed: {why}"));
    change(store, session, |db| {
        let sql = "INSERT INTO follow_up(session, text, at, status) VALUES (?1, ?2, unixepoch(), ?3)";
        db.execute(sql, [session, words, &status])?;
        if why.is_some() { turns::stops(db, session, Why::Error) } else { Ok(()) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_that_cannot_be_read_holds_up_no_other() {
        let dir = std::env::temp_dir().join(format!("agentmind-cut-off-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("graph.db")).unwrap();
        let session = "00000000-0000-4000-8000-000000000002";
        let transcript = dir.join(format!("rollout-2026-01-02T03-04-05-{session}.jsonl.zst"));
        std::fs::write(&transcript, "not packed").unwrap();
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)";
        store.conn.execute(sql, [transcript.to_str().unwrap(), session]).unwrap();
        store.conn.execute_batch(SCHEMA).unwrap();
        runs(&dir, Agent::Codex, session, false);
        assert!(read(&store, &mut None, session).is_err());
        go_on(&store, &mut None, &dir, Agent::Codex, |_| false, |_| Ok(None)).unwrap();
        assert!(folder(&dir, Agent::Codex).join(session).exists(), "it is asked again");
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_turn_of_vs_code_is_told_as_cut_off_only_when_nothing_ended_it() {
        let dir = std::env::temp_dir().join(format!("agentmind-cut-off-code-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(&dir.join("graph.db")).unwrap();
        let asks = r#"{"type":"user.message","timestamp":"2026-12-24T10:00:00.000Z","data":{"content":"Go"}}"#;
        let ends = [
            ("cut", ""),
            (
                "answered",
                r#"{"type":"assistant.message","timestamp":"2026-12-24T10:00:01.000Z","data":{"content":"Done"}}"#,
            ),
            (
                "failed",
                r#"{"type":"session.error","timestamp":"2026-12-24T10:00:01.000Z","data":{"errorType":"query","message":"Made up"}}"#,
            ),
        ];
        for (session, end) in ends {
            let folder = dir.join("session-state").join(session);
            std::fs::create_dir_all(&folder).unwrap();
            let transcript = folder.join("events.jsonl");
            std::fs::write(&transcript, format!("{asks}\n{end}\n")).unwrap();
            agentmind::ingest::Ingester::new().file(&mut store, Agent::Copilot, &transcript).unwrap();
            runs(&dir, Agent::Copilot, session, false);
        }
        store.conn.execute_batch(SCHEMA).unwrap();
        let marks = || std::fs::read_dir(folder(&dir, Agent::Copilot)).unwrap().count();
        let round = |runs| go_on(&store, &mut None, &dir, Agent::Copilot, |_| false, |_| Ok(Some(runs))).unwrap();
        round(true);
        assert_eq!(marks(), 3, "the editor runs, so it knows better");
        round(false);
        let told = "SELECT group_concat(session || ': ' || status) FROM follow_up";
        let told: String = store.conn.query_row(told, [], |r| r.get(0)).unwrap();
        assert_eq!((told.as_str(), marks()), ("cut: failed: VS Code ended in the middle of this.", 0));
        works(&store, &dir, Agent::Copilot, "cut");
        let left: i64 = store.conn.query_row("SELECT count(*) FROM follow_up", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0, "it works again");
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
