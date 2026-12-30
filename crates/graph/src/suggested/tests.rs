use super::*;
use crate::ingest::{Agent, Ingester};
use serde_json::json;
use std::path::PathBuf;

const A: &str = "11111111-1111-1111-1111-111111111111";
const B: &str = "22222222-2222-2222-2222-222222222222";

struct Lab {
    dir: PathBuf,
    store: Store,
}

impl Lab {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("agentmind-suggested-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        Self { dir, store }
    }

    /// `ago` is in minutes.
    fn at(&self, ago: i64) -> String {
        let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)";
        self.store.conn.query_row(sql, [format!("-{ago} minutes")], |r| r.get(0)).unwrap()
    }

    fn write(&mut self, session: &str, rows: &[Value]) {
        let path = self.dir.join(format!("{session}.jsonl"));
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        std::fs::write(&path, old + &rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
        Ingester::new().file(&mut self.store, Agent::Claude, &path).unwrap();
    }

    fn all(&self) -> Vec<Suggested> {
        self.store.suggested(&format!("session:{A}")).unwrap()
    }

    fn below(&self, at: &str) -> String {
        let id = self.store.answer_at(&format!("session:{A}"), at).unwrap().unwrap();
        self.store.conn.query_row("SELECT body FROM node WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        self.store = Store::open(std::path::Path::new(":memory:")).unwrap(); // Windows does not delete an open file.
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn user(at: &str, text: &str) -> Value {
    json!({"type":"user","timestamp":at,"cwd":"/none/shop","origin":{"kind":"human"},"message":{"content":text}})
}

fn says(at: &str, part: Value) -> Value {
    json!({"type":"assistant","timestamp":at,"cwd":"/none/shop","message":{"content":[part]}})
}

fn text(at: &str, text: &str) -> Value {
    says(at, json!({"type":"text","text":text}))
}

fn call(at: &str, id: &str, tool: &str, input: Value) -> Value {
    says(at, json!({"type":"tool_use","id":id,"name":format!("mcp__ccd_session__{tool}"),"input":input}))
}

fn result(at: &str, id: &str, text: &str) -> Value {
    json!({"type":"user","timestamp":at,"message":{"content":[{"type":"tool_result","tool_use_id":id,"content":[{"type":"text","text":text}]}]}})
}

fn suggests(at: &str, n: u32, more: Value) -> [Value; 2] {
    let mut input = json!({"initiation":"own_initiative","title":format!("Task {n}"),"prompt":format!("Goal: part {n}\nAll of it")});
    input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let (id, said) = (format!("c{n}"), format!("Proposed \"Task {n}\" (task_id: task_{n}). Wait."));
    [call(at, &id, "start_session", input), result(at, &id, &said)]
}

#[test]
fn a_suggested_task_stands_below_the_answer_that_suggested_it() {
    let mut lab = Lab::new("one");
    let [asked, first, second, last, later] = [50, 40, 39, 30, 20].map(|ago| lab.at(ago));
    lab.write(A, &[user(&asked, "What comes next?"), text(&asked, "I look.")]);
    lab.write(
        A,
        &suggests(&first, 1, json!({"background":"Shop, password=zebrafish1","use_worktree":true,"model":"opus"})),
    );
    lab.write(A, &suggests(&second, 2, json!({"target":"cloud"})));
    // One that the person asked for began at once, and one that the app refused is no suggestion.
    lab.write(
        A,
        &[
            call(&second, "x", "start_session", json!({"initiation":"user_asked","title":"X","prompt":"X"})),
            result(&second, "x", "Started. task_id: task_x"),
            call(&second, "y", "start_session", json!({"initiation":"own_initiative","title":"Y","prompt":"Y"})),
            result(&second, "y", "Refused."),
            text(&last, "There are two."),
            json!({"type":"system","subtype":"turn_duration","timestamp":last,"durationMs":1000}),
            text(&later, "The checks are done."),
        ],
    );
    let all = lab.all();
    assert_eq!(
        all.iter().map(|one| (&*one.id, &*one.title)).collect::<Vec<_>>(),
        [("task_1", "Task 1"), ("task_2", "Task 2")]
    );
    assert!(all[0].brief.starts_with("Goal: part 1\nAll of it\n\nBackground:\nShop"), "{}", all[0].brief);
    assert!(!all[0].brief.contains("zebrafish1"));
    assert_eq!((all[0].how.worktree, all[0].how.model.as_deref(), all[0].how.away), (true, Some("opus"), false));
    assert!(all[1].how.away && !all[1].how.worktree);
    assert!(all.iter().all(|one| !one.dismissed && !one.expired && one.began.is_none()));
    assert_eq!(lab.below(&first), "There are two.");
    assert_eq!(lab.below(&later), "The checks are done.");
    assert_eq!(lab.store.answer_at(&format!("session:{B}"), &first).unwrap(), None);
}

#[test]
fn what_became_of_it_in_the_app_is_known() {
    let mut lab = Lab::new("became");
    let [old, first, later] = [8 * 24 * 60, 40, 30].map(|ago| lab.at(ago));
    lab.write(A, &[user(&old, "What comes next?")]);
    lab.write(A, &suggests(&old, 9, json!({})));
    (1..=5).for_each(|n| lab.write(A, &suggests(&first, n, json!({}))));
    let reminder = "<system-reminder>\nThe user started your proposal task_1 (\"Task 1\") as session local_a-1.\nThe user started your proposal task_2 (\"Task 2\") as session local_a-2.\n</system-reminder>";
    // Whoever quotes it started nothing.
    let quoted = "The user started your proposal task_5 (\"Task 5\") as session local_a-5.";
    lab.write(
        A,
        &[
            json!({"type":"user","isMeta":true,"timestamp":later,"message":{"content":[{"type":"text","text":reminder}]}}),
            result(&later, "r", quoted),
            text(&later, quoted),
            call(&later, "d1", "dismiss_task", json!({"task_id":"task_1"})),
            call(&later, "d3", "dismiss_task", json!({"task_id":"task_3"})),
            // Only the one that the app took began.
            call(&later, "s4", "start_session", json!({"proposal_id":"task_4","initiation":"user_asked"})),
            result(&later, "s4", "Started as local_a-4."),
            call(&later, "s5", "start_session", json!({"proposal_id":"task_5","initiation":"user_asked"})),
            result(&later, "s5", "Refused on this turn."),
        ],
    );
    let state = |lab: &Lab| {
        lab.all().into_iter().map(|one| (one.id, one.dismissed, one.expired, one.began)).collect::<Vec<_>>()
    };
    let is = |id: &str, dismissed, expired, began| (id.to_string(), dismissed, expired, began);
    assert_eq!(
        state(&lab),
        [
            is("task_9", false, true, None),
            is("task_1", false, false, Some(None)),
            is("task_2", false, false, Some(None)),
            is("task_3", true, false, None),
            is("task_4", false, false, Some(None)),
            is("task_5", false, false, None),
        ]
    );
    // The app calls the new session as the task.
    lab.write(B, &[user(&later, "Goal: part 1"), json!({"type":"custom-title","customTitle":"Task 1"})]);
    assert_eq!(lab.all()[1].began, Some(Some(format!("session:{B}"))));

    // All of it is read again when the transcript was rewritten, and gone with its session.
    let path = lab.dir.join(format!("{A}.jsonl"));
    let rows = std::fs::read_to_string(&path).unwrap().replace("What comes next?", "And now?");
    std::fs::write(&path, rows).unwrap();
    lab.write(A, &[]);
    assert_eq!(lab.all().len(), 6);
    lab.store.delete(&[A.into()]).unwrap();
    assert!(lab.all().is_empty());
}

#[test]
fn a_reminder_beside_a_message_that_waited_counts_too() {
    let mut lab = Lab::new("beside");
    let at = lab.at(5);
    lab.write(A, &[user(&at, "Next?")]);
    lab.write(A, &suggests(&at, 1, json!({})));
    let reminder = "The user started your proposal task_1 (\"Task 1\") as session local_b";
    lab.write(A, &[json!({"type":"attachment","timestamp":at,"attachment":{"type":"reminder","content":reminder}})]);
    assert_eq!(lab.all()[0].began, Some(None));
}

#[test]
fn a_link_of_the_app_leads_to_the_session_that_the_record_names() {
    const C: &str = "33333333-3333-3333-3333-333333333333";
    let mut lab = Lab::new("links");
    let [asked, first, later] = [50, 40, 30].map(|ago| lab.at(ago));
    let links = |lab: &Lab, of: &str| lab.store.app_sessions(&format!("session:{of}")).unwrap();
    let is = |app: &str, session: &str| (app.to_string(), format!("session:{session}"));
    lab.write(A, &[user(&asked, "Start two")]);
    lab.write(A, &suggests(&first, 1, json!({})));
    lab.write(
        A,
        &[
            call(&first, "s", "start_session", json!({"initiation":"user_asked","title":"Draw","prompt":"Draw it"})),
            result(&first, "s", "Started session \"Draw\" (session_id: local_draw, name: draw)."),
            // Another tool read the record of somebody else.
            says(&first, json!({"type":"tool_use","id":"r","name":"Read","input":{"file_path":"/none/a.jsonl"}})),
            result(&first, "r", "Started session \"Draw\" (session_id: local_theirs, name: x). The session \"Draw\" you started (local_theirs) ended. Its Claude Code session is 44444444-4444-4444-4444-444444444444."),
            user(&later, "<system-reminder>The user started your proposal task_1 (\"Task 1\") as session local_one.</system-reminder>"),
        ],
    );
    assert!(links(&lab, A).is_empty(), "nobody knows them here yet");
    lab.write(B, &[user(&first, "Draw it"), json!({"type":"custom-title","customTitle":"Draw"})]);
    lab.write(C, &[user(&later, "Goal"), json!({"type":"custom-title","customTitle":"Task 1"})]);
    assert_eq!(links(&lab, A), [is("local_draw", B), is("local_one", C)]);
    assert!(links(&lab, B).is_empty(), "it counts only where the record says it");

    // The app says it for certain, also when a person gave the session another name. The first one has no id yet.
    let note = |quote: &str| {
        format!(
            "The session {quote}Paint{quote} you started (local_none) finished a turn. The session {quote}Task 1{quote} you started (local_one) \
             finished a turn (branch {quote}x{quote}). Its Claude Code session is {B}."
        )
    };
    let mut told = user(&later, &note("\""));
    told["hostSaysNotTyped"] = json!(true);
    lab.write(A, &[told]);
    assert_eq!(links(&lab, A), [is("local_draw", B), is("local_one", B)]);
    assert_eq!(lab.all()[0].began, Some(Some(format!("session:{B}"))), "the card knows it too");
    lab.write(
        B,
        &[
            user(&later, "Go on"),
            json!({"type":"attachment","timestamp":later,"attachment":{"type":"reminder","content":note("\"")}}),
        ],
    );
    assert_eq!(links(&lab, B), [is("local_one", B)]);
}

#[test]
fn a_session_belongs_to_the_one_that_began_it_and_to_none_when_two_could_have() {
    const FORK: &str = "00000000-0000-0000-0000-000000000000";
    const C: &str = "33333333-3333-3333-3333-333333333333";
    const D: &str = "44444444-4444-4444-4444-444444444444";
    let mut lab = Lab::new("starters");
    let [asked, first, later] = [50, 40, 30].map(|ago| lab.at(ago));
    let starters = |lab: &Lab| {
        let mut all: Vec<_> = lab.store.app_starters(true).unwrap().into_iter().collect();
        all.sort();
        all
    };
    let is = |one: &str, by: &str| (format!("session:{one}"), format!("session:{by}"));
    let starts = |id: &str, title: &str| {
        [
            call(&first, id, "start_session", json!({"initiation":"user_asked","title":title,"prompt":"Go"})),
            result(&first, id, &format!("Started session \"{title}\" (session_id: local_{id}, name: x).")),
        ]
    };
    let ended = |id: &str, session: &str| {
        user(
            &later,
            &format!(
                "The session \"x\" you started (local_{id}) finished a turn. Its Claude Code session is {session}."
            ),
        )
    };
    let named = |title: &str| [user(&later, "Go"), json!({"type":"custom-title","customTitle":title})];

    let begun = [&[user(&asked, "Start two")][..], &starts("draw", "Draw"), &starts("fix", "Fix")].concat();
    lab.write(A, &begun);
    lab.write(B, &named("Draw"));
    assert_eq!(starters(&lab), [is(B, A)], "the title says it while the first turn runs");
    assert!(lab.store.app_starters(false).unwrap().is_empty(), "which is only a guess");
    // A copy of the record began nothing.
    lab.write(FORK, &begun);
    assert_eq!(starters(&lab), [is(B, A)]);

    // Another session began one with the same title, and only one of the two is here.
    lab.write(C, &[&[user(&asked, "Start one")][..], &starts("other", "Fix")].concat());
    lab.write(D, &named("Fix"));
    assert_eq!(starters(&lab), [is(B, A)]);
    lab.write(C, &[ended("other", D)]);
    assert_eq!(starters(&lab), [is(B, A), is(D, C)]);
    assert_eq!(lab.store.app_starters(false).unwrap(), [is(D, C)].into());
}
