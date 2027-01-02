//! Which message of the record a follow-up became (issue 110).

use super::*;

fn nodes(store: &Store, session: &str) -> Vec<Option<i64>> {
    let sql = "SELECT node FROM follow_up WHERE session = ?1 ORDER BY id";
    let mut stmt = store.conn.prepare(sql).unwrap();
    stmt.query_map([session], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
}

fn last_message(store: &Store) -> i64 {
    store.conn.query_row("SELECT max(rowid) FROM node", [], |r| r.get(0)).unwrap()
}

fn sent(store: &Store, session: &str, text: &str) -> i64 {
    let id = enqueue(store, session, "words").unwrap();
    store.conn.execute("UPDATE follow_up SET text = ?2 WHERE id = ?1", params![id, text]).unwrap();
    assert_eq!(claim(store, session).unwrap().unwrap().id, id);
    set_status(store, session, id, "sent").unwrap();
    id
}

#[test]
fn the_same_words_twice_are_two_messages_and_an_older_one_is_neither() {
    let store = memory();
    arrive(&store, "a", "go on");
    store.conn.execute("UPDATE edge SET at = '2020-01-01T00:00:00Z'", []).unwrap();
    sent(&store, "a", "go on");
    sent(&store, "a", "go on");
    link(&store).unwrap();
    assert_eq!(nodes(&store, "a"), [None, None], "a rewritten transcript keeps the time of the old one");
    arrive(&store, "a", "go on");
    let first = last_message(&store);
    link(&store).unwrap();
    assert_eq!(nodes(&store, "a"), [Some(first), None]);
    assert_eq!(texts(&store, "a"), ["", "go on"], "its words go once it is found");
    arrive(&store, "a", "go  on\n");
    link(&store).unwrap();
    assert_eq!(nodes(&store, "a"), [Some(first), Some(last_message(&store))]);
}

#[test]
fn a_command_is_no_message_and_keeps_no_words() {
    let store = memory();
    sent(&store, "a", "/compact");
    arrive(&store, "a", "/compact");
    link(&store).unwrap();
    assert_eq!((nodes(&store, "a"), texts(&store, "a")), (vec![None], vec![String::new()]));
}

#[test]
fn words_never_found_go_after_a_while() {
    let store = memory();
    sent(&store, "a", "something");
    link(&store).unwrap();
    assert_eq!(texts(&store, "a"), ["something"]);
    store.conn.execute("UPDATE follow_up SET claimed_at = claimed_at - 601", []).unwrap();
    link(&store).unwrap();
    assert_eq!((nodes(&store, "a"), texts(&store, "a")), (vec![None], vec![String::new()]));
}

#[test]
fn one_on_its_way_is_sent_once_found() {
    let store = memory();
    let id = enqueue(&store, "a", "go on").unwrap();
    claim(&store, "a").unwrap().unwrap();
    arrive(&store, "a", "go on");
    confirm(&store).unwrap();
    assert_eq!((statuses(&store, "a"), nodes(&store, "a")), (vec!["sent".into()], vec![Some(last_message(&store))]));
    assert_eq!(queued(&store, "a").unwrap()[0].id, id);
}

#[test]
fn a_message_read_anew_is_found_again_and_a_freed_rowid_is_nobody_s() {
    let store = memory();
    sent(&store, "a", "one");
    let second = enqueue(&store, "a", "two").unwrap();
    claim(&store, "a").unwrap().unwrap();
    arrive(&store, "a", "one");
    arrive(&store, "a", "two");
    link(&store).unwrap();
    let (one, two) = (last_message(&store) - 1, last_message(&store));
    assert_eq!(nodes(&store, "a"), [Some(one), Some(two)]);
    // The newest messages are read again in another order, and SQLite gives out their rowids once more.
    store
        .conn
        .execute_batch("DELETE FROM edge WHERE rel = 'said_in'; DELETE FROM node WHERE kind = 'message'")
        .unwrap();
    arrive(&store, "a", "two");
    arrive(&store, "a", "one");
    assert_eq!(last_message(&store) - 1, one, "the rowid of `one` is that of `two` now");
    assert_eq!(nodes(&store, "a"), [None, None], "no row counts a message that it did not become");
    link(&store).unwrap();
    assert_eq!(nodes(&store, "a"), [None, Some(one)], "the one that was sent has no words left to be found by");
    let words = |id: i64| -> String {
        let sql = "SELECT n.body FROM follow_up f JOIN node n ON n.rowid = f.node WHERE f.id = ?1";
        store.conn.query_row(sql, [id], |r| r.get(0)).unwrap()
    };
    assert_eq!(words(second), "two");
}

#[test]
fn a_row_keeps_the_key_that_the_window_gave_its_message() {
    let store = memory();
    let key = "0123456789abcdef0123456789abcdef";
    enqueue_named(&store, "a", "go on", &Choice::default(), &[], Some(key)).unwrap();
    assert_eq!(having(&store, &[key.into(), "other".into()]).unwrap(), [key]);
    assert_eq!(claim(&store, "a").unwrap().unwrap().key, key, "taking it makes no other");
    assert_eq!(queued(&store, "a").unwrap()[0].key.as_deref(), Some(key));
}
