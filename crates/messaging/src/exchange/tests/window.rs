//! What the window reads of an exchange, and how a person ends one.

use super::*;
use agentmind::store::Waiting;

fn waits(store: &Store) -> Vec<(String, String, bool)> {
    let bare = |id: &str| id.trim_start_matches("session:").to_string();
    let all = store.waiting().unwrap().into_iter();
    all.map(|Waiting { who, whom, read }| (bare(&who), bare(&whom), read)).collect()
}

#[test]
fn who_waits_for_whom_is_known_on_both_devices_until_it_is_over() {
    let homes = Homes::default();
    let mac = device(Path::new(":memory:"), &["a", "b"], "pc", &["c"]);
    let pc = device(Path::new(":memory:"), &["c"], "mac", &["a"]);
    open(&mac, &[("a", "Working"), ("b", "Working"), ("@1/c", "Working")]);
    open(&pc, &[("c", "Working"), ("@1/a", "Working")]);
    let pair = |who: &str, whom: &str, read| (who.to_string(), whom.to_string(), read);

    ask_session(&mac, &homes, &Caller::plain(Some("a"), ""), "b", "Which port?", &NOW).unwrap();
    assert_eq!(waits(&mac), [pair("a", "b", false)]);
    hears(&mac, "b").unwrap();
    assert_eq!(waits(&mac), [pair("a", "b", true)], "it can end its turn without an answer");
    reply(&mac, &homes, Some("b"), "ask:1", "8080").unwrap();
    assert!(waits(&mac).is_empty());

    tell(&mac, &homes, Some("a"), "shop", "b", "News", false).unwrap();
    assert!(waits(&mac).is_empty(), "nobody wants to hear of it");
    let (number, _) = tell(&mac, &homes, Some("a"), "shop", "session:@1/c", "Push it", true).unwrap();
    assert!(carry(&mac, "mac", &pc, "pc").is_empty());
    assert_eq!((waits(&mac), waits(&pc)), (vec![pair("a", "@1/c", false)], vec![pair("@1/a", "c", false)]));

    // The person at the other device ends it, and so nothing of it arrives there.
    let (id, key) = (format!("tell:{number}"), format!("tell:{number}@mac"));
    pc.end_exchange(&key).unwrap();
    assert!(waits(&pc).is_empty());
    let one = pc.exchange(&key).unwrap().unwrap();
    assert!(one.closed && !one.open && one.said[0].queued);
    let refused = reply(&pc, &homes, Some("c"), &id, "Which branch?").unwrap_err().to_string();
    assert!(refused.contains("a person ended it"), "{refused}");
    assert!(pc.read(&id, None, "c", "agentmind").unwrap().contains("A person ended it"));
    reply(&mac, &homes, Some("a"), &id, "Soon?").unwrap();
    assert!(carry(&mac, "mac", &pc, "pc")[0].contains("a person ended it"));
}

#[test]
fn finished_work_has_its_last_words_commits_and_files() {
    let store = device(Path::new(":memory:"), &["a", "b"], "pc", &[]);
    open(&store, &[("a", "Working"), ("b", "Working")]);
    let (number, _) = tell(&store, &Homes::default(), Some("a"), "shop", "b", "Push it", true).unwrap();
    let key = format!("tell:{number}");
    crate::tests::arrive(&store, "b", &hears(&store, "b").unwrap());
    assert_eq!(store.exchange(&key).unwrap().unwrap().done, None);
    let at = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '100 seconds')";
    for (id, kind, label, rel) in
        [("commit:1", "commit", "1a2b3c4 Push it", "committed"), ("file:1", "file", "src/cart.rs", "edited")]
    {
        let node = format!("INSERT INTO node(id, kind, label, body, at) VALUES (?1, ?2, ?3, '', {at})");
        store.conn.execute(&node, [id, kind, label]).unwrap();
        store.conn.execute(&format!("INSERT INTO edge VALUES ('session:b', ?1, ?2, {at})"), [rel, id]).unwrap();
    }
    store
        .conn
        .execute_batch(&format!(
            "INSERT INTO node(id, kind, label, body, at) VALUES ('message:b:9', 'message', 'assistant', 'Pushed, password=zebrafish1', {at});
             INSERT INTO edge VALUES ('message:b:9', 'said_in', 'session:b', {at});
             UPDATE follow_up SET status = 'sent', ended = 'Answered' || char(10) || strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '200 seconds') || char(10)"
        ))
        .unwrap();
    let done = store.exchange(&key).unwrap().unwrap().done.unwrap();
    assert!(done.said.starts_with("Pushed") && !done.said.contains("zebrafish1"), "{}", done.said);
    assert_eq!((done.commits, done.files), (vec!["1a2b3c4 Push it".into()], vec!["src/cart.rs".to_string()]));
}
