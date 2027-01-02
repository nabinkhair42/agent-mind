mod claude;
mod link;
mod order;
mod others;

use super::delivery::{
    Claimed, NOT_STARTED, UNSURE, caught_up, claim, confirm, deliver_to, fail_abandoned, give_up, in_time, late,
    set_status, signal, with_pictures,
};
use super::queue::{offered, signed};
use super::*;
use agentmind::ingest::Ingester;
use agentmind::store::clean_body;
use agentmind::team::Peer;
use agentmind::{attached, pictures};
use rusqlite::params;

#[test]
fn auto_switches_to_a_mode_that_copilot_offers_in_the_terminal() {
    use Agent::{Antigravity, Claude, Codex, Copilot};

    let offered = start_modes(Copilot);
    for (agent, id) in [(Claude, "auto"), (Codex, "approve-for-me"), (Antigravity, "auto")] {
        let mode = agentmind::modes::like(agent, id, Copilot).unwrap();
        assert_eq!(mode.id, "interactive");
        assert!(offered.contains(&mode));
    }
}

#[test]
fn a_follow_up_keeps_the_model_that_was_chosen_for_it() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    store.update_team(&["1".into()], &[]).unwrap();
    let choice = Choice::new(Some("gpt-6-sol"), Some("high"));
    let id = enqueue_with(&store, "a", "hi", &choice).unwrap();
    assert!(send_now(&store, &Homes::default(), "a", id).unwrap_err().to_string().contains("keeps its model"));
    for (path, takes) in [("/x/rollout-a.jsonl", false), ("/x/opencode.db#a", true), ("/x/projects/w/a.jsonl", true)] {
        let sql =
            "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, 'a', '/w', '', 0)";
        store.conn.execute("DELETE FROM source", []).unwrap();
        store.conn.execute(sql, [path]).unwrap();
        assert_eq!(send_now(&store, &Homes::default(), "a", id).is_ok(), takes, "{path}");
    }
    reword(&store, "a", id, "hi", "hello", false).unwrap();
    assert_eq!(claim(&store, "a").unwrap().unwrap().choice, choice);
    set_status(&store, "a", id, "failed: made up").unwrap();
    send_again(&store, "a", id).unwrap();
    assert_eq!(claim(&store, "a").unwrap().unwrap().choice, choice);
    enqueue(&store, "b", "hi").unwrap();
    assert_eq!(claim(&store, "b").unwrap().unwrap().choice, Choice::default());
    let planned = Choice { mode: Some("plan".into()), ..Choice::default() };
    enqueue_with(&store, "c", "hi", &planned).unwrap();
    assert_eq!(claim(&store, "c").unwrap().unwrap().choice, planned, "without a model");
    let odd = Choice { model: Some("--yolo".into()), ..Choice::default() };
    assert_eq!(enqueue_with(&store, "a", "hi", &odd).unwrap_err().to_string(), "That is not the name of a model.");
}
#[test]
fn what_the_turn_has_already_is_no_change_and_goes_into_it() {
    let dir = std::env::temp_dir().join(format!("agentmind-messaging-same-{}", std::process::id()));
    let homes = Homes { data: dir.clone(), codex: dir.join("codex"), ..Homes::default() };
    let sessions = homes.codex.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let file = sessions.join("rollout-a.jsonl");
    let writes = |sandbox: &str, at: &str| {
        let about = serde_json::json!({ "sandbox_policy": { "type": sandbox }, "approval_policy": "never" });
        let turn = serde_json::json!({ "type": "turn_context", "timestamp": at, "payload": about });
        let before = std::fs::read_to_string(&file).unwrap_or_default();
        std::fs::write(&file, format!("{before}{turn}\n")).unwrap();
    };
    writes("danger-full-access", "2026-01-01T00:00:00.000Z");
    let store = memory();
    let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title, used) VALUES (?1, 0, 'a', '/w', '', 0, ?2)";
    let used = Choice::new(Some("gpt-6-sol"), Some("high"));
    store.conn.execute(sql, [file.to_str().unwrap(), &used.body()]).unwrap();
    let mode = |mode: &str| Choice { mode: Some(mode.into()), ..Choice::default() };
    let goes = |choice: &Choice| {
        let id = enqueue_with(&store, "a", "hi", choice).unwrap();
        let goes = send_now(&store, &homes, "a", id).is_ok();
        let kept = queued(&store, "a").unwrap().pop().unwrap().choice;
        assert_eq!(kept, *choice, "when the turn ends before, it starts with what was chosen for it");
        remove(&store, "a", id).unwrap();
        goes
    };
    assert!(goes(&mode("full-access")), "its record says so");
    assert!(goes(&Choice { mode: Some("full-access".into()), ..used.clone() }));
    assert!(goes(&Choice::new(Some("gpt-6-sol-20261201"), None)), "the same one, spelled otherwise");
    let others = [mode("read-only"), Choice::new(Some("gpt-6-luna"), None), Choice::new(None, Some("low"))];
    for other in
        [others, ["other/gpt-6-sol", "gpt-6-sol[1m]", "gpt-6.1-sol"].map(|id| Choice::new(Some(id), None))].concat()
    {
        assert!(!goes(&other), "{other:?}");
    }

    // The turn began with another mode a moment ago, and the record does not say that yet.
    let began = enqueue_with(&store, "a", "begin", &mode("read-only")).unwrap();
    claim(&store, "a").unwrap();
    let now = || session_modes(&store, &homes, "a").unwrap().now.unwrap().id;
    for status in ["given", "sent"] {
        set_status(&store, "a", began, status).unwrap();
        assert_eq!((now().as_str(), goes(&mode("read-only")), goes(&mode("full-access"))), ("read-only", true, false));
    }
    // A later turn in the record counts, also one that somebody began in another program.
    writes("danger-full-access", "2099-01-01T00:00:00.000Z");
    assert_eq!((now().as_str(), goes(&mode("read-only")), goes(&mode("full-access"))), ("full-access", false, true));
    let _ = std::fs::remove_dir_all(dir);
}

use std::cell::RefCell;
use std::sync::Mutex;
use std::time::{Duration, Instant};

fn memory() -> Store {
    Store::open(Path::new(":memory:")).unwrap()
}

/// As the reader does once an agent wrote these words down. Each row is a second later than the one before.
pub(crate) fn arrive(store: &Store, session: &str, text: &str) {
    let node = "INSERT INTO node(id, kind, label, body, at)
                SELECT 'message:' || count(*), 'message', 'user', ?1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', count(*) || ' seconds') FROM node";
    let edge = "INSERT INTO edge(src, rel, dst, at) SELECT id, 'said_in', 'session:' || ?1, at FROM node ORDER BY rowid DESC LIMIT 1";
    store.conn.execute(node, [text]).unwrap();
    store.conn.execute(edge, [session]).unwrap();
}

fn sam(name: &str) -> Peer {
    Peer { id: "sam".into(), name: name.into(), synced_at: String::new() }
}

fn live(session: &str, busy: Option<bool>) -> LiveSession {
    LiveSession { busy, ..LiveSession::free(Agent::Codex, session, "") }
}

#[test]
fn a_transcript_is_read_before_its_follow_up_goes() {
    let dir = std::env::temp_dir().join(format!("agentmind-messaging-behind-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::open(&dir.join("graph.db")).unwrap();
    store.conn.execute_batch(SCHEMA).unwrap();
    // Codex compresses an old one, and the graph keeps its plain name.
    for (id, compressed) in
        [("22222222-2222-2222-2222-222222222222", false), ("33333333-3333-3333-3333-333333333333", true)]
    {
        let file = dir.join(format!("rollout-2026-12-24T01-02-03-{id}.jsonl"));
        let write = |kinds: &[&str]| {
            let row = |kind: &&str| serde_json::json!({ "timestamp": "2099-01-01T00:00:00.000Z", "type": "event_msg", "payload": { "type": kind, "reason": "interrupted" } });
            std::fs::write(&file, kinds.iter().map(|kind| format!("{}\n", row(kind))).collect::<String>()).unwrap();
        };
        write(&["task_started"]);
        Ingester::new().file(&mut store, Agent::Codex, &file).unwrap();
        write(&["task_started", "turn_aborted"]);
        let mut now = file.clone();
        if compressed {
            now = file.with_extension("jsonl.zst");
            let packed = ruzstd::encoding::compress_to_vec(
                &std::fs::read(&file).unwrap()[..],
                ruzstd::encoding::CompressionLevel::Fastest,
            );
            std::fs::write(&now, packed).unwrap();
            std::fs::remove_file(&file).unwrap();
        }
        assert!(caught_up(&store, &mut None, id) && !turns::stopped(&store.conn, id).unwrap(), "nothing waits for it");
        enqueue(&store, id, "hi").unwrap();
        assert!(caught_up(&store, &mut None, id));
        assert!(turns::stopped(&store.conn, id).unwrap(), "compressed: {compressed}");
        std::fs::remove_file(now).unwrap();
        assert!(caught_up(&store, &mut None, id), "one that is gone says nothing more");
    }
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn statuses(store: &Store, session: &str) -> Vec<String> {
    queued(store, session).unwrap().into_iter().map(|q| q.status).collect()
}

fn with_team(texts: &[&str]) -> Store {
    let mut store = memory();
    store.update_team(&["ben".into(), "cy".into()], &[]).unwrap();
    for text in texts {
        enqueue_to(&store, "@1/s", text, &Choice::default(), None).unwrap();
    }
    store
}

fn set(store: &Store, sql: &str) {
    store.conn.execute_batch(&format!("UPDATE follow_up SET {sql}")).unwrap();
}

#[test]
fn processes_delivering_together_send_each_message_once_and_in_order() {
    let dir = std::env::temp_dir().join(format!("agentmind-queue-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("graph.db");
    let store = Store::open(&path).unwrap();
    let expected: Vec<String> = (0..40).map(|i| i.to_string()).collect();
    for text in &expected {
        enqueue(&store, "a", text).unwrap();
    }
    let got = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                let store = Store::open(&path).unwrap();
                while statuses(&store, "a").contains(&"waiting".to_string()) {
                    confirm(&store).unwrap();
                    deliver_to(&store, &[live("a", None)], |_, followup| {
                        got.lock().unwrap().push(followup.text.clone());
                        arrive(&store, "a", &followup.text);
                        Ok(())
                    })
                    .unwrap();
                }
            });
        }
    });
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(got.into_inner().unwrap(), expected);
}

#[test]
fn a_busy_session_waits_and_others_do_not() {
    let store = memory();
    enqueue(&store, "busy", "later").unwrap();
    enqueue(&store, "free", "now").unwrap();
    enqueue(&store, "closed", "when it is back").unwrap();
    let got = RefCell::new(Vec::new());
    let send = |s: &LiveSession, _: &Claimed| {
        got.borrow_mut().push(s.session.clone());
        Ok(())
    };
    assert_eq!(deliver_to(&store, &[live("busy", Some(true)), live("free", Some(false))], send).unwrap(), 1);
    assert_eq!(*got.borrow(), ["free"]);
    assert_eq!(statuses(&store, "busy"), ["waiting"]);
    assert_eq!(statuses(&store, "closed"), ["waiting"]);
    assert_eq!(deliver_to(&store, &[live("busy", Some(false))], send).unwrap(), 1);
    arrive(&store, "busy", "later");
    confirm(&store).unwrap();
    assert_eq!(statuses(&store, "busy"), ["sent"]);
}

#[test]
fn the_next_one_goes_when_the_agent_wrote_the_last_one_down_and_is_free() {
    let store = memory();
    let round = || {
        confirm(&store).unwrap();
        deliver_to(&store, &[live("a", None)], |_, _| Ok(())).unwrap()
    };
    let given = || queued(&store, "a").unwrap().iter().map(|q| q.given.is_some()).collect::<Vec<_>>();
    let secret = "use  password=zebrafish1\r\nin the test";
    for text in [secret, "go on", "go on"] {
        enqueue(&store, "a", text).unwrap();
    }
    assert_eq!([round(), round()], [1, 0]);
    assert_eq!((given(), statuses(&store, "a")), (vec![true, false, false], vec!["waiting".into(); 3]));
    let first = queued(&store, "a").unwrap().remove(0);
    assert!(
        first.sending
            && remove(&store, "a", first.id).is_err()
            && reword(&store, "a", first.id, secret, "x", false).is_err()
    );
    let turn = |started: &str, ended: &str| {
        store
            .conn
            .execute("INSERT OR REPLACE INTO turn(session, started, ended) VALUES ('a', ?1, ?2)", [started, ended])
            .unwrap();
    };
    let now: String = store.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ')", [], |r| r.get(0)).unwrap();
    turn(&now, "");
    arrive(&store, "a", "somebody typed this in the session itself");
    arrive(&store, "a", &clean_body("use password=zebrafish1\nin the test"));
    assert_eq!((round(), statuses(&store, "a")), (0, vec!["sent".into(), "waiting".into(), "waiting".into()]));
    turn(&now, &now);
    assert_eq!([round(), round()], [1, 0]);
    arrive(&store, "a", "go on");
    assert_eq!([round(), round()], [1, 0]);
    assert_eq!(given(), [false, false, true]);
}

#[test]
fn an_agent_that_takes_pictures_gets_them_beside_the_words() {
    let dir = std::env::temp_dir().join(format!("agentmind-beside-{}", std::process::id()));
    let png = &b"\x89PNG\r\n\x1a\n"[..];
    let copy = [pictures::keep(&dir, png).unwrap().unwrap()];
    let sent = || vec![("image/png", data_encoding::BASE64.encode(png))];
    let given = |words: &str| with_pictures(&dir, &pictures::with(words, &copy), None).unwrap();
    assert_eq!([given("Why?"), given("")], [("Why?".into(), sent()), ("[Image #1]".into(), sent())]);
    assert_eq!(given("/review it"), (pictures::with("/review it", &copy), vec![]));
    let (ana, file) = (
        "00112233445566778899aabbccddeeff",
        attached::Attached { id: "7".repeat(32), name: String::new(), size: png.len() as u64 },
    );
    attached::take(&dir, ana, &file, png).unwrap();
    let text = attached::unpack(&dir, ana, &format!("Look\n\nPicture: attached:{}", file.id)).unwrap();
    assert_eq!(with_pictures(&dir, &text, Some(ana)).unwrap(), ("Look".into(), sent()));
    for (text, sender) in [(text.clone(), "f".repeat(32)), (pictures::with("Look", &copy), ana.into())] {
        assert_eq!(with_pictures(&dir, &text, Some(&sender)).unwrap(), (text, vec![]));
    }
    // From a connected device they come without a sender.
    let mut mine = memory();
    mine.update_team(&[ana.into()], &[]).unwrap();
    enqueue_from(&mine, "a", &Peer { id: ana.into(), ..sam("PC") }, &text, &Choice::default()).unwrap();
    let claimed = claim(&mine, "a").unwrap().unwrap();
    assert_eq!(
        (claimed.sender.as_deref(), with_pictures(&dir, &claimed.text, None).unwrap()),
        (None, ("Look".into(), sent()))
    );
    let store = memory();
    let id = enqueue(&store, "a", &pictures::with("Why?", &copy)).unwrap();
    assert_eq!(deliver_to(&store, &[live("a", None)], |_, _| Ok(())).unwrap(), 1);
    arrive(&store, "a", "[Picture]\nWhy?");
    confirm(&store).unwrap();
    assert_eq!((statuses(&store, "a"), id), (vec!["sent".into()], 1));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(with_pictures(&dir, &pictures::with("Why?", &copy), None).unwrap_err().to_string().contains("is gone"));
}

#[test]
fn what_an_agent_does_not_start_on_is_given_up_and_put_right_when_it_does() {
    let store = memory();
    let id = enqueue(&store, "a", "one").unwrap();
    let free = [live("a", None)];
    assert_eq!(deliver_to(&store, &free, |_, _| Ok(())).unwrap(), 1);
    assert!(late(&store).unwrap().is_empty());
    set(&store, "claimed_at = claimed_at - 121");
    let now_late = late(&store).unwrap();
    assert_eq!(now_late, [(id, "a".to_string())]);
    give_up(&store, &[live("a", Some(true))], &now_late).unwrap();
    assert_eq!(statuses(&store, "a"), ["waiting"], "it works on something else");
    give_up(&store, &free, &now_late).unwrap();
    assert_eq!(statuses(&store, "a"), [format!("failed: {NOT_STARTED}")]);
    assert!(unsure(NOT_STARTED) && unsure(UNSURE));
    assert_eq!(deliver_to(&store, &free, |_, _| Ok(())).unwrap(), 0, "never again by itself");

    let again = send_again(&store, "a", id).unwrap();
    assert_eq!((send_again(&store, "a", id).unwrap(), texts(&store, "a").len()), (again, 2), "pressed twice");
    assert_eq!(deliver_to(&store, &free, |_, _| Ok(())).unwrap(), 1);
    let now: i64 = store.conn.query_row("SELECT unixepoch()", [], |r| r.get(0)).unwrap();
    let sql = "UPDATE node SET at = strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch'); UPDATE edge SET at = (SELECT at FROM node)";
    arrive(&store, "a", "one");
    store.conn.execute_batch(&sql.replace("?1", &(now - 60).to_string())).unwrap();
    confirm(&store).unwrap();
    assert_eq!(statuses(&store, "a")[1], "sent");
    remove(&store, "a", again).unwrap_err();

    for (text, why) in [("two", UNSURE), ("three", "no")] {
        enqueue(&store, "b", text).unwrap();
        assert_eq!(deliver_to(&store, &[live("b", None)], |_, _| Err(why.into())).unwrap(), 0);
        arrive(&store, "b", text);
    }
    confirm(&store).unwrap();
    assert_eq!(statuses(&store, "b"), ["sent", "failed: no"]);
}

#[test]
fn the_words_go_when_a_follow_up_was_delivered_and_not_before() {
    let dir = std::env::temp_dir().join(format!("agentmind-emptied-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let graph = dir.join("graph.db");
    let store = Store::open(&graph).unwrap();
    let first = enqueue(&store, "a", "use zebrafish").unwrap();
    for id in [enqueue(&store, "a", "the other").unwrap(), first] {
        store.conn.execute("UPDATE follow_up SET status = 'failed: no', key = id WHERE id = ?1", [id]).unwrap();
    }
    let second = send_again(&store, "a", first).unwrap();
    store.conn.execute("UPDATE follow_up SET status = 'failed: no' WHERE id = ?1", [second]).unwrap();
    let third = send_again(&store, "a", second).unwrap();
    for status in ["sending", "given"] {
        store.conn.execute("UPDATE follow_up SET status = ?2 WHERE id = ?1", params![third, status]).unwrap();
        assert_eq!(texts(&store, "a"), ["use zebrafish", "the other", "use zebrafish", "use zebrafish"], "{status}");
    }
    // Until the record has it, or the time to look for it is over.
    set_status(&store, "a", third, "sent").unwrap();
    assert_eq!(texts(&store, "a")[0], "use zebrafish");
    store.conn.execute("UPDATE follow_up SET claimed_at = claimed_at - 601", []).unwrap();
    tend(&store).unwrap();
    assert_eq!(texts(&store, "a"), ["", "the other", "", ""]);
    let all = all_queued(&store).unwrap();
    assert_eq!(
        all.iter().map(|q| (q.id, q.again)).collect::<Vec<_>>(),
        [(first, None), (first + 1, None), (second, Some(first)), (third, Some(second))]
    );
    assert!(send_again(&store, "a", first).is_err(), "nothing is left to send");
    let last = enqueue(&store, "a", "use zebrafish").unwrap();
    assert_eq!(claim(&store, "a").unwrap().unwrap().id, last);
    set_status(&store, "a", last, "sent").unwrap();
    store.conn.execute("UPDATE follow_up SET claimed_at = claimed_at - 601 WHERE id = ?1", [last]).unwrap();
    tend(&store).unwrap();
    assert_eq!(texts(&store, "a")[4], "");
    assert_eq!(all_queued(&store).unwrap().len(), 4);
    drop(store);
    let file = std::fs::read(&graph).unwrap();
    assert!(!file.windows(9).any(|part| part == b"zebrafish"), "nor is it left in the file");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_a_session_here_cannot_take_for_a_week_ends_too() {
    let store = memory();
    enqueue(&store, "a", "one").unwrap();
    assert!(queued(&store, "a").unwrap()[0].until.is_some());
    set(&store, "at = NULL");
    tend(&store).unwrap();
    assert_eq!(statuses(&store, "a"), ["waiting"], "nobody noted when the first version wrote it");
    set(&store, "at = unixepoch() - 7 * 86400 - 1");
    tend(&store).unwrap();
    assert_eq!(statuses(&store, "a"), ["failed: This session could not take it for 7 days."]);
}

#[test]
fn a_finished_grok_build_one_session_has_no_modes() {
    let store = memory();
    let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, 'g', '/w', '', 0)";
    store.conn.execute(sql, ["/made/.grok/sessions/w/g/updates.jsonl"]).unwrap();
    assert_eq!(session_modes(&store, &Homes::default(), "g").unwrap(), agentmind::modes::Modes::default());
}

#[test]
fn finished_sessions_go_on_where_their_agent_can() {
    let (store, dir) = (memory(), std::env::temp_dir().join(format!("agentmind-goes-on-{}", std::process::id())));
    let copilot = |id: &str, client: &str| {
        std::fs::create_dir_all(dir.join(id)).unwrap();
        std::fs::write(dir.join(id).join("workspace.yaml"), format!("id: {id}\nclient_name: {client}\nname: x\n"))
            .unwrap();
        dir.join(id).join("events.jsonl")
    };
    let read = [
        ("editor", copilot("editor", "vscode-agent-host")),
        ("terminal", copilot("terminal", "github/cli")),
        ("old", dir.join("old").join("events.jsonl")),
        ("codex", dir.join("rollout-1.jsonl")),
    ];
    for (session, path) in read {
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES (?1, 0, ?2, '/w', '', 0)";
        store.conn.execute(sql, params![path.to_str(), session]).unwrap();
    }
    let got = ["editor", "terminal", "old", "codex", "never read"]
        .map(|session| (starts_again(&store, session).unwrap(), runs_itself(&store, session).unwrap()));
    assert_eq!(
        got,
        [(true, false), (true, true), (true, true), (false, false), (false, false)],
        "VS Code needs no program of ours"
    );
    let says = ["editor", "terminal", "old", "codex", "never read"].map(|session| says_who(&store, session).unwrap());
    assert_eq!(says, [false, true, true, true, false], "VS Code does not say which session calls");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_session_that_waits_for_its_user_or_may_be_busy_gets_nothing() {
    let store = memory();
    let opencode = |session: &str, busy| LiveSession { agent: Agent::OpenCode, ..live(session, busy) };
    let asks = LiveSession { needs_you: Some("It asked you a question.".into()), ..opencode("asks", Some(false)) };
    for session in ["asks", "unknown", "free"] {
        enqueue(&store, session, "hi").unwrap();
    }
    let sessions = [asks, opencode("unknown", None), opencode("free", Some(false))];
    assert_eq!(deliver_to(&store, &sessions, |_, _| Ok(())).unwrap(), 1);
    assert_eq!(
        ["asks", "unknown", "free"].map(|s| queued(&store, s).unwrap()[0].given),
        [None, None, Some(Given::NotStarted)]
    );
}

#[test]
fn one_agent_that_fails_stops_no_other() {
    let store = memory();
    enqueue(&store, "a", "one").unwrap();
    enqueue(&store, "b", "two").unwrap();
    let send = |s: &LiveSession, _: &Claimed| if s.session == "a" { panic!("made up") } else { Ok(()) };
    assert_eq!(deliver_to(&store, &[live("a", None), live("b", None)], send).unwrap(), 1);
    assert_eq!(statuses(&store, "a"), [format!("failed: {UNSURE}")]);
    assert_eq!(queued(&store, "b").unwrap()[0].given, Some(Given::NotStarted));
}

#[test]
fn a_failure_keeps_its_reason_and_is_not_retried() {
    let store = memory();
    enqueue(&store, "a", "one").unwrap();
    assert_eq!(deliver_to(&store, &[live("a", None)], |_, _| Err("no answer".into())).unwrap(), 0);
    assert_eq!(statuses(&store, "a"), ["failed: no answer"]);
    assert_eq!(deliver_to(&store, &[live("a", None)], |_, _| Ok(())).unwrap(), 0);
}

#[test]
fn a_row_claimed_by_a_dead_process_is_failed_not_resent() {
    let store = memory();
    enqueue(&store, "a", "one").unwrap();
    enqueue(&store, "a", "two").unwrap();
    claim(&store, "a").unwrap().unwrap();
    fail_abandoned(&store, None).unwrap();
    assert!(claim(&store, "a").unwrap().is_none(), "a send in progress holds the session");
    assert_eq!(statuses(&store, "a"), ["waiting", "waiting"]);
    store.conn.execute("UPDATE follow_up SET claimed_at = claimed_at - 121 WHERE status = 'sending'", []).unwrap();
    fail_abandoned(&store, None).unwrap();
    assert!(statuses(&store, "a")[0].starts_with("failed: Sending was interrupted"));
    assert!(claim(&store, "a").unwrap().is_none(), "the person looks first");
    go_on(&store, "a").unwrap();
    assert_eq!(claim(&store, "a").unwrap().unwrap().text, "two");
}

/// S2 of review 103: opening Codex, its version, its login and the steps before `turn/start` each have a limit, and
/// together they can pass the two minutes after which a row counts as lost.
#[test]
fn a_send_that_took_too_long_sends_nothing_rather_than_arrive_after_it_counts_as_lost() {
    assert!(in_time(Instant::now()).is_ok());
    let Some(long_ago) = Instant::now().checked_sub(Duration::from_secs(101)) else { return };
    assert!(matches!(in_time(long_ago), Err(Error::Later)), "so it waits, and nothing was sent");
}

/// S3 of review 103: one session open in two Claude Code processes. The second one's ask takes the row that the first
/// one hands over for lost, because nothing says which process has it. The first one's answer puts it right, and so
/// does the record if that answer never comes.
#[test]
fn a_second_claude_process_takes_the_row_of_the_first_for_lost_until_either_one_says_otherwise() {
    for answered in [true, false] {
        let store = memory();
        for text in ["one", "two"] {
            enqueue(&store, "a", text).unwrap();
        }
        let first: serde_json::Value =
            serde_json::from_str(&claude_next(&store, "a", false).unwrap().unwrap()).unwrap();
        claude_next(&store, "a", false).unwrap().unwrap();
        assert!(statuses(&store, "a")[0].starts_with("failed: Sending was interrupted"));
        if answered {
            claude_done(&store, first["id"].as_i64().unwrap(), "sent", "").unwrap();
        } else {
            arrive(&store, "a", "one");
            confirm(&store).unwrap();
        }
        assert_eq!(statuses(&store, "a")[0], "sent", "{answered}");
    }
}

#[test]
fn empty_oversized_and_command_like_text_is_refused() {
    let store = memory();
    for id in ["-x", "--resume", "../x", ""] {
        assert!(enqueue(&store, id, "hi").is_err(), "{id:?} would be read as an option or a path");
    }
    for text in ["/clear", " \u{feff}/clear", "\n!ls", "one\0two"] {
        assert!(
            enqueue(&store, "a", text).is_err()
                && enqueue_from(&store, "a", &sam("Sam"), text, &Choice::default()).is_err()
        );
    }
    assert!(enqueue(&store, "a", " \n").is_err());
    assert!(enqueue(&store, "a", &"x".repeat(MAX_BYTES + 1)).is_err());
}

fn texts(store: &Store, session: &str) -> Vec<String> {
    queued(store, session).unwrap().into_iter().map(|q| q.text).collect()
}

#[test]
fn a_queue_from_the_first_version_still_sends() {
    let dir = std::env::temp_dir().join(format!("agentmind-old-queue-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("graph.db");
    let old = "CREATE TABLE follow_up(id INTEGER PRIMARY KEY AUTOINCREMENT, session TEXT NOT NULL, text TEXT NOT NULL,
                 status TEXT NOT NULL DEFAULT 'waiting', claimed_at INTEGER);
               INSERT INTO follow_up(session, text) VALUES ('a', 'old');";
    Store::open(&path).unwrap().conn.execute_batch(&format!("{old}{SCHEMA}")).unwrap();
    let store = Store::open(&path).unwrap();
    enqueue(&store, "a", "new").unwrap();
    assert!(claude_next(&store, "a", false).unwrap().unwrap().contains("old"));
    assert_eq!(statuses(&store, "a"), ["waiting", "waiting"]);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}
