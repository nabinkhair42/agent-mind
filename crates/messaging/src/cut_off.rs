//! Turns that ended with their program, because AgentMind quit or something crashed. A small file says that a turn runs, and
//! how often it was begun again without an answer. One that is there without a program goes on with "Continue". The agents of
//! ADR 0022 take no id with a message, so there the person says it. The servers of OpenCode and of VS Code are not ours, and
//! nobody may start them for that, so there the person says it too. OpenCode's goes on with the turn when it starts again.

use crate::claude::look_again;
use crate::delivery::{change, confirm, read_in_time, set_status, source, unread};
use crate::line;
use crate::queue::THEIRS;
use crate::silent::CONTINUE;
use crate::{Agent, Res, SCHEMA, is_id};
use agentmind::store::{Store, began_last};
use agentmind::team::{Mark, NOT_TYPED, signed, writer};
use agentmind::turns;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};

const TRIES: u32 = 3;
const CUT: &str = "This was cut off when AgentMind ended.";
const ENOUGH: &str = "This was cut off three times and got no answer. Open the session to go on.";

/// The person wrote into the turn in a mode without checks, and somebody else had begun it.
const NOT_YOURS: &str = "You did not begin what was cut off here, and this session works without checks now, so only you can let it \
go on. Send this again for that.";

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
        if let Err((e, long)) = read_in_time(store, own, &session, agentmind::live::now()) {
            eprintln!("agentmind: a cut-off turn waits, because its session could not be read: {e}");
            if long {
                over(data, agent, &session);
                says(store, &session, CONTINUE, &unread(&e))?;
            }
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
            None if enough => says(store, &session, CONTINUE, why)?,
            None => change(store, &session, |db| continues(db, &session))?,
        }
    }
    Ok(())
}

/// The words that the conversation does not have, or else our own, stand there as failed.
pub fn fails(store: &Store, session: &str, row: Option<i64>, why: &str) -> Res<()> {
    let Some(row) = row else { return says(store, session, CONTINUE, why) };
    set_status(store, session, row, &format!("failed: {why}"))?;
    change(store, session, |db| turns::fails(db, session, why))
}

/// They stand there as failed, so that the person sees it and can send them again.
pub fn says(store: &Store, session: &str, words: &str, why: &str) -> Res<()> {
    store.conn.execute_batch(SCHEMA)?;
    change(store, session, |db| {
        let sql = "INSERT INTO follow_up(session, text, at, status) VALUES (?1, ?2, unixepoch(), 'failed: ' || ?3)";
        db.execute(sql, [session, words, why])?;
        turns::fails(db, session, why)
    })
}

/// "Continue", with the rights of whoever began the last turn: nobody said yes to more. Where nobody can tell who that was,
/// it counts as the words of another session.
pub fn continues(db: &Connection, session: &str) -> rusqlite::Result<()> {
    let (body, at) = began_last(db, session)?.unwrap_or_default();
    let by = writer(&body).0;
    // The reader leaves out a command of the person, so only its row says that it came later.
    let later = format!(
        "SELECT EXISTS (SELECT 1 FROM follow_up WHERE session = ?1 AND computer IS NULL AND status = 'sent' AND now IS NULL
           AND claimed_at > ?2 AND told IS NULL AND NOT {THEIRS})"
    );
    let typed = at > 0 && by.is_none() && !body.starts_with(NOT_TYPED);
    if typed || db.query_row(&later, params![session, at], |r| r.get(0))? {
        let sql = "INSERT INTO follow_up(session, text, at) VALUES (?1, ?2, unixepoch())";
        return db.execute(sql, [session, CONTINUE]).map(drop);
    }
    // Without the number of an exchange: this is no message in it.
    let name = by.map(|name| Mark::of(name).map_or(name, |(mark, _)| &name[..name.len() - mark.len() - 2]));
    let text = name.and_then(|name| signed("Follow-up", name, CONTINUE));
    let text = text.or_else(|| signed("Follow-up", "AgentMind", CONTINUE));
    // An answer and a notice have rights by their mark, see `lead::role`.
    let sql = format!(
        "INSERT INTO follow_up(session, text, at, told, sender, led, named, mark)
         SELECT ?1, ?2, unixepoch(), iif(sender IS NULL, coalesce(told, ''), told), sender, led, named,
           CASE WHEN mark LIKE '%continues' THEN mark WHEN mark LIKE 'answers %' OR mark LIKE 'end of %' THEN mark || ', continues' ELSE 'continues' END
         FROM (SELECT 1) LEFT JOIN (SELECT told, sender, led, named, mark FROM follow_up
           WHERE session = ?1 AND computer IS NULL AND status = 'sent' AND (told IS NOT NULL OR {THEIRS}) AND coalesce(claimed_at, at) <= ?3
           ORDER BY coalesce(claimed_at, at) DESC, id DESC LIMIT 1)"
    );
    db.execute(&sql, params![session, text, at]).map(drop)
}

/// For a "Continue" with the rights of another session, which one without checks does not take. Nobody would see it, so it
/// becomes one of the person that failed. False for any other row.
pub fn asks_person(db: &Connection, session: &str, id: i64) -> rusqlite::Result<bool> {
    let sql = "UPDATE follow_up SET text = ?2, status = 'failed: ' || ?3, told = NULL, sender = NULL, led = NULL, named = NULL, mark = NULL, key = NULL
               WHERE id = ?1 AND status = 'sending' AND mark LIKE '%continues'";
    let asks = db.execute(sql, params![id, CONTINUE, NOT_YOURS])? > 0;
    if asks {
        turns::fails(db, session, NOT_YOURS)?;
    }
    Ok(asks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delivery::{UNREAD, caught_up_at, claim, read};

    #[test]
    fn a_turn_goes_on_with_the_rights_of_whoever_began_it() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        store.conn.execute_batch(SCHEMA).unwrap();
        store
            .conn
            .execute("INSERT INTO node(id, kind, label, body, at) VALUES ('session:o', 'session', 'o', '', '')", [])
            .unwrap();
        let says = |session: &str, text: &str, at: i64| {
            let sql = "INSERT INTO node(id, kind, label, body, at) VALUES ('message:' || ?1 || ?3, 'message', 'user', ?2, strftime('%Y-%m-%dT%H:%M:%fZ', ?3, 'unixepoch'))";
            store.conn.execute(sql, params![session, text, at]).unwrap();
            let sql = "INSERT INTO edge(src, rel, dst, at) SELECT id, 'said_in', 'session:' || ?1, at FROM node WHERE id = 'message:' || ?1 || ?2";
            store.conn.execute(sql, params![session, at]).unwrap();
        };
        // `more` is the SQL of `told, sender, mark, now`.
        let row = |session: &str, at: i64, more: &str| {
            let sql = format!(
                "INSERT INTO follow_up(session, text, status, at, claimed_at, told, sender, mark, now) VALUES (?1, '', 'sent', ?2, ?2, {more})"
            );
            store.conn.execute(&sql, params![session, at]).unwrap();
        };
        let ended = |session: &str, at: i64| {
            let sql = "INSERT INTO turn_time(owner, ended, exact) VALUES ('session:' || ?1, strftime('%Y-%m-%dT%H:%M:%fZ', ?2, 'unixepoch'), 1)";
            store.conn.execute(sql, params![session, at]).unwrap();
        };
        // Whether it is the person's, who wrote it, and whether it goes into a session without checks.
        let goes_on = |session: &str| {
            continues(&store.conn, session).unwrap();
            let next = claim(&store, session).unwrap().unwrap();
            set_status(&store, session, next.id, "sent").unwrap();
            assert_eq!(next.text == CONTINUE, next.by_person(), "{}", next.text);
            (next.by_person(), next.sender.clone().unwrap_or(next.by.clone()), next.may_go_free())
        };
        let (mine, agent) = ((true, String::new(), true), (false, "session:o".to_string(), false));
        let theirs = signed("Follow-up", "Other (session:o), tell:1", "Do it").unwrap();
        let tell = "'session:o', NULL, 'tell:1', NULL";

        says("typed", "Do it", 100);
        assert_eq!(goes_on("typed"), mine);
        says("told", "Do it", 100);
        row("told", 200, tell);
        says("told", &theirs, 201);
        assert_eq!((goes_on("told"), goes_on("told")), (agent.clone(), agent.clone()), "also the next time");
        assert!(store.work_given("told").unwrap().iter().all(|work| work.state != "Taken"), "it is no new work");
        let friend = signed("Follow-up", "Sam", "Do it").unwrap();
        row("friend", 200, "NULL, 'sam', NULL, NULL");
        says("friend", &friend, 201);
        assert_eq!(goes_on("friend"), (false, "sam".into(), false));
        let end = signed("Follow-up", "AgentMind, end of tell:7 (2)", "It is over").unwrap();
        row("heard", 200, "'tell:7', NULL, 'end of tell:7 (2)', NULL");
        says("heard", &end, 201);
        assert_eq!(goes_on("heard"), (false, "tell:7".into(), true), "it asked for that, also without checks");
        continues(&store.conn, "heard").unwrap();
        let starts =
            format!("SELECT {} FROM follow_up WHERE session = 'heard' AND status = 'waiting'", crate::queue::STARTS);
        assert!(store.conn.query_row(&starts, [], |r| r.get::<_, bool>(0)).unwrap(), "and it starts again for it");

        // Where the session works without checks by now, only the person can say that it goes on.
        row("free", 200, tell);
        says("free", &theirs, 201);
        continues(&store.conn, "free").unwrap();
        let next = claim(&store, "free").unwrap().unwrap();
        set_status(&store, "free", next.id, &format!("failed: {}", crate::KEPT)).unwrap();
        let shown = crate::queued(&store, "free").unwrap().pop().unwrap();
        assert!(shown.text == CONTINUE && !shown.theirs, "it stands on the page: {}", shown.text);
        assert_eq!(shown.status, format!("failed: {NOT_YOURS}"));
        crate::send_again(&store, "free", shown.id).unwrap();
        assert!(claim(&store, "free").unwrap().unwrap().by_person());

        // Words in a running turn begin none, whoever wrote them.
        says("mine", "Do it", 100);
        row("mine", 200, "'session:o', NULL, 'tell:1', 1");
        says("mine", &theirs, 201);
        assert_eq!(goes_on("mine"), mine);
        row("joined", 100, tell);
        says("joined", &theirs, 101);
        row("joined", 200, "NULL, NULL, NULL, 1");
        says("joined", "And the docs", 201);
        assert_eq!(goes_on("joined"), agent);
        says("late", "Do it", 100);
        ended("late", 199);
        row("late", 198, "'session:o', NULL, 'tell:1', 1");
        says("late", &theirs, 201);
        assert_eq!(goes_on("late"), agent, "the turn was over when they came");

        row("command", 200, tell);
        says("command", &theirs, 201);
        row("command", 300, "NULL, NULL, NULL, NULL");
        assert_eq!(goes_on("command"), mine, "the reader leaves their command out");
        says("task", &theirs, 100);
        let nobody = (false, String::new(), false);
        assert_eq!((goes_on("task"), goes_on("unknown")), (nobody.clone(), nobody));
    }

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

        // After a few minutes a follow-up says why it did not go.
        crate::enqueue(&store, session, "Do it").unwrap();
        let status = || crate::queued(&store, session).unwrap()[0].status.clone();
        let now = agentmind::live::now();
        for (at, waits) in [(0, true), (200, true), (400, false)] {
            assert!(!caught_up_at(&store, &mut None, session, now + at).unwrap());
            assert_eq!(status() == "waiting", waits, "{}", status());
        }
        assert!(status().starts_with("failed: AgentMind cannot read the record of this session"), "{}", status());
        // So does the turn that was cut off.
        agentmind::store::held(&UNREAD).insert(session.into(), (now - 400, now));
        go_on(&store, &mut None, &dir, Agent::Codex, |_| false, |_| Ok(None)).unwrap();
        let said = crate::queued(&store, session).unwrap().pop().unwrap();
        assert!(said.text == CONTINUE && said.status.starts_with("failed: AgentMind cannot read"), "{}", said.status);
        assert!(!unfinished(&dir, Agent::Codex, session));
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
