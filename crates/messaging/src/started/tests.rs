use super::*;
use crate::exchange::tests::device;
use crate::{answer_approval, approvals, runs};
use agentmind::store::States;
use std::path::Path;
use std::time::Duration;

#[test]
fn an_agent_asks_for_an_approval_and_nothing_starts_before_the_answer() {
    let dir = std::env::temp_dir().join(format!("agentmind-started-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = device(&dir.join("graph.db"), &["a"], "pc", &[]);
    let wanted = Wanted { task: "Draw, password=zebrafish1".into(), ..Wanted::default() };
    let start = |caller: &Caller| start_session(&store, caller, &wanted);
    for nobody in [None, Some("gone")] {
        assert!(start(&Caller::plain(nobody, "shop")).is_err());
    }
    let plain = Caller::plain(Some("a"), "shop");
    assert_eq!(start(&plain).unwrap(), NOT_YET);
    assert_eq!(start(&plain).unwrap(), NOT_YET);
    let approval = approvals(&store).unwrap().remove(0);
    let What::Start(left) = &approval.what else { panic!("{approval:?}") };
    assert!(!approval.known && !left.task.contains("zebrafish1") && approvals(&store).unwrap().len() == 1);
    answer_approval(&store, approval.id, &Err("Not now.".into())).unwrap();
    assert_eq!(start(&plain).unwrap_err().to_string(), "Not now.");
    // The program of the session itself shows who it is.
    runs::begins(&dir, "a", "k").unwrap();
    start(&Caller { key: Some("k"), waits: Duration::ZERO, ..plain }).unwrap();
    assert!(approvals(&store).unwrap()[0].known);
    assert!(!always(&store).unwrap().contains("a"));
    set_always(&store, "a", true).unwrap();
    assert!(always(&store).unwrap().contains("a"));
    set_always(&store, "a", false).unwrap();
    assert!(always(&store).unwrap().is_empty());
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_that_an_agent_began_stands_in_an_exchange_of_both() {
    let store = device(Path::new(":memory:"), &["a", "b", "c"], "pc", &[]);
    let (number, text) = begins(&store, "a", "Draw a page", false).unwrap();
    assert!(text.contains("Task from \"Work a (session:a)") && text.contains(&format!(", tell:{number}\"")), "{text}");
    assert!(text.contains(&format!("reply tell:{number} \"")) && !text.contains(NUMBER), "{text}");
    began(&store, number, Some("session:b")).unwrap();
    crate::tests::arrive(&store, "b", &text);
    let homes = crate::Homes::default();
    crate::reply(&store, &homes, Some("b"), &format!("tell:{number}"), "Which page?").unwrap();
    let one = store.exchange(&format!("tell:{number}")).unwrap().unwrap();
    assert_eq!(one.said.iter().map(|said| said.words.as_str()).collect::<Vec<_>>(), ["Draw a page", "Which page?"]);
    // Claude's app tells of others, and what AgentMind did itself counts more.
    let app =
        "INSERT INTO app_session VALUES ('session:c', 'local_b', '', '', 'b'), ('session:c', 'local_d', '', '', 'd')";
    store.conn.execute(app, []).unwrap();
    let all = [("session:b", "session:a"), ("session:d", "session:c")];
    assert_eq!(starters(&store).unwrap(), all.map(|(one, by)| (one.to_string(), by.to_string())).into());
    // One that did not begin leaves nothing.
    let (gone, _) = begins(&store, "a", "Draw", false).unwrap();
    began(&store, gone, None).unwrap();
    assert!(store.exchange(&format!("tell:{gone}")).unwrap().is_none());

    // On the other device, where it can answer too.
    let there = device(Path::new(":memory:"), &["n"], "mac", &["a"]);
    let mac = Peer { id: "mac".into(), name: "Mac".into(), synced_at: String::new() };
    let (number, text) = begins(&store, "a", "Draw", true).unwrap();
    began_here(&there, "n", &mac, &text).unwrap();
    began_here(&there, "n", &mac, "Typed by a person").unwrap();
    assert_eq!(starters(&there).unwrap(), [("session:n".to_string(), "session:@1/a".to_string())].into());
    crate::reply(&there, &homes, Some("n"), &format!("tell:{number}"), "Done").unwrap();
    assert_eq!(crate::next_for(&there, "mac").unwrap().unwrap().session, "a");
}

#[test]
fn only_so_many_start_in_an_hour_and_work_at_the_same_time() {
    let store = device(Path::new(":memory:"), &["a", "b"], "pc", &[]);
    let begin = |ends: bool| {
        room(&store, "a").map_err(|e| e.to_string())?;
        let (number, _) = begins(&store, "a", "Draw", false).unwrap();
        let session = format!("n{number}");
        began(&store, number, Some(&format!("session:{session}"))).unwrap();
        let open =
            if ends { vec![] } else { (1..=number).map(|n| (format!("session:n{n}"), "Working".into())).collect() };
        store.note_states(&States { open: open.into_iter().collect(), ..States::default() }).unwrap();
        Ok::<_, String>(())
    };
    assert_eq!(at_once(&store).unwrap(), usize::from(AT_ONCE.0), "until the person chose");
    start_at_once(&store, 30).unwrap();
    assert_eq!(at_once(&store).unwrap(), usize::from(AT_ONCE.1));
    start_at_once(&store, 3).unwrap();
    assert_eq!((0..9).take_while(|_| begin(false).is_ok()).count(), 3);
    assert!(begin(false).unwrap_err().contains("still work, and 3 at the same time is what your person chose"));
    store.note_states(&States::default()).unwrap();
    assert_eq!((0..20).take_while(|_| begin(true).is_ok()).count(), MOST as usize - 3);
    assert!(begin(true).unwrap_err().contains("in the last hour"));
    room(&store, "b").unwrap();
}
