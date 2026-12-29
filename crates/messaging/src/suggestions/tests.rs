use super::*;
use crate::exchange::tests::device;
use crate::{answer_approval, approvals, plan_approval, start_session};
use agentmind::suggested::Plan;
use std::path::Path;

const AT: &str = "2099-01-01T00:00:00.000Z";

fn lab() -> Store {
    let store = device(Path::new(":memory:"), &["a", "b"], "pc", &[]);
    store.conn.execute_batch(&format!(
        "INSERT INTO node(id, kind, label, body, at) VALUES ('message:a:1', 'message', 'assistant', 'Two are ready.', '{AT}');
         INSERT INTO edge VALUES ('message:a:1', 'said_in', 'session:a', '{AT}');"
    )).unwrap();
    for n in 1..=2 {
        let sql = "INSERT INTO suggested(owner, call, at, title, brief, how, task) VALUES ('session:a', ?1, ?3, 'Draw', 'All of it', '{}', ?2)";
        store.conn.execute(sql, [format!("c{n}"), format!("task_{n}"), AT.into()]).unwrap();
    }
    store
}

fn stages(store: &Store) -> Vec<(String, Stage)> {
    suggestions(store, "a").unwrap().into_iter().map(|one| (one.id, one.stage)).collect()
}

#[test]
fn a_suggested_task_starts_once() {
    let store = lab();
    let is = |stage: Stage| assert_eq!(stages(&store)[0], ("task_1".to_string(), stage));
    is(Stage::Open);
    assert_eq!(suggestions(&store, "a").unwrap()[0].after, "message:a:1");
    assert!(click(&store, "a", "task_1", None).unwrap());
    is(Stage::Starting);
    assert!(!click(&store, "a", "task_1", None).unwrap(), "the second click");
    put_away(&store, "a", "task_1").unwrap();
    is(Stage::Starting);
    click_failed(&store, "task_1", "Not signed in.").unwrap();
    is(Stage::Failed("Not signed in.".into()));
    assert!(click(&store, "a", "task_1", None).unwrap());
    // AgentMind was closed.
    starts_cut_off(&store).unwrap();
    is(Stage::Failed(CUT_OFF.into()));
    assert!(click(&store, "a", "task_1", None).unwrap());
    click_began(&store, "task_1", "session:b").unwrap();
    starts_cut_off(&store).unwrap();
    // What began is not offered again when somebody deletes that session.
    crate::forget(&store, "b").unwrap();
    put_away(&store, "a", "task_1").unwrap();
    // The agent takes its own card away then, and that hides nothing here.
    store.conn.execute("UPDATE suggested SET became = 'dismissed'", []).unwrap();
    assert_eq!(stages(&store), [("task_1".to_string(), Stage::Began("session:b".into()))]);
    assert!(!click(&store, "a", "task_1", None).unwrap());
}

#[test]
fn what_was_put_away_or_became_something_elsewhere_has_no_button() {
    let store = lab();
    put_away(&store, "a", "task_1").unwrap();
    assert!(!click(&store, "a", "task_1", None).unwrap());
    let set = |what: &str| store.conn.execute(&format!("UPDATE suggested SET {what}"), []).unwrap();
    let is = |stage: Stage| assert_eq!(stages(&store), [("task_2".to_string(), stage)]);
    is(Stage::Open);
    set("how = '{\"away\":true}'");
    is(Stage::OnlyThere);
    set("became = 'local_1'");
    is(Stage::BeganThere);
    set("became = NULL, at = '2020-01-01T00:00:00.000Z'");
    is(Stage::Expired);
    set("became = 'dismissed'");
    assert!(stages(&store).is_empty());
}

#[test]
fn what_an_agent_asks_to_start_stands_there_too() {
    let store = lab();
    store.conn.execute("DELETE FROM suggested", []).unwrap();
    let ask = |task: &str| {
        let wanted = crate::Wanted { task: task.into(), ..Default::default() };
        start_session(&store, &crate::Caller::plain(Some("a"), "shop"), &wanted).unwrap();
        approvals(&store).unwrap().pop().unwrap()
    };
    let first = ask("\nDraw a page\nWith a map");
    assert!(stages(&store).is_empty(), "nobody knows yet how it would start");
    plan_approval(&store, first.id, &Plan { task: "\nDraw a page\nWith a map".into(), ..Plan::default() }).unwrap();
    let one = suggestions(&store, "a").unwrap().remove(0);
    assert_eq!((one.title.as_str(), one.stage, one.plan.is_some()), ("Draw a page", Stage::Open, true));
    let first = approvals(&store).unwrap().remove(0);
    assert!(click(&store, "a", &one.id, Some(&first)).unwrap());
    assert!(!click(&store, "a", &one.id, Some(&first)).unwrap(), "in the dialog, after the card");
    assert_eq!(stages(&store), [(one.id.clone(), Stage::Starting)]);
    click_began(&store, &one.id, "session:b").unwrap();
    answer_approval(&store, first.id, &Ok(String::new())).unwrap();
    assert_eq!(stages(&store), [(one.id.clone(), Stage::Began("session:b".into()))]);

    // One that did not start, and one with a "no", are gone with their question.
    let second = ask("Count");
    plan_approval(&store, second.id, &Plan { task: "Count".into(), ..Plan::default() }).unwrap();
    let second = approvals(&store).unwrap().pop().unwrap();
    let id = approval_id(second.id);
    assert!(click(&store, "a", &id, Some(&second)).unwrap());
    click_failed(&store, &id, "No.").unwrap();
    answer_approval(&store, second.id, &Err("No.".into())).unwrap();
    assert_eq!(stages(&store).len(), 1);
    crate::forget(&store, "a").unwrap();
    assert!(stages(&store).is_empty());
}
