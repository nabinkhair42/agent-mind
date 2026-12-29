use super::*;
use crate::FollowUps;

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
    let open = open_in(std::slice::from_ref(&home)).remove(&home).unwrap_or_default();
    let mut got: Vec<_> = open.into_iter().map(|s| (s.session, s.cwd, s.can_send)).collect();
    got.sort();
    drop(held);
    std::fs::remove_dir_all(&home).unwrap();
    assert_eq!(got, [(id(1), "/w1".into(), true), (id(2), "/w2".into(), true)]);
}

#[test]
fn a_codex_that_would_forget_the_rights_goes_on_with_nothing() {
    let error = |can| able(can, Path::new("/no/such/folder")).unwrap_err().to_string();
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
