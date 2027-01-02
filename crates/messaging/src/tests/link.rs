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
