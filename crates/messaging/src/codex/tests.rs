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
        ended("ours", child.wait().unwrap().code());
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
            let packed =
                ruzstd::encoding::compress_to_vec((row + "\n").as_bytes(), ruzstd::encoding::CompressionLevel::Fastest);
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
    ended("free", Some(0));
    assert_eq!(busy("free"), Some(false));
}
