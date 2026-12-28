mod find;

use super::*;

#[test]
fn a_new_graph_can_be_opened_several_times_at_once() {
    for n in 0..20 {
        let path = std::env::temp_dir().join(format!("agentmind-new-{}-{n}.db", std::process::id()));
        std::thread::scope(|all| {
            let threads: Vec<_> = (0..4).map(|_| all.spawn(|| Store::open(&path).map(drop))).collect();
            threads.into_iter().for_each(|t| t.join().unwrap().unwrap());
        });
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn a_graph_from_before_the_faster_indexes_gets_them() {
    let path = std::env::temp_dir().join(format!("agentmind-indexes-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let indexes = |store: &Store| -> String {
        let sql = "SELECT group_concat(name, ' ') FROM (SELECT name FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL ORDER BY name)";
        store.conn.query_row(sql, [], |r| r.get(0)).unwrap()
    };
    let store = Store::open(&path).unwrap();
    let new = indexes(&store);
    assert_eq!(
        new,
        "edge_dst_at node_commit_scan node_file_scan node_kind_at node_session_list source_session source_waiting usage_session usage_time"
    );
    store
        .conn
        .execute_batch(
            "DROP INDEX edge_dst_at; DROP INDEX node_commit_scan; DROP INDEX node_file_scan; DROP INDEX node_session_list;
             CREATE INDEX node_session_scan ON node(at DESC, id, label) WHERE kind = 'session';
             CREATE INDEX edge_dst ON edge(dst, rel, src);
             INSERT INTO node(id, kind, label, body, at) VALUES ('session:s', 'session', 'Title', '', '2026');",
        )
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(indexes(&store), new);
    let title = "SELECT label FROM node INDEXED BY node_session_list WHERE kind = 'session'";
    assert_eq!(store.conn.query_row(title, [], |r| r.get::<_, String>(0)).unwrap(), "Title");
    drop(store);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn nodes_that_are_indexed_later_are_found_like_all_others() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    // As an earlier version made it.
    store
        .conn
        .execute_batch(
            "DROP TRIGGER search_ai; CREATE TRIGGER search_ai AFTER INSERT ON node WHEN new.kind NOT IN ('subagent', 'submessage') BEGIN
               INSERT INTO node_fts(rowid, label, body) VALUES (new.rowid, new.label, new.body);
             END;",
        )
        .unwrap();
    upgrade(&mut store.conn).unwrap();
    let tx = store.conn.transaction().unwrap();
    let put = |id: &str, text: &str| put_node(&tx, id, "message", "user", text, "").unwrap();
    let remove = |id: &str| assert_eq!(tx.execute("DELETE FROM node WHERE id = ?1", [id]).unwrap(), 1);
    let found = |word: &str| {
        let sql = "SELECT count(*) FROM node_fts WHERE node_fts MATCH ?1";
        tx.query_row(sql, [word], |r| r.get::<_, i64>(0)).unwrap()
    };
    put("a", "apple");
    put("b", "banana");
    index_later(&tx).unwrap();
    remove("b"); // Its number is free now, and the next one gets it.
    put("c", "cherry");
    put("d", "damson");
    put("d", "elder");
    put("e", "fig");
    remove("e");
    put("a", "grape");
    index_now(&tx).unwrap();
    put("f", "hazel");
    assert_eq!(
        ["apple", "banana", "cherry", "damson", "elder", "fig", "grape", "hazel"].map(found),
        [0, 0, 1, 0, 1, 0, 1, 1]
    );
    // Fails when the index is not what the nodes say.
    tx.execute("INSERT INTO node_fts(node_fts, rank) VALUES ('integrity-check', 1)", []).unwrap();
    // What sub-agents said is left out, now and later, and removing it does no harm.
    index_later(&tx).unwrap();
    for text in ["iris", "jasmine"] {
        put_node(&tx, "g", "submessage", "user", text, "").unwrap();
    }
    index_now(&tx).unwrap();
    assert_eq!(["iris", "jasmine"].map(found), [0, 0]);
    remove("g");
    tx.execute("INSERT INTO node_fts(node_fts, rank) VALUES ('integrity-check', 1)", []).unwrap();
    assert_eq!(
        tx.query_row("SELECT count(*) FROM meta WHERE key = 'indexed_to'", [], |r| r.get::<_, i64>(0)).unwrap(),
        0
    );
}

#[test]
fn a_batch_that_is_cut_off_leaves_nothing_and_others_search_meanwhile() {
    let dir = std::env::temp_dir().join(format!("agentmind-cut-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (path, copy) = (dir.join("t.db"), dir.join("copy.db"));
    let mut store = Store::open(&path).unwrap();
    let beside = Store::open(&path).unwrap();
    let found = |conn: &Connection, word: &str| {
        conn.query_row("SELECT count(*) FROM node_fts WHERE node_fts MATCH ?1", [word], |r| r.get::<_, i64>(0)).unwrap()
    };
    let batch = |tx: &Transaction, word: &str| {
        index_later(tx).unwrap();
        for i in 0..500 {
            put_node(tx, &format!("message:{word}:{i}"), "message", "user", &format!("{word} {}", "x".repeat(500)), "")
                .unwrap();
        }
    };
    let tx = store.conn.transaction().unwrap();
    batch(&tx, "apple");
    index_now(&tx).unwrap();
    tx.commit().unwrap();

    // Little memory, so that SQLite writes to the file long before the end.
    store.conn.execute_batch("PRAGMA cache_size = 10").unwrap();
    let log = |db: &Path| db.with_extension("db-wal");
    let before = log(&path).metadata().unwrap().len();
    let tx = store.conn.transaction().unwrap();
    batch(&tx, "banana");
    for step in ["before the index", "after it"] {
        assert_eq!((found(&beside.conn, "apple"), found(&beside.conn, "banana")), (500, 0), "{step}");
        // What a killed program leaves is what is in the files now.
        std::fs::copy(&path, &copy).unwrap();
        std::fs::copy(log(&path), log(&copy)).unwrap();
        assert!(log(&copy).metadata().unwrap().len() > before, "some of the batch is in the file");
        let mut after = Store::open(&copy).unwrap();
        let count = |conn: &Connection, sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count(&after.conn, "SELECT count(*) FROM node"), 500, "{step}");
        assert_eq!(count(&after.conn, "SELECT count(*) FROM meta WHERE key = 'indexed_to'"), 0, "{step}");
        let again = after.conn.transaction().unwrap();
        batch(&again, "banana");
        index_now(&again).unwrap();
        again.execute("INSERT INTO node_fts(node_fts, rank) VALUES ('integrity-check', 1)", []).unwrap();
        again.commit().unwrap();
        assert_eq!((found(&after.conn, "apple"), found(&after.conn, "banana")), (500, 500), "{step}");
        drop(after);
        for file in [copy.clone(), log(&copy), copy.with_extension("db-shm")] {
            let _ = std::fs::remove_file(file);
        }
        if step == "before the index" {
            index_now(&tx).unwrap();
        }
    }
    tx.commit().unwrap();
    assert_eq!(found(&beside.conn, "banana"), 500);
    drop((store, beside));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_graph_cleaned_by_older_rules_is_cleaned_again() {
    let dir = std::env::temp_dir().join(format!("agentmind-again-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.db");
    {
        let store = Store::open(&path).unwrap();
        for i in 0..200 {
            store
                .conn
                .execute("INSERT INTO node(id, kind, label, body, at) VALUES (?1, 'message', 'PASSWORD=zebrafish', 'token=quokka77', '')", [i])
                .unwrap();
        }
        store.conn.execute("INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('p', 0, 's', '', 'password: zebrafish', 0)", []).unwrap();
        store.conn.execute("INSERT INTO shown VALUES ('session:s', '', 'token=quokka77')", []).unwrap();
        store.conn.execute("UPDATE meta SET value = '0'", []).unwrap();
    }
    let holds = |word: &str| {
        std::fs::read_dir(&dir)
            .unwrap()
            .any(|f| std::fs::read(f.unwrap().path()).unwrap().windows(word.len()).any(|w| w == word.as_bytes()))
    };
    assert!(holds("zebrafish") && holds("quokka77"));

    let store = Store::open(&path).unwrap();
    assert!(!holds("zebrafish") && !holds("quokka77"), "the old text must leave the file and its log");
    let hits = |word: &str| -> i64 {
        store.conn.query_row("SELECT count(*) FROM node_fts WHERE node_fts MATCH ?1", [word], |r| r.get(0)).unwrap()
    };
    assert_eq!((hits("quokka77"), hits("removed")), (0, 200));
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Sessions with their title and time. The session `s` has ten long messages, the others one.
fn graph(sessions: &[(&str, &str, &str)], text: &str) -> Store {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let tx = store.conn.transaction().unwrap();
    for (id, title, at) in sessions {
        let session = format!("session:{id}");
        put_node(&tx, "project:p", "project", title, "", at).unwrap();
        put_node(&tx, &session, "session", title, "", at).unwrap();
        put_edge(&tx, &session, "in", "project:p", at).unwrap();
        put_node(&tx, &format!("commit:{id}"), "commit", title, "", at).unwrap();
        put_edge(&tx, &session, "committed", &format!("commit:{id}"), at).unwrap();
        for i in 0..if *id == "s" { 10 } else { 1 } {
            let message = format!("message:{id}:{i}");
            put_node(&tx, &message, "message", "assistant", &format!("{text}{}", "x".repeat(7000)), at).unwrap();
            put_edge(&tx, &message, "said_in", &session, at).unwrap();
        }
    }
    tx.commit().unwrap();
    store
}

fn now() -> String {
    Connection::open_in_memory()
        .unwrap()
        .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')", [], |r| r.get(0))
        .unwrap()
}

fn answers(store: &Store) -> [String; 3] {
    [store.recent("", 24), store.search("coupon", ""), store.session("session:s", 100)].map(|a| a.unwrap())
}

#[test]
fn a_deleted_session_does_not_come_back_and_leaves_the_others_alone() {
    use crate::ingest::{Agent, Ingester};
    let dir = std::env::temp_dir().join(format!("agentmind-deleted-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("shop")).unwrap();
    let ids = ["00000000-0000-4000-8000-000000000001", "00000000-0000-4000-8000-000000000002"];
    let say = |id: &str, words: &[&str]| {
        let row = |(n, words): (usize, &&str)| {
            format!(
                "{}\n",
                serde_json::json!({ "type": "user", "cwd": "/shop", "uuid": format!("{id}-{n}"), "timestamp": format!("2026-01-31T10:00:0{n}Z"), "message": { "role": "user", "content": words } })
            )
        };
        let path = dir.join("shop").join(format!("{id}.jsonl"));
        std::fs::write(&path, words.iter().enumerate().map(row).collect::<String>()).unwrap();
        path
    };
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    let paths = ids.map(|id| say(id, &["Add coupons"]));
    paths.iter().for_each(|path| assert!(Ingester::new().file(&mut store, Agent::Claude, path).unwrap()));
    let count = |store: &Store, what: &str| {
        store.conn.query_row(&format!("SELECT count(*) FROM {what}"), [], |r| r.get::<_, i64>(0)).unwrap()
    };
    assert_eq!((count(&store, "node WHERE kind = 'session'"), count(&store, "node WHERE kind = 'message'")), (2, 2));

    store.delete(&[ids[0].into()]).unwrap();
    say(ids[0], &["Add coupons", "And more"]);
    let mut reader = Ingester::new();
    assert!(
        !reader.file(&mut store, Agent::Claude, &paths[0]).unwrap()
            && !reader.file(&mut store, Agent::Claude, &paths[0]).unwrap()
    );
    assert_eq!(
        (
            count(&store, "node WHERE kind = 'session'"),
            count(&store, "node WHERE kind = 'message'"),
            count(&store, "source"),
            count(&store, "node WHERE kind = 'project'")
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(count(&store, &format!("edge WHERE src LIKE '%{0}%' OR dst LIKE '%{0}%'", ids[0])), 0);
    let gone = store
        .changes(0)
        .unwrap()
        .rows
        .into_iter()
        .filter(|(id, text, _)| id.contains(ids[0]) && text.is_none())
        .count();
    assert_eq!(gone, 2, "teammates are told that the session and its message are gone");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_answer_is_limited() {
    let (at, title) = (now(), "coupon ".repeat(6_000));
    let ids: Vec<String> = (0..40).map(|i| if i == 0 { "s".into() } else { i.to_string() }).collect();
    let sessions: Vec<_> = ids.iter().map(|id| (id.as_str(), title.as_str(), at.as_str())).collect();
    for answer in answers(&graph(&sessions, "coupon ")) {
        assert!(answer.len() < ANSWER + 1000, "{}", answer.len());
        assert!(answer.contains("to keep this answer short") || answer.matches("## ").count() == 12);
    }
}

#[test]
fn sessions_from_the_future_do_not_hide_real_ones() {
    let ids: Vec<String> = (0..40).map(|i| i.to_string()).collect();
    let mut sessions: Vec<_> = ids.iter().map(|id| (id.as_str(), "coupon", "9999-01-01")).collect();
    let at = now();
    sessions.push(("s", "Real work", &at));
    let store = graph(&sessions, "coupon ");
    let recent = store.recent("", 24).unwrap();
    assert!(recent.contains("Real work") && recent.matches("## ").count() == 1, "{recent}");
    assert!(
        store.search("coupon", "").unwrap().contains("at: unknown time")
            && !store.session("session:0", 1).unwrap().contains("9999")
    );
}

#[test]
fn times_too_far_ahead_are_taken_out_when_the_graph_opens() {
    let path = std::env::temp_dir().join(format!("agentmind-ahead-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut store = Store::open(&path).unwrap();
    let tx = store.conn.transaction().unwrap();
    for (id, at) in [("message:1", "2026-01-01"), ("message:2", "9999-01-01")] {
        put_node(&tx, id, "message", "user", "hi", at).unwrap();
        put_edge(&tx, id, "said_in", "session:s", at).unwrap();
    }
    put_node(&tx, "session:s", "session", "Title", "", "9999-01-01").unwrap();
    tx.commit().unwrap();
    let times = "SELECT group_concat(at, ' ') FROM (SELECT at FROM node UNION ALL SELECT at FROM edge)";
    let far = |store: &Store| store.conn.query_row(times, [], |r| r.get::<_, String>(0)).unwrap().contains("9999");
    assert!(!far(&store), "refused when written");
    // As an earlier version stored them.
    store.conn.execute_batch("UPDATE node SET at = '9999-01-01' WHERE id <> 'message:1'; UPDATE edge SET at = '9999-01-01' WHERE src = 'message:2'").unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    let session: String = store.conn.query_row("SELECT at FROM node WHERE id = 'session:s'", [], |r| r.get(0)).unwrap();
    assert_eq!((far(&store), session.as_str()), (false, "2026-01-01"));
    drop(store);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn every_node_is_cleaned_before_it_is_cut() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let tx = store.conn.transaction().unwrap();
    let body = format!("{} token=quokka77", "x".repeat(BODY - 10));
    put_node(&tx, "message:a", "message", "password: zebrafish", &body, "").unwrap();
    let (label, body): (String, String) =
        tx.query_row("SELECT label, body FROM node", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(label, "password: [secret removed: password]");
    assert!(body.ends_with("x token=[se…"), "{}", &body[BODY - 20..]);
}
