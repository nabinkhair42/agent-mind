use super::*;
use crate::store::Store;
use std::path::Path;

fn store(rows: &[(&str, &str, i64, &str, i64)]) -> Store {
    let store = Store::open(Path::new(":memory:")).unwrap();
    for (n, (session, agent, at, model, tokens)) in rows.iter().enumerate() {
        store.conn.execute("INSERT INTO usage(key, session, agent, at, model, fresh, cached, written, output, reasoning) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, 0, 0, 0)", params![n as i64, session, agent, at, model, tokens]).unwrap();
    }
    store
}

#[test]
fn a_page_can_show_one_agent_or_one_computer_and_empty_days_are_zeros() {
    let now = 1_767_335_700;
    let rows = [
        ("session:a", "claude", now, "m", 5),
        ("session:a", "claude", now - 2 * 86400, "m", 7),
        ("session:b", "codex", now, "n", 20),
        ("session:@1/c", "claude", now, "m", 100),
        ("session:@2/d", "claude", now, "m", 1000),
        ("session:a", "claude", now - 400 * 86400, "m", 1),
        ("session:a", "claude", 0, "m", 1),
    ];
    let used = at(&store(&rows).conn, Past::Days(7), now, |n| n == 2).unwrap();
    let days = |sums: &Sums| sums.times.iter().map(|time| time.tokens.total()).collect::<Vec<_>>();
    let all = used.sums(None, None);
    assert_eq!((all.total.tokens.total(), all.sessions, days(&all)), (132, 3, vec![0, 0, 0, 0, 7, 0, 125]));
    assert_eq!(
        all.agents
            .iter()
            .map(|(agent, tokens, sessions)| (agent.as_str(), tokens.tokens.total(), *sessions))
            .collect::<Vec<_>>(),
        [("claude", 112, 2), ("codex", 20, 1)]
    );
    assert_eq!(all.models[0].0, ("claude".into(), "m".into()));
    let here = used.sums(Some("claude"), Some(HERE));
    assert_eq!((here.total.tokens.total(), here.sessions, days(&here)), (12, 1, vec![0, 0, 0, 0, 7, 0, 5]));
    assert!(used.complete);
}

#[test]
fn what_a_session_used_counts_for_the_account_it_had_then() {
    use crate::accounts::{Who, add, go_on_with, note_who};
    let dir = std::env::temp_dir().join(format!("agentmind-account-usage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("graph.db")).unwrap();
    let work = add(&dir, crate::ingest::Agent::Claude).unwrap();
    for (id, name) in [(None, "Ana Lee"), (Some(&*work.id), "Shop")] {
        let who = Who { name: name.into(), ..Who::default() };
        note_who(&dir, crate::ingest::Agent::Claude, id, Some(&who)).unwrap();
    }
    go_on_with(&dir, "a", Some(&work.id), None).unwrap();
    let now = live::now();
    store.conn.execute("INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('/home/ana/.claude/projects/shop/a.jsonl', 0, 'a', '', '', 0)", []).unwrap();
    for (key, at, tokens) in [("1", now - 60, 5), ("2", now + 1, 7)] {
        let sql = "INSERT INTO usage(key, session, agent, at, model, fresh, cached, written, output, reasoning) VALUES (?1, 'session:a', 'claude', ?2, 'm', ?3, 0, 0, 0, 0)";
        store.conn.execute(sql, params![key, at, tokens]).unwrap();
    }
    let used = at(&store.conn, Past::Days(2), now + 2, |_| false).unwrap().sums(None, None);
    let agents: Vec<_> = used.agents.iter().map(|(agent, spent, _)| (&**agent, spent.tokens.total())).collect();
    assert_eq!(agents, [("claude/Shop", 7), ("claude/Ana Lee", 5)]);
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

/// The local time belongs to the whole program, so each zone gets a run of its own.
#[cfg(unix)]
#[test]
fn hours_and_days_follow_the_local_clock() {
    for zone in ["Europe/Berlin", "Asia/Kathmandu"] {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "usage_by_time::tests::in_a_zone", "--ignored"])
            .env("TZ", zone)
            .output()
            .unwrap();
        assert!(run.status.success(), "{zone}: {}", String::from_utf8_lossy(&run.stdout));
    }
}

#[test]
#[ignore = "`hours_and_days_follow_the_local_clock` runs it"]
fn in_a_zone() {
    let conn = store(&[]).conn;
    if std::env::var("TZ").unwrap() == "Asia/Kathmandu" {
        // 12:20 there, which is 45 minutes past an hour in London.
        let (begins, names) = times(&conn, Past::Hours(3), 1_767_335_700).unwrap();
        assert_eq!(
            (begins[2], names),
            (1_767_334_500, ["2026-01-02 10:00", "2026-01-02 11:00", "2026-01-02 12:00"].map(String::from).to_vec())
        );
        return;
    }
    // At 3 in the night to 25 October 2026 the clock is set back to 2. It is 04:30 now.
    let now = 1_792_899_000;
    let (begins, names) = times(&conn, Past::Hours(5), now).unwrap();
    assert_eq!(names.iter().map(|name| &name[11..]).collect::<Vec<_>>(), ["01:00", "02:00", "02:00", "03:00", "04:00"]);
    assert!(begins.windows(2).all(|two| two[1] - two[0] == 3600));
    let (begins, names) = times(&conn, Past::Days(3), now + 86400).unwrap();
    assert_eq!(names, ["2026-10-24", "2026-10-25", "2026-10-26"]);
    assert_eq!([begins[1] - begins[0], begins[2] - begins[1]], [86400, 25 * 3600]);
    // The last hour of the long day still belongs to it.
    let late = store(&[("session:a", "claude", begins[2] - 1, "m", 5)]);
    assert_eq!(at(&late.conn, Past::Days(3), now + 86400, |_| false).unwrap().parts[0].time, 1);
}
