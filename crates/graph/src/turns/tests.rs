use super::*;
use crate::store::Store;
use std::path::Path;

fn why(store: &Store) -> Option<(Why, Option<i64>)> {
    paused(&store.conn).unwrap().remove("s").filter(|pause| !pause.over).map(|pause| (pause.why, pause.until))
}

#[test]
fn follow_ups_wait_until_the_person_or_the_named_time_lets_them_go_on() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let at = |ago: &str| -> String {
        store.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)", [ago], |r| r.get(0)).unwrap()
    };
    let now: i64 = store.conn.query_row("SELECT unixepoch()", [], |r| r.get(0)).unwrap();
    let mut turn = Turn::load(&store.conn, "s").unwrap();
    assert_eq!((turn.clone(), why(&store)), (Turn::default(), None));
    let pause = |why, until| Some((why, until));

    turn.stops(&at("-60 seconds"), Why::Stopped, None);
    turn.save(&store.conn, "s").unwrap();
    assert_eq!((Turn::load(&store.conn, "s").unwrap(), why(&store)), (turn.clone(), pause(Why::Stopped, None)));
    go_on(&store.conn, "s").unwrap();
    turn.save(&store.conn, "s").unwrap();
    assert_eq!(why(&store), None, "the reader does not take back what the person said");
    assert!(
        went_on(&store.conn, "s").unwrap()
            && stopped(&store.conn, "s").unwrap()
            && paused(&store.conn).unwrap()["s"].over
    );

    // It stops again in this very second, and the person goes on in the same one.
    stops(&store.conn, "s", Why::Stopped).unwrap();
    store.conn.execute("UPDATE turn SET go_on = unixepoch(paused)", []).unwrap();
    assert_eq!(why(&store), pause(Why::Stopped, None));
    go_on(&store.conn, "s").unwrap();
    assert_eq!(why(&store), None);

    for (until, waits) in [(Some(now + 90), true), (Some(now - 30), true), (Some(now - 90), false), (None, true)] {
        turn = Turn::default();
        turn.stops(&at("+2 seconds"), Why::Credit, until);
        turn.save(&store.conn, "s").unwrap();
        assert_eq!(why(&store).is_some(), waits, "{until:?}");
    }
    speaks(&store.conn, "s").unwrap();
    assert!(why(&store).is_some() && !stopped(&store.conn, "s").unwrap(), "new words bring no credit");
    turn.answers(&at("-1 seconds"));
    assert_ne!(turn, Turn::default(), "that was said before");
    turn.answers(&at("+3 seconds"));
    assert_eq!(turn, Turn::default());
    turn.save(&store.conn, "s").unwrap();
    assert!(!went_on(&store.conn, "s").unwrap());
}

#[test]
fn used_up_credit_stays_the_reason_whoever_says_first_that_it_stopped() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let before: String =
        store.conn.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 seconds')", [], |r| r.get(0)).unwrap();
    stops(&store.conn, "s", Why::Error).unwrap();
    let mut turn = Turn::load(&store.conn, "s").unwrap();
    let since = turn.paused.clone();
    turn.stops(&before, Why::Credit, Some(i64::from(i32::MAX)));
    assert_eq!(turn.paused, since, "the later time counts");
    turn.save(&store.conn, "s").unwrap();
    let credit = Some((Why::Credit, Some(i64::from(i32::MAX))));
    assert_eq!(why(&store), credit);
    stops(&store.conn, "s", Why::Error).unwrap();
    assert_eq!(why(&store), credit);
    // Signed in to another account, the person lets it go on. When that one fails too, the rest waits again.
    go_on(&store.conn, "s").unwrap();
    assert_eq!(why(&store), None);
    stops(&store.conn, "s", Why::Error).unwrap();
    assert_eq!(why(&store), Some((Why::Error, None)));
    stops(&store.conn, "s", Why::Stopped).unwrap();
    assert_eq!(why(&store), Some((Why::Stopped, None)));
    speaks(&store.conn, "s").unwrap();
    assert_eq!(why(&store), None);
}

#[test]
fn a_turn_without_an_end_runs_until_an_hour_of_silence() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let set = |started: &str, ended: &str| {
        let sql = "INSERT OR REPLACE INTO turn(session, started, ended) VALUES ('s', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1), strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?2))";
        store.conn.execute(sql, [started, ended]).unwrap();
        runs(&store.conn, "s").unwrap()
    };
    assert!(!runs(&store.conn, "s").unwrap());
    assert_eq!(busy(&store.conn, "s").unwrap(), None, "nobody can tell");
    assert_eq!(
        [set("-1 minutes", "-2 minutes"), set("-2 minutes", "-1 minutes"), set("-2 hours", "-3 hours")],
        [true, false, false]
    );
    store.conn.execute("INSERT INTO node(id, kind, label, body, at) VALUES ('session:s', 'session', '', '', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))", []).unwrap();
    assert!(set("-2 hours", "-3 hours"), "it did something a moment ago");
    assert_eq!(busy(&store.conn, "s").unwrap(), Some(true));
}

#[test]
fn the_wider_of_two_forms_says_what_codex_may_do() {
    use serde_json::json;
    let old = |kind: &str| json!({ "type": kind });
    let entry = |access: &str, path: Value| json!({ "access": access, "path": path });
    let root = || json!({ "type": "special", "value": { "kind": "root" } });
    let new =
        |entries: &[Value]| json!({ "type": "managed", "file_system": { "type": "restricted", "entries": entries } });
    let shop = entry("write", json!({ "type": "path", "path": "/w/shop" }));
    let none = Value::Null;
    for (old, new, want) in [
        (old("read-only"), none.clone(), Some(Rights::Read)),
        (old("workspace-write"), new(&[entry("read", root()), shop.clone()]), Some(Rights::Write)),
        (none.clone(), new(&[entry("read", root())]), Some(Rights::Read)),
        (none.clone(), new(&[entry("read", root()), shop]), Some(Rights::Write)),
        (none.clone(), new(&[entry("write", root())]), Some(Rights::Full)),
        (old("read-only"), json!({ "type": "disabled" }), Some(Rights::Full)),
        (none.clone(), json!({ "type": "managed", "file_system": { "type": "unrestricted" } }), Some(Rights::Full)),
        (old("danger-full-access"), none.clone(), Some(Rights::Full)),
        (none.clone(), json!({ "type": "external" }), None),
        (none.clone(), none, None),
    ] {
        assert_eq!(Rights::of_codex(&json!({ "sandbox_policy": old, "permission_profile": new })), want, "{old} {new}");
    }
}

#[test]
fn a_stop_without_a_time_keeps_no_other_session_from_being_told() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    stops(&store.conn, "other", Why::Stopped).unwrap();
    let mut turn = Turn::default();
    turn.stops("", Why::Stopped, None);
    turn.save(&store.conn, "s").unwrap();
    assert_eq!((why(&store), paused(&store.conn).unwrap().len()), (Some((Why::Stopped, None)), 2));
    go_on(&store.conn, "s").unwrap();
    assert_eq!(why(&store), None);
    turn.fails("soon", Why::Error, None, &"made up".into());
    turn.save(&store.conn, "s").unwrap();
    assert!(take_errors(&store.conn).is_ok());
    turn.answers("2026-01-01T00:00:00.000Z");
    assert_eq!(turn, Turn::default());
}

/// The answer of the API as a Codex passed it on (issue 143), with a made-up model.
const API_SAYS: &str = r#"Codex stopped with an error. {"type":"error","status":400,"error":{"type":"invalid_request_error","message":"The 'made-up-9' model is not supported when using Codex with a ChatGPT account."}}"#;

#[test]
fn an_error_in_json_shows_only_its_sentence() {
    let sentence =
        "Codex stopped with an error. The 'made-up-9' model is not supported when using Codex with a ChatGPT account.";
    assert_eq!(plain(API_SAYS), sentence);
    assert_eq!(plain(&API_SAYS[..API_SAYS.len() - 3]), sentence, "also when it was cut off after the sentence");
    assert_eq!(plain(&API_SAYS[..API_SAYS.len() - 30]), &sentence[..sentence.len() - 27], "or in it");
    assert_eq!(plain(r#"{"message":"Made up."}"#), "Made up.");
    for same in ["It gave no reason.", "Use {name} here.", r#"{"code":7}"#] {
        assert_eq!(plain(same), same);
    }
    assert_eq!(reason(API_SAYS), sentence.trim_end_matches('.'));
}
