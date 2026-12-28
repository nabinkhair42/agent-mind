use super::*;
use crate::ingest::{Agent, Ingester, transcripts};
use crate::store::Store;
use std::process::Command;

fn setup(name: &str) -> (PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("agentmind-cursor-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("t.db")).unwrap();
    (dir, store)
}

fn write(path: &Path, rows: &[Value]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
}

fn column(store: &Store, sql: &str) -> Vec<String> {
    store.conn.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
}

fn says(role: &str, text: &str) -> Value {
    json!({"role":role,"message":{"content":[{"type":"text","text":text}]}})
}

fn uses(name: &str, input: Value) -> Value {
    json!({"type":"tool_use","id":null,"name":name,"input":input})
}

/// A database as Cursor leaves it when it ends.
fn database(path: &Path, rows: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let theirs = Connection::open(path).unwrap();
    theirs.pragma_update(None, "journal_mode", "WAL").unwrap();
    theirs.execute_batch(rows).unwrap();
    theirs.close().unwrap();
}

const SAID: &str = "SELECT label || ' ' || at || ' ' || body FROM node WHERE kind = 'message' ORDER BY at, rowid";
const DID: &str = "SELECT e.src || ' ' || e.rel || ' ' || n.label FROM edge e JOIN node n ON n.id = e.dst WHERE e.rel IN ('edited', 'committed') ORDER BY 1";
const SESSIONS: &str = "SELECT s.id || ' ' || s.label || ' ' || p.label || ' ' || s.at || ' ' || s.body FROM node s JOIN edge e ON e.src = s.id AND e.rel = 'in' JOIN node p ON p.id = e.dst WHERE s.kind = 'session'";

#[test]
fn a_session_of_the_command_line_is_read() {
    let (dir, mut store) = setup("terminal");
    let (home, repo) = (dir.join(".cursor"), dir.join("shop"));
    std::fs::create_dir_all(&repo).unwrap();
    let start = 1_767_323_040; // 2026-01-02T03:04:00Z
    let git = |at: i64, args: &[&str]| {
        let mut git = Command::new("git");
        git.current_dir(&repo).env("GIT_COMMITTER_DATE", format!("{at} +0000")).args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t.test",
            "-c",
            "commit.gpgsign=false",
        ]);
        assert!(git.args(args).status().unwrap().success());
    };
    git(start, &["init", "-q"]);
    let logs = home.join("projects").join("none-shop").join(LOGS);
    let (log, helper) = (logs.join("a").join("a.jsonl"), logs.join("a").join(HELPERS).join("b.jsonl"));
    let mut rows = vec![
        says(
            "user",
            "<timestamp>Thursday, Jan 1, 2026, 10:04 PM (UTC-5)</timestamp>\n<user_query>\nAdd coupons, password=zebrafish1\n</user_query>",
        ),
        says("user", "<user_info>added by Cursor</user_info>"),
        json!({"role":"assistant","message":{"content":[
            {"type":"text","text":"Working on it\n[REDACTED]"}, uses("StrReplace", json!({"path":"src/cart.rs"})), uses("ApplyPatch", json!("*** Begin Patch\n*** Add File: src/coupon.rs\n+x")),
            uses("Delete", json!({"path":"src/old.rs"})), uses("Read", json!({"path":"src/only_read.rs"})), {"type":"something new"},
        ]}}),
        json!({"role":"assistant","message":{"content":[uses("Shell", json!({"command":"git commit -qm 'Add the big coupon'"}))]}}),
    ];
    write(&log, &rows);
    write(
        &helper,
        &[
            says("user", "<user_query>words for a helper</user_query>"),
            json!({"role":"assistant","message":{"content":[uses("Write", json!({"path":"src/helped.rs"}))]}}),
        ],
    );
    let older = logs.join("c.jsonl");
    write(&older, &[says("user", "<user_query>An older one</user_query>")]);
    for other in ["a.jsonl", "a/notes.jsonl", "a/subagents/a.jsonl", "a/a.txt", "../agent-tools/x.jsonl"] {
        write(&logs.join(other), &[]);
    }
    let chat = home.join("chats").join("0a1b").join("a");
    let hidden =
        json!({"name":"New Agent","lastUsedModel":"composer-9","blobEncryptionKey":"quokka-key-77"}).to_string();
    let hex: String = hidden.bytes().map(|byte| format!("{byte:02x}")).collect();
    database(
        &chat.join("store.db"),
        &format!("CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT); INSERT INTO meta VALUES ('0', '{hex}');"),
    );
    std::fs::write(
        chat.join("meta.json"),
        json!({"title":"Coupons","cwd":&repo,"createdAtMs":start * 1000,"updatedAtMs":(start + 90) * 1000}).to_string(),
    )
    .unwrap();

    let found = transcripts(&[(Agent::Cursor, &home)]);
    assert_eq!(found, [&log, &helper, &older].map(|path| (Agent::Cursor, path.clone())));
    let mut ingester = Ingester::new();
    for (agent, path) in &found {
        assert!(ingester.file(&mut store, *agent, path).unwrap());
    }
    // Cursor does not say that the command ended. The next row shows it, and only git knows the commit.
    assert!(!column(&store, DID).iter().any(|did| did.contains("committed")));
    git(start + 300, &["commit", "-q", "--allow-empty", "-m", "Add the big coupon"]);
    rows.extend([says("assistant", "Coupons work now"), json!({"type":"turn_ended","status":"success"})]);
    write(&log, &rows);
    assert!(
        ingester.file(&mut store, Agent::Cursor, &log).unwrap()
            && !ingester.file(&mut store, Agent::Cursor, &log).unwrap()
    );

    let said = column(&store, SAID);
    assert_eq!(
        said[..3],
        [
            "user Add coupons, password=[secret removed: password]",
            "assistant Working on it",
            "assistant Coupons work now"
        ]
        .map(|said| said.replacen(' ', " 2026-01-02T03:04:00.000Z ", 1))
    );
    assert!(said.len() == 4 && said[3].ends_with(" An older one"), "{said:?}");
    let sessions = column(&store, SESSIONS);
    assert_eq!(sessions[0], "session:a Coupons local/shop 2026-01-02T03:05:30.000Z composer-9");
    assert!(sessions.len() == 2 && sessions[1].starts_with("session:c An older one local/unknown"), "{sessions:?}");
    const AGENTS: &str = "SELECT n.id || ' ' || n.label || ' ' || replace(n.body, char(10), ' ') || (SELECT group_concat(s.body, '|') FROM edge e JOIN node s ON s.id = e.src WHERE e.dst = n.id AND e.rel = 'said_in') FROM node n WHERE kind = 'subagent'";
    assert_eq!(column(&store, AGENTS), ["subagent:a/b words for a helper 1 words for a helper"]);
    let mut did = column(&store, DID);
    assert_eq!(did.pop().as_deref(), Some("subagent:a/b edited src/helped.rs"));
    assert!(did[0].starts_with("session:a committed ") && did[0].ends_with(" Add the big coupon"), "{did:?}");
    assert_eq!(
        did[1..],
        ["src/cart.rs", "src/coupon.rs", "src/helped.rs", "src/old.rs"].map(|file| format!("session:a edited {file}"))
    );
    assert!(!std::fs::read(dir.join("t.db")).unwrap().windows(13).any(|part| part == b"quokka-key-77"));
    drop(store); // Windows does not delete an open file.
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_of_the_editor_gets_its_title_from_a_database_that_stays_as_it_is() {
    let (dir, mut store) = setup("editor");
    let db = dir.join("50% of #1").join("state.vscdb");
    let about = json!({"name":"Coupons with password=zebrafish1","createdAt":1767323045000i64,"lastUpdatedAt":1767323105000i64,
            "workspaceIdentifier":{"uri":{"fsPath":"/none/shop"}},"modelConfig":{"modelName":"default"}});
    database(&db, &format!("CREATE TABLE cursorDiskKV(key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
            INSERT INTO cursorDiskKV VALUES ('composerData:a', CAST('{about}' AS BLOB)), ('composerData:b', NULL), ('composerData:c', 'no JSON');"));
    let state = || {
        let files = std::fs::read_dir(db.parent().unwrap()).unwrap().map(|file| file.unwrap().path());
        let mut files: Vec<_> = files.map(|file| (file.clone(), std::fs::read(file).unwrap())).collect();
        files.sort();
        files
    };
    let before = state();
    let mut ingester = Ingester::new();
    ingester.cursor = db.clone();
    for id in ["a", "b", "c"] {
        let log = dir.join("projects").join("none-shop").join(LOGS).join(id).join(format!("{id}.jsonl"));
        write(&log, &[says("user", "<user_query>Add coupons</user_query>")]);
        assert!(ingester.file(&mut store, Agent::Cursor, &log).unwrap());
    }
    assert!(state() == before, "{:?}", state().iter().map(|(file, _)| file.clone()).collect::<Vec<_>>());
    // While Cursor has it open, what is new stands in the log only.
    let theirs = Connection::open(&db).unwrap();
    theirs.execute("INSERT INTO cursorDiskKV VALUES ('composerData:d', '{\"name\":\"Newest\"}')", []).unwrap();
    assert_eq!(in_editor(&db, "d").unwrap()["title"], "Newest");
    drop(theirs);
    let sessions = column(&store, SESSIONS);
    assert_eq!(
        sessions[0],
        "session:a Coupons with password=[secret removed: password] local/shop 2026-01-02T03:05:05.000Z "
    );
    assert!(
        sessions.len() == 3 && sessions[1..].iter().all(|session| session.contains(" Add coupons local/unknown ")),
        "{sessions:?}"
    );
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn its_files_are_known_from_paths_of_every_system() {
    for path in [
        "/h/.cursor/projects/p/agent-transcripts/a.jsonl",
        "/h/.cursor/projects/p/agent-transcripts/a/a.jsonl",
        r"C:\h\.cursor\projects\c-p\agent-transcripts\a\subagents\b.jsonl",
    ] {
        assert_eq!(Agent::of_source(path), Agent::Cursor, "{path}");
    }
    assert_eq!(Agent::of_source("/h/.claude/projects/-h-agent-transcripts/a.jsonl"), Agent::Claude);
}

#[test]
fn a_row_in_another_form_does_not_hide_the_others() {
    let (dir, mut store) = setup("odd-rows");
    let log = dir.join("projects").join("none-shop").join(LOGS).join("a").join("a.jsonl");
    let odd = [json!(3), json!(["role"]), json!({"role":"user","message":"Add coupons"})];
    write(&log, &[&odd[..], &[says("user", "<user_query>Add taxes</user_query>")]].concat());
    Ingester::new().file(&mut store, Agent::Cursor, &log).unwrap();
    assert_eq!(column(&store, "SELECT body FROM node WHERE kind = 'message'"), ["Add taxes"]);
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}
