use super::*;
use crate::pictures;
use serde_json::json;

fn made_up(dir: &Path) -> std::path::PathBuf {
    let db = dir.join("opencode.db");
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE session_v2(id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
         CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
         CREATE TABLE session_part(message_id TEXT, session_id TEXT, ordinal INTEGER, type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
         CREATE TABLE credential(id TEXT, token TEXT);
         INSERT INTO credential VALUES ('x', 'quokka-token-77');",
    )
    .unwrap();
    conn.close().unwrap();
    db
}

fn column(store: &Store, sql: &str) -> Vec<String> {
    store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
}

#[test]
fn what_cannot_be_read_hides_nothing_else() {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-odd-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("shop")).unwrap();
    let db = made_up(&dir);
    let theirs = Connection::open(&db).unwrap();
    let folder = dir.join("shop").to_string_lossy().into_owned();
    let far = i64::MAX / 2;
    for (n, id) in ["ses_1", "ses_2", "ses_3"].into_iter().enumerate() {
        theirs
            .execute(
                "INSERT INTO session_v2 VALUES (?1, 'p', NULL, ?2, ?1, ?3, 1798091000000)",
                (id, &folder, n as i64),
            )
            .unwrap();
    }
    theirs
        .execute_batch(&format!(
            r#"INSERT INTO session_v2 VALUES ('ses_odd', 'p', NULL, NULL, NULL, 0, 'soon');
               INSERT INTO session_message VALUES
                 ('a', 'ses_1', 'user', 1, 1798091000000, 1798091000000, '{{"text":"in the first"}}'),
                 ('b', 'ses_2', 'user', 1, {far}, {far}, '{{"text":"at no time"}}'),
                 ('c', 'ses_2', 'user', 2, 1798091000000, 1798091000000, x'00'),
                 ('d', 'ses_2', 'assistant', 3, 1798091000000, 1798091000000, '{{}}'),
                 ('e', 'ses_3', 'user', 1, 1798091000000, 1798091000000, '{{"text":"in the third"}}');
               INSERT INTO session_part VALUES
                 ('d', 'ses_2', 0, 'text', NULL, 1, 1, '[1]'), ('d', 'ses_2', 1, 'text', NULL, 1, 1, 'no JSON'),
                 ('d', 'ses_2', 2, 'text', NULL, 1, 1, '{{"text":"in the second"}}');"#
        ))
        .unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    // The first session cannot be stored. That is its own problem, and leaves nothing half done behind.
    store.conn.execute_batch("CREATE TRIGGER no BEFORE INSERT ON node WHEN new.label = 'ses_1' BEGIN SELECT RAISE(ABORT, 'made up'); END").unwrap();
    let mut ingester = Ingester::new();
    let said = "SELECT body FROM node WHERE kind = 'message' ORDER BY body";
    assert!(read(&mut ingester, &mut store, &db).unwrap());
    assert_eq!(column(&store, said), ["in the second", "in the third"]);
    store.conn.execute_batch("DROP TRIGGER no").unwrap();
    assert!(read(&mut ingester, &mut store, &db).unwrap());
    assert_eq!(column(&store, said), ["in the first", "in the second", "in the third"]);
    assert!(!read(&mut ingester, &mut store, &db).unwrap());
    assert_eq!([next(&db, "ses_2", "c").unwrap(), next(&db, "ses_2", "d").unwrap()], [Some("d".into()), None]);
    assert!(next(&db, "ses_1", "d").is_err());
    assert_eq!(column(&store, "SELECT id FROM node WHERE kind = 'project'").len(), 1, "one folder is one project");
    drop((store, theirs));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn thoughts_steps_and_turns_are_known_while_a_message_grows() {
    use crate::steps::{Kind, stretch};
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-steps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = made_up(&dir);
    let theirs = Connection::open(&db).unwrap();
    let start = 1_798_091_000_000i64;
    let put = |id: &str, kind: &str, seq: i64, at: i64, data: Value| {
        theirs
            .execute(
                "INSERT OR REPLACE INTO session_message VALUES (?1, 'ses_1', ?2, ?3, ?4, ?5, ?6)",
                (id, kind, seq, start + at, start + at + seq, data.to_string()),
            )
            .unwrap();
        theirs
            .execute(
                "INSERT OR REPLACE INTO session_v2 VALUES ('ses_1', 'p', NULL, '/none/shop', 'Cents', ?1, ?2)",
                (start, start + at + seq),
            )
            .unwrap();
    };
    let thinking = |ended: Option<i64>| json!({"type":"reasoning","text":"**Counting**\n\nIn cents.","time":{"created":start + 1000,"completed":ended.map(|ms| start + ms)}});
    let failed = json!({"type":"tool","id":"call_1","name":"bash","state":{"status":"error","input":{"command":"cargo test"},"error":{"message":"left: 1049"}},"time":{"created":start + 4000,"ran":start + 4000,"completed":start + 9000}});
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    let mut ingester = Ingester::new();
    put("m1", "user", 1, 0, json!({"text":"Count in cents"}));
    put("m2", "assistant", 2, 1000, json!({"content":[thinking(None)]}));
    read(&mut ingester, &mut store, &db).unwrap();
    assert_eq!(column(&store, "SELECT title FROM thought"), [""; 0], "it still thinks");

    put(
        "m2",
        "assistant",
        3,
        1000,
        json!({"content":[thinking(Some(3000)), failed, {"type":"text","text":"One test"}]}),
    );
    read(&mut ingester, &mut store, &db).unwrap();
    put(
        "m2",
        "assistant",
        4,
        1000,
        json!({"content":[thinking(Some(3000)), failed, {"type":"text","text":"One test fails."}]}),
    );
    read(&mut ingester, &mut store, &db).unwrap();
    assert_eq!(column(&store, "SELECT title || ms || text FROM thought"), ["Counting20001"]);
    assert_eq!(column(&store, "SELECT owner FROM worked"), ["session:ses_1"]);
    let answer =
        store.conn.query_row("SELECT rowid FROM node WHERE body = 'One test fails.'", [], |r| r.get(0)).unwrap();
    let steps = stretch(&store.conn, answer).unwrap().unwrap().steps().unwrap().unwrap();
    let seen: Vec<_> =
        steps.iter().map(|step| (step.kind, step.text.as_str(), step.more.as_str(), step.ms, step.failed)).collect();
    assert_eq!(
        seen,
        [
            (Kind::Thought, "Counting", "In cents.", Some(2000), false),
            (Kind::Ran, "cargo test", "left: 1049", Some(5000), true)
        ]
    );

    let record = crate::steps::record(&store.conn, "session:ses_1").unwrap().unwrap();
    let opened = record.output(&steps[1].id).unwrap().unwrap();
    assert_eq!((opened.asked.as_str(), opened.text.as_deref()), ("cargo test", Some("left: 1049")));
    assert!(record.output("call_2").unwrap().is_none() && record.output("").unwrap().is_none());

    // A graph from before it noted these gets them when somebody opens the session.
    store.conn.execute_batch("DELETE FROM thought; DELETE FROM worked; UPDATE source SET noted = 0").unwrap();
    let old = crate::steps::unnoted(&store.conn, "session:ses_1").unwrap().unwrap();
    assert!(old.read().unwrap().unwrap().save(&mut store).unwrap());
    assert_eq!(
        column(&store, "SELECT title || ms || text FROM thought UNION ALL SELECT owner FROM worked"),
        ["Counting20001", "session:ses_1"]
    );
    assert_eq!(
        column(&store, "SELECT body FROM node WHERE kind = 'message' ORDER BY id"),
        ["Count in cents", "One test fails."]
    );
    drop((store, theirs));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tokens_are_counted_once_also_in_a_graph_from_before() {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-tokens-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = made_up(&dir);
    let theirs = Connection::open(&db).unwrap();
    let start = 1_798_091_000_000i64;
    let tokens = json!({"input":5,"output":2,"reasoning":3,"cache":{"read":7,"write":1}});
    for (session, parent) in [("ses_1", None), ("ses_2", Some("ses_1"))] {
        theirs
            .execute(
                "INSERT INTO session_v2 VALUES (?1, 'p', ?2, '/none/shop', 'Cents', ?3, ?3)",
                (session, parent, start),
            )
            .unwrap();
        let ended = start + session.ends_with('2') as i64;
        let data = json!({"content":[{"type":"text","text":"Done"}],"tokens":tokens,"time":{"created":start,"completed":ended}});
        theirs
            .execute(
                "INSERT INTO session_message VALUES (?1, ?1, 'assistant', 1, ?2, ?2, ?3)",
                (session, start, data.to_string()),
            )
            .unwrap();
    }
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    for old in ["", "DELETE FROM usage; UPDATE source SET counted = 0"] {
        store.conn.execute_batch(old).unwrap();
        assert!(read(&mut Ingester::new(), &mut store, &db).unwrap());
        assert_eq!(
            column(&store, "SELECT session || ' ' || sum(fresh) || ' ' || sum(output) FROM usage GROUP BY session"),
            ["session:ses_1 10 10"]
        );
        assert!(!read(&mut Ingester::new(), &mut store, &db).unwrap());
    }
    drop((store, theirs));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failed_session_leaves_no_made_up_project_id_behind() {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-split-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("shop")).unwrap();
    let db = made_up(&dir);
    let theirs = Connection::open(&db).unwrap();
    let folder = dir.join("shop").to_string_lossy().into_owned();
    theirs
        .execute("INSERT INTO session_v2 VALUES ('ses_1', 'p', NULL, ?1, 'Coupons', 1, 1798091000000)", [&folder])
        .unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    store
        .conn
        .execute_batch("CREATE TRIGGER no BEFORE INSERT ON source BEGIN SELECT RAISE(ABORT, 'made up'); END")
        .unwrap();
    let mut ingester = Ingester::new();
    assert!(!read(&mut ingester, &mut store, &db).unwrap());
    store.conn.execute_batch("DROP TRIGGER no").unwrap();
    assert!(read(&mut ingester, &mut store, &db).unwrap());
    theirs
        .execute("INSERT INTO session_v2 VALUES ('ses_2', 'p', NULL, ?1, 'Login', 2, 1798091000000)", [&folder])
        .unwrap();
    assert!(read(&mut Ingester::new(), &mut store, &db).unwrap());
    assert_eq!(column(&store, "SELECT id FROM node WHERE kind = 'project'").len(), 1);
    drop((store, theirs));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_commit_is_found_long_after_its_message_began() {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-commit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let shop = dir.join("shop");
    std::fs::create_dir_all(&shop).unwrap();
    let git = |args: &[&str]| {
        let mut command = std::process::Command::new("git");
        let command =
            command.current_dir(&shop).env("GIT_CONFIG_GLOBAL", dir.join("none")).env("GIT_CONFIG_NOSYSTEM", "1");
        let out = command.args(["-c", "user.name=x", "-c", "user.email=x@example.com"]).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "Add coupon support"]);
    let (hash, made) =
        (git(&["rev-parse", "HEAD"]), git(&["log", "-1", "--format=%ct"]).parse::<i64>().unwrap() * 1000);
    let db = made_up(&dir);
    let theirs = Connection::open(&db).unwrap();
    let state = json!({"status":"completed","input":{"command":"git commit -qm 'Add coupon support'"},"content":[]});
    let part = json!({"type":"tool","name":"bash","state":state,"time":{"created":made - 1000,"completed":made + 500}});
    let began = made - 8000;
    theirs
        .execute(
            "INSERT INTO session_v2 VALUES ('ses_1', 'p', NULL, ?1, 'Coupons', ?2, ?2)",
            (shop.to_string_lossy(), began),
        )
        .unwrap();
    let data = json!({"content":[part]}).to_string();
    theirs
        .execute("INSERT INTO session_message VALUES ('a', 'ses_1', 'assistant', 1, ?1, ?1, ?2)", (began, data))
        .unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    read(&mut Ingester::new(), &mut store, &db).unwrap();
    let found = column(&store, "SELECT id FROM node WHERE kind = 'commit'");
    assert!(found.len() == 1 && found[0].ends_with(&hash), "{found:?}");
    drop((store, theirs));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_helper_of_a_helper_works_for_the_session_a_person_started() {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-helpers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = made_up(&dir);
    let theirs = Connection::open(&db).unwrap();
    // The last two started each other, which must not be followed forever.
    for (id, parent) in
        [("top", None), ("child", Some("top")), ("grandchild", Some("child")), ("a", Some("b")), ("b", Some("a"))]
    {
        theirs
            .execute("INSERT INTO session_v2 VALUES (?1, 'p', ?2, '/w', ?1, 0, 1798091000000)", (id, parent))
            .unwrap();
    }
    let edit = json!({"content":[{"type":"tool","name":"edit","state":{"input":{"path":"/w/deep.rs"}}}]}).to_string();
    theirs
        .execute(
            "INSERT INTO session_message VALUES ('m', 'grandchild', 'assistant', 1, 1798091000000, 1798091000000, ?1)",
            [edit],
        )
        .unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    read(&mut Ingester::new(), &mut store, &db).unwrap();
    assert!(column(&store, "SELECT src FROM edge WHERE rel = 'edited'").contains(&"session:top".to_string()));
    drop((store, theirs));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn pictures_of_both_versions_are_found_again() {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-sent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("1")).unwrap();
    let db = made_up(&dir);
    let theirs = Connection::open(&db).unwrap();
    theirs.execute_batch(
        r#"INSERT INTO session_v2 VALUES ('s', 'p', NULL, '/work/shop', 'Coupons', 1798091000000, 1798091000000);
           INSERT INTO session_message VALUES
             ('a', 's', 'user', 1, 1798091000000, 1798091000000, '{"text":"","files":[{"data":"b25l","mime":"image/png","source":{"type":"inline"}},{"data":"eA==","mime":"text/plain"}]}'),
             ('b', 's', 'user', 2, 1798091001000, 1798091001000, '{"text":"Why?","files":[{"uri":"media:00","mime":"image/png"}]}');"#,
    ).unwrap();
    let old = dir.join("1").join("opencode.db");
    let theirs_1 = Connection::open(&old).unwrap();
    theirs_1.execute_batch(
        r#"CREATE TABLE session(id TEXT, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
           CREATE TABLE message(id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
           CREATE TABLE part(id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
           INSERT INTO session VALUES ('t', NULL, '/work/shop', 'Coupons', 1798091000000, 1798091000000);
           INSERT INTO message VALUES ('c', 't', 1798091002000, 1798091002000, '{"role":"user"}');
           INSERT INTO part VALUES ('p1', 'c', 't', 1, 1, '{"type":"text","text":"And this?"}'),
                                   ('p2', 'c', 't', 1, 1, '{"type":"file","mime":"image/png","url":"data:image/png;base64,dHdv"}');"#,
    ).unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    for db in [&db, &old] {
        read(&mut Ingester::new(), &mut store, db).unwrap();
    }
    let mut said = store.conn.prepare("SELECT rowid, body FROM node WHERE kind = 'message' ORDER BY at").unwrap();
    let said: Vec<(i64, String)> =
        said.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
    let found = said.into_iter().map(|(key, body)| {
        let read = pictures::place(&store.conn, key).unwrap().unwrap().read().unwrap();
        (
            body,
            read.into_iter()
                .map(|one| if let pictures::Picture::Bytes(bytes) = one { bytes } else { Vec::new() })
                .collect::<Vec<_>>(),
        )
    });
    let expected = [
        ("[Picture]", vec![b"one".to_vec()]),
        ("[Picture]\nWhy?", vec![Vec::new()]),
        ("[Picture]\nAnd this?", vec![b"two".to_vec()]),
    ];
    assert_eq!(found.collect::<Vec<_>>(), expected.map(|(body, bytes)| (body.to_string(), bytes)));
    drop((theirs, theirs_1));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_message_is_read_without_the_list_of_sessions() {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-one-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = made_up(&dir);
    let theirs = Connection::open(&db).unwrap();
    theirs
        .execute_batch(
            r#"INSERT INTO session_message VALUES
             ('a', 's', 'user', 1, 1798091000000, 1798091000000, '{"text":"Why?","files":[{"uri":"media:00"}]}'),
             ('b', 's', 'assistant', 2, 1798091001000, 1798091001000, '{"content":[{"type":"text","text":"So"}]}');
           ALTER TABLE session_v2 DROP COLUMN title;"#,
        )
        .unwrap();
    assert!(Database::open(&db).is_err(), "the sessions cannot be listed");
    assert_eq!(between(&db, "s", "a", "b").unwrap().unwrap(), [json!({"type":"text","text":"So"})]);
    assert_eq!(files(&db, "a").unwrap().0, json!([{"uri":"media:00"}]));
    theirs.execute("INSERT INTO session_message VALUES ('c', 's', 'user', 3, 1, 1, '[1]')", []).unwrap();
    assert_eq!(files(&db, "c").unwrap().0, json!([]), "a message in another form has none");
    drop(theirs);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn version_1_is_read_from_its_own_tables() {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("opencode.db");
    let theirs = Connection::open(&db).unwrap();
    let folder = dir.join("shop").to_string_lossy().into_owned();
    theirs
        .execute_batch(
            r#"CREATE TABLE session(id TEXT, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER);
               CREATE TABLE message(id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
               CREATE TABLE part(id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
               INSERT INTO message VALUES ('m1', 'ses_1', 1798091000000, 1798091000000, '{"role":"user"}'),
                                          ('m2', 'ses_1', 1798091001000, 1798091001000, '{"role":"assistant","modelID":"gpt-6-sol","providerID":"openai","variant":"high"}'),
                                          ('m3', 'ses_2', 1798091001000, 1798091001000, '{"role":"assistant","agent":"explore","finish":"stop"}'),
                                          ('m4', 'ses_3', 1798091001000, 1798091001000, '{"role":"assistant","finish":"tool-calls"}');
               INSERT INTO part VALUES
                 ('p1', 'm1', 'ses_1', 1, 1798091000000, '{"type":"text","text":"Add coupon support"}'),
                 ('p2', 'm1', 'ses_1', 1, 1798091000000, '{"type":"text","text":"text of a file","synthetic":true}'),
                 ('p3', 'm2', 'ses_1', 1, 1798091001000, '{"type":"text","text":"Coupons work now"}'),
                 ('p4', 'm2', 'ses_1', 1, 1798091002000, '{"type":"tool","callID":"c","tool":"bash","state":{"status":"completed","input":{"command":"git commit -m x"},"output":"[main 1a2b3c4] Add coupons","time":{"start":1798091001000,"end":1798091002000}}}');"#,
        )
        .unwrap();
    theirs.execute("INSERT INTO session VALUES ('ses_1', NULL, ?1, 'Coupons', 1798091000000, 1798091000000),
                             ('ses_2', 'ses_1', ?1, 'Look', 1798091001000, 1798091001000), ('ses_3', 'ses_1', ?1, 'Test', 1798091001000, 1798091001000)", [&folder]).unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    let mut ingester = Ingester::new();
    assert!(read(&mut ingester, &mut store, &db).unwrap());
    assert!(!read(&mut ingester, &mut store, &db).unwrap());
    assert_eq!(
        column(&store, "SELECT body FROM node WHERE kind = 'message' ORDER BY id"),
        ["Add coupon support", "Coupons work now"]
    );
    assert_eq!(column(&store, "SELECT label FROM node WHERE kind = 'commit'"), ["1a2b3c4 Add coupons"]);
    let used = "SELECT body FROM node WHERE kind = 'session'";
    assert_eq!(column(&store, used), ["openai/gpt-6-sol\nhigh"]);
    // A graph from before it knew models looks for them once.
    store
        .conn
        .execute_batch("UPDATE node SET body = '' WHERE kind = 'session'; UPDATE source SET used = NULL")
        .unwrap();
    assert!(read(&mut ingester, &mut store, &db).unwrap());
    assert_eq!(column(&store, used), ["openai/gpt-6-sol\nhigh"]);
    store.conn.execute_batch("UPDATE source SET used = 'gpt-6-sol', offset = 0, modified = 0").unwrap();
    assert!(read(&mut ingester, &mut store, &db).unwrap());
    assert!(column(&store, "SELECT model FROM model_change").is_empty(), "only its provider was not known before");
    assert!(!read(&mut ingester, &mut store, &db).unwrap());
    assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'subagent' ORDER BY id"), ["ended\nexplore", "0\n"]);
    // The end of an answer moves its session, or the board would keep the words that it had until then.
    theirs
        .execute_batch(
            r#"UPDATE part SET data = '{"type":"text","text":"Coupons work now. Ship it?"}', time_updated = 1798091007000 WHERE id = 'p3';
               UPDATE message SET data = '{"role":"assistant","finish":"stop","time":{"completed":1798091007000}}', time_updated = 1798091007000 WHERE id = 'm2'"#,
        )
        .unwrap();
    assert!(read(&mut ingester, &mut store, &db).unwrap());
    let times = "SELECT strftime('%s', at) FROM node WHERE kind = 'session' OR body LIKE '%Ship it?' ORDER BY kind";
    assert_eq!(column(&store, times), ["1798091001", "1798091007"]);
    drop((store, theirs));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sessions_and_subagents_are_read_from_the_database_as_they_grow() {
    let dir = std::env::temp_dir().join(format!("agentmind-opencode-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = made_up(&dir);
    let theirs = Connection::open(&db).unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    let mut ingester = Ingester::new();
    let folder = dir.join("shop").to_string_lossy().into_owned();
    let session = |id: &str, parent: Option<&str>, title: &str, updated: i64| {
        theirs
            .execute(
                "INSERT OR REPLACE INTO session_v2 VALUES (?1, 'p', ?2, ?3, ?4, 1798091000000, ?5)",
                (id, parent, &folder, title, updated),
            )
            .unwrap();
    };
    let message = |id: &str, session: &str, kind: &str, seq: i64, at: i64, data: Value| {
        theirs
            .execute(
                "INSERT OR REPLACE INTO session_message VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
                (id, session, kind, seq, at, data.to_string()),
            )
            .unwrap();
    };
    let edit = |path: &str| json!({"type":"tool","id":"c1","name":"edit","state":{"status":"completed","input":{"path":path}},"time":{"created":1798091100000_i64}});
    session("ses_one", None, "Add coupons", 1798091200000);
    message("msg_u1", "ses_one", "user", 1, 1798091000000, json!({"text":"Add coupon support"}));
    message(
        "msg_a1",
        "ses_one",
        "assistant",
        2,
        1798091100000,
        json!({"model":{"id":"claude-opus-5-5","providerID":"anthropic"},"content":[{"type":"text","text":"Coupons now work"}, edit(&format!("{folder}/src/cart.rs"))]}),
    );
    // A newer row keeps its parts in their own table, with the type as a column.
    message("msg_a2", "ses_one", "assistant", 3, 1798091150000, json!({"content":[]}));
    let patch = json!({"name":"patch","state":{"status":"completed","input":{"patchText":"*** Begin Patch\n*** Update File: src/login.rs\n+x"}},"time":{"created":1798091150000_i64}});
    theirs
        .execute(
            "INSERT INTO session_part VALUES ('msg_a2', 'ses_one', 0, 'tool', 'c2', 0, 1798091150000, ?1)",
            [patch.to_string()],
        )
        .unwrap();
    theirs
        .execute(
            "INSERT INTO session_part VALUES ('msg_a2', 'ses_one', 1, 'text', NULL, 0, 1798091150000, ?1)",
            [json!({"text":"Login fixed"}).to_string()],
        )
        .unwrap();
    session("ses_two", Some("ses_one"), "", 1798091300000);
    message(
        "msg_s1",
        "ses_two",
        "assistant",
        1,
        1798091300000,
        json!({"content":[{"type":"text","text":"sub says"}, edit(&format!("{folder}/helper.rs"))], "agent": "explore"}),
    );
    session("ses_four", Some("ses_two"), "Read the helper", 1798091310000);
    message(
        "msg_s4",
        "ses_four",
        "assistant",
        1,
        1798091310000,
        json!({"content":[{"type":"tool","name":"shell","state":{"status":"running","input":{"command":"ls"}}}]}),
    );
    session("ses_three", None, "token=quokka77 in the title", 1798091400000);
    message("msg_u3", "ses_three", "user", 1, 1798091400000, json!({"text":"hello"}));

    assert!(read(&mut ingester, &mut store, &db).unwrap());
    assert!(!read(&mut ingester, &mut store, &db).unwrap(), "nothing changed");
    let mut said = column(&store, "SELECT body FROM node WHERE kind = 'message' ORDER BY id");
    said.sort();
    assert_eq!(said, ["Add coupon support", "Coupons now work", "Login fixed", "hello"]);
    let edited = "SELECT s.label || ' ' || n.label FROM edge e JOIN node n ON n.id = e.dst JOIN node s ON s.id = e.src WHERE rel = 'edited' AND s.kind = 'session' ORDER BY 1";
    assert_eq!(
        column(&store, edited),
        ["Add coupons helper.rs", "Add coupons src/cart.rs", "Add coupons src/login.rs"]
    );
    assert_eq!(
        column(&store, "SELECT label FROM node WHERE kind = 'session' ORDER BY label"),
        ["Add coupons", "token=[secret removed: token] in the title"]
    );
    assert_eq!(
        column(&store, "SELECT body FROM node WHERE kind = 'session' ORDER BY label"),
        ["anthropic/claude-opus-5-5", ""]
    );
    assert!(store.search("quokka", "").unwrap().contains("Nothing found"));
    let agents = "SELECT id || '|' || label || '|' || replace(body, char(10), '|') || (SELECT group_concat('|' || rel || ' ' || dst, '') FROM edge WHERE src = n.id AND rel <> 'edited') FROM node n WHERE kind = 'subagent' ORDER BY rowid";
    let lead = "subagent:ses_one/ses_two|Untitled sub-agent|";
    let below =
        "subagent:ses_one/ses_four|Read the helper|1||part_of session:ses_one|started_by subagent:ses_one/ses_two";
    assert_eq!(column(&store, agents), [&format!("{lead}0|explore|part_of session:ses_one"), below]);
    assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'submessage'"), ["sub says"]);
    message("msg_s2", "ses_two", "idle", 2, 1798091450000, json!({"outcome":"succeeded"}));
    session("ses_two", Some("ses_one"), "", 1798091450000);
    // A graph from before sub-agents.
    store.conn.execute_batch("DELETE FROM edge WHERE src = 'subagent:ses_one/ses_four'; DELETE FROM node WHERE id = 'subagent:ses_one/ses_four'").unwrap();
    assert!(read(&mut ingester, &mut store, &db).unwrap() && !read(&mut ingester, &mut store, &db).unwrap());
    assert_eq!(column(&store, agents), [&format!("{lead}ended|explore|part_of session:ses_one"), below]);

    let ends = |seq: i64, at: i64, data: Value| {
        message(&format!("msg_i{seq}"), "ses_three", "idle", seq, at, data);
        session("ses_three", None, "Hello", at);
    };
    let mut waits = || {
        read(&mut ingester, &mut store, &db).unwrap();
        column(&store, "SELECT session || ' ' || why || ' ' || coalesce(until, '') FROM turn WHERE paused IS NOT NULL")
    };
    ends(2, 1798091500000, json!({"outcome":"interrupted"}));
    assert_eq!(waits(), ["ses_three stopped "]);
    ends(3, 1798091510000, json!({"outcome":"succeeded"}));
    assert!(waits().is_empty());
    ends(
        4,
        1798091520000,
        json!({"outcome":"failed","error":{"type":"provider.go-limit","message":"made up","retryAfterMs":60000}}),
    );
    assert_eq!(waits(), ["ses_three credit 1798091580"]);
    ends(
        5,
        1798091530000,
        json!({"outcome":"failed","error":{"type":"provider.transport","message":"made up","retryAfterMs":60000}}),
    );
    assert_eq!(waits(), ["ses_three error "]);
    let said = column(&store, "SELECT session || ' ' || said FROM turn WHERE said IS NOT NULL");
    assert_eq!(said, ["ses_three made up"], "not of used-up credit");
    let told = || crate::turns::take_errors(&store.conn).unwrap();
    assert!(told().is_empty(), "after a day nobody has to hear it");
    let sql = "UPDATE turn SET paused = strftime('%Y-%m-%dT%H:%M:%SZ'), said = 'made up' WHERE session = 'ses_three'";
    store.conn.execute(sql, []).unwrap();
    assert_eq!(told(), [("ses_three".to_string(), "made up".to_string())]);
    assert!(told().is_empty(), "it comes once");

    message("msg_u2", "ses_one", "user", 4, 1798091500000, json!({"text":"And expiry dates"}));
    session("ses_one", None, "Add coupons", 1798091500000);
    assert!(read(&mut ingester, &mut store, &db).unwrap());
    assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'message'").len(), 5);
    assert_eq!(
        column(&store, "SELECT session FROM source ORDER BY session"),
        ["ses_four", "ses_one", "ses_three", "ses_two"]
    );

    session("ses_five", None, "", 1798091600000);
    message(
        "msg_u5",
        "ses_five",
        "user",
        1,
        1798091600000,
        json!({"text":format!("Task from Ana{}Add a picture", crate::team::SIGNED)}),
    );
    assert!(read(&mut ingester, &mut store, &db).unwrap());
    assert_eq!(column(&store, "SELECT label FROM node WHERE id = 'session:ses_five'"), ["Add a picture"]);
    drop((store, theirs));
    std::fs::remove_dir_all(&dir).unwrap();
}
